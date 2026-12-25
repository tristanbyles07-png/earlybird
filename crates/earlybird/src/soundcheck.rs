//! Testing our own sound: hearing ourselves as our friends do, and a gauge for how loud something has to be for them to
//! hear it.

use std::time::{Duration, Instant};

use anyhow::Result;
use earlybird_voice::{Chime, SILENCE, Session, SoundCheck};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState, SliderValue};
use gpui_kit::component::switch::Switch;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::design::letters;
use crate::pages::{note, part, warning};
use crate::profile::small_heading;
use crate::theme::palette;
use crate::voice;

/// The ends of the gauge, in decibels. No voice is as quiet as the one, and no typing as loud as the other.
const LEAST: f32 = -80.;
const MOST: f32 = -10.;
/// Where the handle is on its own, before it has heard anyone.
const USUAL: f32 = -60.;
/// How often the gauge moves.
const EVERY: Duration = Duration::from_millis(33);
/// How far it falls each time, in decibels. A key is pressed and over before one could see it otherwise...
const FALL: f32 = 1.5;
/// ...and a mark stays where it was loudest for this long, so that one sees how far to go.
const MARK: Duration = Duration::from_secs(3);

impl Earlybird {
    /// Has us hear ourselves as our friends do. Those in a call hear nothing of it, and we nothing of them.
    pub fn start_sound_check(&mut self, cx: &mut Context<Self>) -> Result<()> {
        // The devices are let go before they are opened again.
        self.sound_check = None;
        let (audio, noise, cuts) = {
            let node = self.client.node();
            (voice::audio(&node), voice::noise(&node), voice::cuts(&node))
        };
        let started = SoundCheck::start(audio, noise, cuts).map(|check| self.sound_check = Some(check));
        self.apply_voice_flags(cx);
        if started.is_ok() {
            // Whoever hears it has chosen the right headphones.
            self.play_chime(Chime::Join);
        }
        started
    }

    pub fn stop_sound_check(&mut self, cx: &mut Context<Self>) {
        if self.sound_check.take().is_some() {
            self.apply_voice_flags(cx);
        }
    }

    /// What is too quiet to be sent from a microphone, if someone has chosen that.
    fn cut_of(&self, microphone: Option<&str>) -> Option<f32> {
        voice::cuts(&self.client.node()).get(microphone?).copied()
    }

    /// Remembers what is too quiet to be sent from a microphone, and holds to it at once.
    fn choose_cut(&mut self, microphone: String, cut: Option<f32>) -> Result<()> {
        let mut cuts = voice::cuts(&self.client.node());
        match cut {
            Some(cut) => cuts.insert(microphone, cut),
            None => cuts.remove(&microphone),
        };
        self.sessions().for_each(|session| session.set_cuts(cuts.clone()));
        self.client.node().set_setting(voice::CUTS, &serde_json::to_string(&cuts)?)
    }
}

/// How loud it is, as the gauge shows it.
#[derive(Clone, Copy)]
struct Needle {
    level: f32,
    mark: f32,
    marked: Instant,
}

impl Needle {
    /// Where it is next, after the loudest there was since the last time.
    fn after(self, loudest: f32, now: Instant) -> Self {
        let level = loudest.max(self.level - FALL).max(SILENCE);
        if level >= self.mark || now - self.marked >= MARK {
            return Self { level, mark: level, marked: now };
        }
        Self { level, ..self }
    }
}

/// How far along the gauge something is, from 0 to 1.
fn along(decibels: f32) -> f32 {
    ((decibels - LEAST) / (MOST - LEAST)).clamp(0., 1.)
}

/// What the test has to say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Heard {
    /// There is no test.
    Off,
    Nothing,
    Us,
    /// It is our turn to listen.
    Back,
}

/// The test and the gauge, in the settings. The test ends when they are gone.
pub struct Gauge {
    app: Entity<Earlybird>,
    handle: Entity<SliderState>,
    /// The microphone it is for, if there is any.
    microphone: Option<String>,
    /// The handle moves by itself, along with the volume control.
    automatic: bool,
    needle: Needle,
    heard: Heard,
    problem: Option<SharedString>,
    _subscriptions: [Subscription; 2],
    _looking: Task<()>,
}

pub fn gauge(app: &Earlybird, window: &mut Window, cx: &mut Context<Earlybird>) -> Entity<Gauge> {
    let microphone = voice::microphone_id(&app.client.node());
    let cut = app.cut_of(microphone.as_deref());
    let app = cx.entity();
    cx.new(|cx| {
        let place = cut.unwrap_or(USUAL).clamp(LEAST, MOST);
        let handle = cx.new(|_| SliderState::new().min(LEAST).max(MOST).step(1.).default_value(place));
        let moved = cx.subscribe_in(&handle, window, |this: &mut Gauge, _, event, window, cx| {
            if let SliderEvent::Change(SliderValue::Single(cut)) = event {
                this.choose(Some(*cut), window, cx);
            }
        });
        let closing = cx.on_release(|this: &mut Gauge, cx| this.app.update(cx, |app, cx| app.stop_sound_check(cx)));
        let looking = cx.spawn_in(window, async move |this, cx| {
            while this.update_in(cx, |this, window, cx| this.look(window, cx)).is_ok() {
                cx.background_executor().timer(EVERY).await;
            }
        });
        Gauge {
            app,
            handle,
            microphone,
            automatic: cut.is_none(),
            needle: Needle { level: SILENCE, mark: SILENCE, marked: Instant::now() },
            heard: Heard::Off,
            problem: None,
            _subscriptions: [moved, closing],
            _looking: looking,
        }
    })
}

impl Gauge {
    fn place(&self, cx: &App) -> f32 {
        self.handle.read(cx).value().end()
    }

    fn put(&mut self, cut: f32, window: &mut Window, cx: &mut Context<Self>) {
        let cut = cut.clamp(LEAST, MOST).round();
        if cut != self.place(cx) {
            self.handle.update(cx, |handle, cx| handle.set_value(cut, window, cx));
            cx.notify();
        }
    }

    /// Another microphone may have been chosen.
    pub fn follow_choice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let microphone = voice::microphone_id(&self.app.read(cx).client.node());
        self.follow(microphone, window, cx);
    }

    /// Goes to the place the handle has for a microphone.
    fn follow(&mut self, microphone: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let cut = self.app.read(cx).cut_of(microphone.as_deref());
        (self.microphone, self.automatic) = (microphone, cut.is_none());
        self.put(cut.unwrap_or(USUAL), window, cx);
        cx.notify();
    }

    fn choose(&mut self, cut: Option<f32>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(microphone) = self.microphone.clone() else { return };
        self.automatic = cut.is_none();
        self.app.update(cx, |app, cx| {
            let kept = app.choose_cut(microphone, cut);
            app.report(kept, window, cx);
        });
        cx.notify();
    }

    /// Looks at the microphone of the test, or else of the call.
    fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (meter, heard, microphone, problem) = {
            let app = self.app.read(cx);
            let session = app.sessions().next();
            let meter = session.and_then(Session::meter);
            let status = session.map(Session::status).unwrap_or_default();
            let heard = match &app.sound_check {
                None => Heard::Off,
                Some(check) if check.is_repeating() => Heard::Back,
                Some(_) if status.talking => Heard::Us,
                Some(_) => Heard::Nothing,
            };
            // Beside a call, its own panel says what is wrong with it.
            let problem = status.problem.filter(|_| heard != Heard::Off).map(SharedString::from);
            (meter, heard, status.microphone, problem)
        };
        // The one that was chosen may be unplugged, or Windows was set to another.
        if microphone.is_some() && microphone != self.microphone {
            self.follow(microphone, window, cx);
        }
        let needle = self.needle.after(meter.map_or(SILENCE, |meter| meter.loudest), Instant::now());
        if self.automatic {
            self.put(meter.map_or(USUAL, |meter| meter.cut), window, cx);
        }
        let moved = (needle.level, needle.mark) != (self.needle.level, self.needle.mark);
        if moved || heard != self.heard || problem != self.problem {
            cx.notify();
        }
        (self.needle, self.heard, self.problem) = (needle, heard, problem);
    }

    /// The button, and what comes of it.
    fn test(&self, cx: &mut Context<Self>) -> Div {
        let p = palette(cx);
        let on = self.heard != Heard::Off;
        let button = Button::new("sound-check").flex_none().on_click(cx.listener(move |this, _, window, cx| {
            this.app.update(cx, |app, cx| {
                if on {
                    app.stop_sound_check(cx);
                } else {
                    let started = app.start_sound_check(cx);
                    app.report(started, window, cx);
                }
            });
            this.look(window, cx);
        }));
        let button = match on {
            true => button.icon(Icon::new(IconName::Square)).label("Stop the test"),
            false => button.primary().icon(Icon::new(IconName::Mic)).label("Test my sound"),
        };
        let state = match self.heard {
            Heard::Off => None,
            Heard::Nothing => Some((IconName::EarOff, "Friends hear nothing.", p.secondary)),
            Heard::Us => Some((IconName::Ear, "Friends hear this.", p.online)),
            Heard::Back => Some((IconName::Headphones, "This is what friends hear.", p.bright)),
        };
        let state = state.map(|(icon, words, colour)| {
            div()
                .id("friends-hear")
                .aria_label(words)
                .test_support()
                .flex()
                .items_center()
                .gap_2()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(colour)
                .child(Icon::new(icon).size(px(18.)).text_color(colour))
                .child(words)
        });
        let how = note("Type, click or talk. When you stop, you hear it back the way your friends do.", cx);
        let words = div().flex_1().min_w_0().children(state).child(how);
        // As high as it gets, so that nothing moves when the test starts.
        div().min_h(px(48.)).flex().items_center().gap_4().child(button).child(words)
    }

    /// How loud it is, with the handle on top. What is right of the handle gets through.
    fn bar(&self, cx: &App) -> Div {
        let p = palette(cx);
        let handle = along(self.place(cx));
        let Needle { level, mark, .. } = self.needle;
        let (level, mark) = (along(level), along(mark));
        let piece = |from: f32, to: f32| {
            div().absolute().top_0().bottom_0().left(relative(from)).w(relative((to - from).max(0.)))
        };
        let bar = div()
            .absolute()
            .left_0()
            .right_0()
            .top(rems(0.75))
            .mt(px(-7.))
            .h(px(14.))
            .rounded_full()
            .bg(p.surface)
            .child(
                piece(0., level.min(handle)).rounded_l_full().when(level < handle, |b| b.rounded_r_full()).bg(p.muted),
            )
            .child(piece(handle, level).rounded_r_full().bg(p.online))
            .when(mark > 0., |this| {
                let colour = if mark > handle { p.online } else { p.muted };
                this.child(piece(mark, mark).ml(px(-1.5)).w(px(3.)).rounded_full().bg(colour))
            });
        let slider = Slider::new(&self.handle).horizontal().accessibility_label("What is cut");
        div().relative().h(rems(1.5)).child(bar).child(slider.bg(transparent_black()).text_color(p.bright))
    }
}

impl Render for Gauge {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let in_call = self.app.read(cx).call.is_some() && self.heard != Heard::Off;
        let cut = format!("−{:.0} dB", self.place(cx).abs());
        let cut = div().id("cut").aria_label(cut.clone()).test_support().text_color(p.bright).child(cut);
        let automatic = self.automatic;
        let switch = Switch::new("automatic-cut")
            .checked(automatic)
            .label("Automatic")
            .tooltip("Earlybird moves the handle, by how loud you usually are")
            .on_click(cx.listener(|this, on: &bool, window, cx| {
                let cut = (!on).then(|| this.place(cx));
                this.choose(cut, window, cx);
            }));
        let heading = div()
            .flex()
            .items_center()
            .gap_2()
            .child(small_heading("CUT WHAT IS QUIETER THAN", cx))
            .child(div().flex_1().text_size(px(14.)).font_weight(FontWeight::BOLD).child(cut))
            .child(switch);
        let ends = div().flex().justify_between().text_size(letters(12., cx)).text_color(p.secondary);
        let ends = ends.child("Cut less").child("Cut more");
        let test = part("TEST YOUR SOUND", cx)
            .child(self.test(cx))
            .children(warning("sound-problem", &self.problem, cx))
            .children(
                in_call.then(|| note("Those in your call hear nothing of the test, and you nothing of them.", cx)),
            );
        let gauge = div().flex().flex_col().gap_2().child(heading).child(self.bar(cx)).child(ends).child(note(
            "Friends hear your keyboard? Type, then move the handle just past the thin line. They miss some of your \
             words? Move it to the left.",
            cx,
        ));
        div().flex().flex_col().gap_6().child(test).child(gauge)
    }
}

#[cfg(test)]
mod tests {
    use super::{EVERY, Instant, LEAST, MARK, MOST, Needle, SILENCE, along};

    #[test]
    fn a_click_can_be_seen_and_its_mark_stays_for_a_while() {
        let start = Instant::now();
        let mut needle = Needle { level: SILENCE, mark: SILENCE, marked: start };
        needle = needle.after(-30., start);
        assert_eq!((needle.level, needle.mark), (-30., -30.));
        let mut now = start;
        for _ in 0..10 {
            now += EVERY;
            needle = needle.after(SILENCE, now);
        }
        assert_eq!((needle.level, needle.mark), (-45., -30.), "it falls, and the mark does not");
        needle = needle.after(-40., now);
        assert_eq!((needle.level, needle.mark), (-40., -30.));
        needle = needle.after(SILENCE, start + MARK);
        assert_eq!((needle.level, needle.mark), (-41.5, -41.5), "the mark is taken away");
        needle = needle.after(-20., start + MARK);
        assert_eq!((needle.level, needle.mark), (-20., -20.));
        (0..500).for_each(|_| needle = needle.after(SILENCE, now));
        assert_eq!(needle.level, SILENCE, "it does not fall for ever");
    }

    #[test]
    fn the_gauge_has_ends() {
        assert_eq!([SILENCE, LEAST, -45., MOST, 0.].map(along), [0., 0., 0.5, 1., 1.]);
    }
}
