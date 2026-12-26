//! Whether friends can reach us: online, away for a while, or not to be disturbed. Whoever is online and quiet for some
//! time falls asleep, and wakes up by themselves. Nobody else's mood ever changes by itself, but for being away ending.

use std::time::Duration;

use anyhow::Result;
use earlybird_core::{Node, now_ms};
use earlybird_net::Mood;
use gpui_kit::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Selectable, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::birds::{self, Being, Shown};
use crate::design::{corner, letters, style};
use crate::ease::Reachable;
use crate::model::Who;
use crate::pages::note;
use crate::theme::palette;

/// What was chosen: "away" or "busy". Anything else is online.
const MOOD: &str = "status/mood";
/// Until when we are away, in milliseconds. Nothing: until we change it.
const UNTIL: &str = "status/away-until";
/// After how many quiet minutes we fall asleep. "never" is a choice as well.
const QUIET: &str = "status/quiet";

const MINUTE: u64 = 60_000;
/// How long one can be away, in minutes. None: until one changes it.
const SPANS: [(Option<u64>, &str); 4] =
    [(Some(30), "30 minutes"), (Some(60), "1 hour"), (Some(240), "4 hours"), (None, "Until I change it")];
const QUIETS: [(Option<u64>, &str); 4] =
    [(Some(5), "5 minutes"), (Some(10), "10 minutes"), (Some(20), "20 minutes"), (None, "Never")];
const LOOK_EVERY: Duration = Duration::from_secs(1);

/// What we chose, as long as it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Chosen {
    Online,
    /// Until then, if it ends by itself.
    Away(Option<u64>),
    Busy,
}

fn chosen(node: &Node, now: u64) -> Chosen {
    match node.setting(MOOD).as_deref() {
        Some("busy") => Chosen::Busy,
        Some("away") => {
            let until = node.setting(UNTIL).and_then(|until| until.parse().ok());
            if until.is_some_and(|until| until <= now) { Chosen::Online } else { Chosen::Away(until) }
        }
        _ => Chosen::Online,
    }
}

/// After how many quiet minutes we fall asleep, if ever.
fn patience(node: &Node) -> Option<u64> {
    let saved = node.setting(QUIET);
    let of = |minutes: Option<u64>| minutes.map_or_else(|| "never".to_owned(), |minutes| minutes.to_string());
    let known = QUIETS.into_iter().find(|(minutes, _)| saved.as_deref() == Some(of(*minutes).as_str()));
    known.map_or(QUIETS[0].0, |(minutes, _)| minutes)
}

/// How others see us. Only someone who is online falls asleep.
fn mood(chosen: Chosen, quiet: Duration, patience: Option<u64>) -> Mood {
    let asleep = patience.is_some_and(|minutes| quiet >= Duration::from_millis(minutes * MINUTE));
    match chosen {
        Chosen::Busy => Mood::Busy,
        Chosen::Away(_) => Mood::Away,
        Chosen::Online if asleep => Mood::Away,
        Chosen::Online => Mood::Here,
    }
}

/// How long nobody has touched the mouse or the keyboard of this PC.
fn untouched() -> Duration {
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: plain calls, and the entry says how large it is.
    let since = unsafe { GetLastInputInfo(&mut last).as_bool().then(|| GetTickCount().wrapping_sub(last.dwTime)) };
    Duration::from_millis(u64::from(since.unwrap_or(0)))
}

impl Earlybird {
    /// How long it has been quiet around us: in a call, how long our microphone heard nobody.
    fn quiet_for(&self) -> Duration {
        // Test builds never look at what this PC does. They take what a test wrote down, in seconds.
        if cfg!(feature = "driver") {
            let written = std::fs::read_to_string(self.data_dir.join("quiet")).unwrap_or_default();
            return Duration::from_secs(written.trim().parse().unwrap_or(0));
        }
        match &self.call {
            Some(call) => call.heard.elapsed(),
            None => untouched(),
        }
    }

    /// Looks every now and then at whether we fell asleep, woke up, or were away for long enough.
    pub fn mind_mood(window: &mut Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            while this.update_in(cx, |app, _, cx| app.settle_mood(cx)).is_ok() {
                cx.background_executor().timer(LOOK_EVERY).await;
            }
        })
    }

    /// Tells friends how we are now, if that is something else.
    fn settle_mood(&mut self, cx: &mut Context<Self>) {
        let quiet = self.quiet_for();
        // Asking for a mood takes the same lock.
        let (me, now) = {
            let node = self.client.node();
            (node.me(), mood(chosen(&node, now_ms()), quiet, patience(&node)))
        };
        if self.client.mood_of(&me) != now {
            self.client.set_mood(now);
            cx.notify();
            self.tell_outside(cx, |_, _, cx| cx.notify());
        }
    }

    /// Nothing is to pop up or to be heard about what others do.
    pub fn is_undisturbed(&self) -> bool {
        chosen(&self.client.node(), now_ms()) == Chosen::Busy
    }

    /// What is said below someone's name: whether they can be reached, unless they simply are, and what they do.
    pub fn doing(&self, key: &earlybird_core::Key) -> Option<String> {
        let being = self.being(key);
        let line = self.client.status_of(key).line().filter(|_| being.is_here());
        match (being.words(), line) {
            (Some(words), Some(line)) => Some(format!("{words}, {line}")),
            (words, line) => line.or(words.map(str::to_owned)),
        }
    }

    fn choose_mood(&mut self, to: Chosen, window: &mut Window, cx: &mut Context<Self>) {
        let saved = {
            let node = self.client.node();
            let (word, until) = match to {
                Chosen::Online => ("online", None),
                Chosen::Away(until) => ("away", until),
                Chosen::Busy => ("busy", None),
            };
            let until = until.map(|until| until.to_string()).unwrap_or_default();
            node.set_setting(UNTIL, &until).and_then(|()| node.set_setting(MOOD, word))
        };
        self.settle_after(saved, window, cx);
    }

    fn choose_patience(&mut self, minutes: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
        let word = minutes.map_or_else(|| "never".to_owned(), |minutes| minutes.to_string());
        let saved = self.client.node().set_setting(QUIET, &word);
        self.settle_after(saved, window, cx);
    }

    fn settle_after(&mut self, saved: Result<()>, window: &mut Window, cx: &mut Context<Self>) {
        self.report(saved, window, cx);
        // Only the main window knows about the call.
        if !self.tell_main(cx, |app, _, cx| app.settle_mood(cx)) {
            self.settle_mood(cx);
        }
        cx.notify();
    }
}

/// How long it is until then, in words.
fn left(until: u64, now: u64) -> String {
    let minutes = until.saturating_sub(now).div_ceil(MINUTE).max(1);
    let words = |count: u64, one: &str| if count == 1 { format!("1 {one}") } else { format!("{count} {one}s") };
    match (minutes / 60, minutes % 60) {
        (0, minutes) => words(minutes, "minute"),
        (hours, 0) => words(hours, "hour"),
        (hours, minutes) => format!("{} and {}", words(hours, "hour"), words(minutes, "minute")),
    }
}

/// One of a few lengths of time.
fn length(id: impl Into<ElementId>, label: &'static str, on: bool, cx: &App) -> Button {
    let button = Button::new(id).small().label(label).selected(on).rounded(corner(8., cx));
    if on { button.primary() } else { button }
}

/// After how long a quiet we fall asleep.
pub fn asleep_after(app: &Earlybird, cx: &mut Context<Earlybird>) -> Div {
    let now = patience(&app.client.node());
    let choices = QUIETS.into_iter().enumerate().map(|(n, (minutes, label))| {
        length(("quiet", n), label, minutes == now, cx)
            .accessibility_label(format!("Fall asleep after: {label}"))
            .on_click(cx.listener(move |app, _, window, cx| app.choose_patience(minutes, window, cx)))
    });
    let choices: Vec<_> = choices.collect();
    div().flex().flex_col().gap_2().child(div().flex().flex_wrap().gap(px(6.)).children(choices)).child(note(
        "In a call, quiet means no sound from your mic. Outside one, it means you have not touched the mouse or \
         keyboard.",
        cx,
    ))
}

/// The three moods to choose from, each with our own bird in it, and what goes with the one chosen.
pub fn picker(app: &Earlybird, cx: &mut Context<Earlybird>) -> Div {
    let p = palette(cx);
    let (me, now) = (Who::me(&app.client.node()), now_ms());
    let is = chosen(&app.client.node(), now);
    let asleep = is == Chosen::Online && app.being(&me.key) == Being::Away;
    let photo = me.pictures.photo.and_then(|id| app.picture(id, crate::gallery::Spot::Row, cx));
    let away = match is {
        Chosen::Away(Some(until)) => format!("Online again in {}", left(until, now)),
        Chosen::Away(None) => "Until you change it".into(),
        _ => "Friends see that you have stepped out".into(),
    };
    let online = if asleep { "Asleep, until you are back" } else { "Every notification reaches you" };
    let rows = [
        (Being::Here, "Online", online.to_owned(), is == Chosen::Online),
        (Being::Away, "Away", away, matches!(is, Chosen::Away(_))),
        (Being::Busy, "Do not disturb", "No notifications, until you change it".into(), is == Chosen::Busy),
    ];
    let small = letters(13., cx);
    let title =
        |text: &'static str| div().text_size(small).font_weight(FontWeight::SEMIBOLD).text_color(p.bright).child(text);
    let mut list = div().flex().flex_col().gap(px(2.));
    for (n, (being, name, about, on)) in rows.into_iter().enumerate() {
        let shown = Shown { size: 44., whole: false, over: false, moving: false, ink: style(cx).ink, sun: None };
        let mood = match being {
            Being::Away => Mood::Away,
            Being::Busy => Mood::Busy,
            Being::Here | Being::Gone => Mood::Here,
        };
        let bird = birds::bird_of(&me);
        let face = app.tried(bird, photo.clone().filter(|_| bird.picture), mood, shown, cx);
        let words = div()
            .flex_1()
            .min_w_0()
            .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(p.bright).child(name))
            .child(note(about, cx));
        list = list.child(
            div()
                .id(("mood", n))
                .aria_label(if on { format!("{name}, chosen") } else { name.to_owned() })
                .test_support()
                .px(px(10.))
                .py(px(7.))
                .flex()
                .items_center()
                .gap(px(14.))
                .rounded(corner(8., cx))
                .cursor_pointer()
                .reachable(cx)
                .map(|this| if on { this.bg(p.surface) } else { this.hover(|s| s.bg(p.hover)) })
                .on_click(cx.listener(move |app, _, window, cx| {
                    let to = match being {
                        Being::Busy => Chosen::Busy,
                        // It stays as long as it was, if it is chosen once more.
                        Being::Away if on => return,
                        Being::Away => Chosen::Away(None),
                        Being::Here | Being::Gone => Chosen::Online,
                    };
                    app.choose_mood(to, window, cx);
                }))
                .child(face.child(birds::sign(being, 44., p.panel)))
                .child(words),
        );
    }
    let more = match is {
        Chosen::Online => Some(div().child(title("Fall asleep after a quiet")).child(asleep_after(app, cx).mt_2())),
        Chosen::Away(until) => {
            let spans = SPANS.into_iter().enumerate().map(|(n, (minutes, label))| {
                let on = until.is_none() && minutes.is_none();
                length(("span", n), label, on, cx).accessibility_label(format!("Away for: {label}")).on_click(
                    cx.listener(move |app, _, window, cx| {
                        let until = minutes.map(|minutes| now_ms() + minutes * MINUTE);
                        app.choose_mood(Chosen::Away(until), window, cx);
                    }),
                )
            });
            let spans: Vec<_> = spans.collect();
            Some(div().child(title("Away for")).child(div().mt_2().flex().flex_wrap().gap(px(6.)).children(spans)))
        }
        Chosen::Busy => None,
    };
    list.children(more.map(|more| more.px(px(10.)).pt_2()))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use earlybird_net::Mood;

    use super::{Chosen, MINUTE, left, mood};

    #[test]
    fn only_someone_online_falls_asleep() {
        let minutes = |minutes: u64| Duration::from_secs(minutes * 60);
        assert_eq!(mood(Chosen::Online, minutes(4), Some(5)), Mood::Here);
        assert_eq!(mood(Chosen::Online, minutes(5), Some(5)), Mood::Away);
        assert_eq!(mood(Chosen::Online, minutes(5), Some(20)), Mood::Here);
        assert_eq!(mood(Chosen::Online, minutes(5000), None), Mood::Here);
        for quiet in [0, 5000] {
            assert_eq!(mood(Chosen::Busy, minutes(quiet), Some(5)), Mood::Busy);
            assert_eq!(mood(Chosen::Away(None), minutes(quiet), Some(5)), Mood::Away);
        }
    }

    #[test]
    fn how_long_one_is_away_is_said_in_words() {
        let after = |minutes: u64| left(minutes * MINUTE + 7, 7);
        assert_eq!([after(1), after(30), after(60)], ["1 minute", "30 minutes", "1 hour"]);
        assert_eq!([after(61), after(239)], ["1 hour and 1 minute", "3 hours and 59 minutes"]);
        assert_eq!(left(3, 9), "1 minute", "it ends in a moment");
    }
}
