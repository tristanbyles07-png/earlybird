//! Sharing our screen with the voice channel we are in, and watching other people's.

use std::cell::RefCell;
use std::rc::Rc;

use anyhow::{Context as _, Result};
use earlybird_core::{Key, Node};
use earlybird_screen::{Share, ShareSettings, Source, Viewer, rate_text};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::{Icon, Sizable, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::sidebar::tag;
use crate::theme::palette;

/// Settings remembering how we last shared.
const FPS: &str = "share/fps";
const BITRATE: &str = "share/bitrate";
const SOUND: &str = "share/sound";

/// Pictures a second, and what each choice is good for.
const MOTIONS: [(u32, &str); 2] = [(60, "Smooth motion (60 fps)"), (30, "Sharp text (30 fps)")];
/// Megabits a second.
const BITRATES: [u32; 4] = [4, 6, 8, 10];

#[derive(Clone, Copy)]
struct Choice {
    fps: u32,
    mbit: u32,
    sound: bool,
}

impl Choice {
    fn saved(node: &Node) -> Self {
        let number = |key| node.setting(key).and_then(|v| v.parse::<u32>().ok());
        Self {
            fps: number(FPS).filter(|fps| MOTIONS.iter().any(|(motion, _)| motion == fps)).unwrap_or(60),
            mbit: number(BITRATE).filter(|mbit| BITRATES.contains(mbit)).unwrap_or(6),
            sound: node.setting(SOUND).as_deref() != Some("off"),
        }
    }

    fn save(self, node: &Node) -> Result<()> {
        node.set_setting(FPS, &self.fps.to_string())?;
        node.set_setting(BITRATE, &self.mbit.to_string())?;
        node.set_setting(SOUND, if self.sound { "on" } else { "off" })
    }
}

/// Our own screen, being shared.
pub struct Sharing {
    share: Share,
    name: String,
    /// The computer's sound, for the call to send.
    pub sound: Option<async_channel::Receiver<Vec<f32>>>,
}

impl Sharing {
    /// What is sent: what, to how many, and the numbers from the last second.
    fn lines(&self, (watchers, loss): (usize, f32)) -> Vec<String> {
        let stats = self.share.stats();
        let mut lines = vec![format!("{} · {}", self.name, watchers_text(watchers))];
        if stats.width > 0 {
            let rate = rate_text(stats.bitrate);
            lines.push(format!("{}×{} · {} fps · {rate}", stats.width, stats.height, stats.fps));
            let on = if stats.hardware { "graphics card" } else { "processor" };
            lines.push(format!("H.264 on the {on} · {:.1}% lost", loss * 100.0));
        }
        lines.extend(self.share.sound_problem());
        lines
    }
}

/// Someone else's screen, in a window of its own.
pub struct Watching {
    pub from: Key,
    name: String,
    viewer: Viewer,
}

fn watchers_text(watchers: usize) -> String {
    match watchers {
        0 => "nobody watching".into(),
        n => format!("{n} watching"),
    }
}

/// Window titles can be very long.
fn short(name: &str) -> String {
    match name.char_indices().nth(56) {
        Some((end, _)) => format!("{}…", &name[..end]),
        None => name.to_owned(),
    }
}

impl Earlybird {
    /// The panel's button and Ctrl+Shift+S.
    pub fn toggle_share(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(call) = &self.call else { return };
        if call.sharing.is_some() {
            self.stop_sharing(cx);
            self.focus_composer(window, cx);
        } else if !window.has_active_dialog(cx) {
            pick(self, window, cx);
        }
    }

    fn start_share(&mut self, source: Source, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        let saved = choice.save(&self.client.node());
        let result = saved.and_then(|()| self.share(source, choice));
        self.report(result, window, cx);
        self.focus_composer(window, cx);
    }

    fn share(&mut self, source: Source, choice: Choice) -> Result<()> {
        let call = self.call.as_mut().context("join a voice channel first")?;
        let settings = ShareSettings { fps: choice.fps, bitrate: choice.mbit * 1_000_000 };
        let (pictures, queued) = async_channel::bounded(8);
        let (samples, sound) = async_channel::bounded(100);
        let name = short(&source.name());
        let share = Share::start(source, settings, pictures, choice.sound.then_some(samples))?;
        self.client.start_sharing(queued, share.key_requests())?;
        let sound = choice.sound.then_some(sound);
        call.session.share_sound(sound.clone());
        call.sharing = Some(Sharing { share, name, sound });
        Ok(())
    }

    pub fn stop_sharing(&mut self, cx: &mut Context<Self>) {
        self.client.stop_sharing();
        if let Some(call) = &mut self.call {
            call.session.share_sound(None);
            call.sharing = None;
        }
        cx.notify();
    }

    pub fn watch_screen(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.open_screen(key);
        self.report(result, window, cx);
        self.focus_composer(window, cx);
    }

    fn open_screen(&mut self, key: Key) -> Result<()> {
        let spot = self.client.voice().context("join their voice channel first")?;
        let call = self.call.as_mut().context("join their voice channel first")?;
        // One screen at a time. Let go of the old one first, so it is not left arriving if the new one fails.
        self.client.stop_watching();
        call.watching = None;
        let name = self.client.node().server(&spot.server).map_or_else(String::new, |s| s.name_of(&key));
        let pictures = self.client.watch(key)?;
        // Test builds run on a desktop someone may be using, so their windows never take the keyboard.
        let viewer = Viewer::open(format!("{name}'s screen"), pictures, !cfg!(feature = "driver"))
            .inspect_err(|_| self.client.stop_watching())?;
        call.watching = Some(Watching { from: key, name, viewer });
        Ok(())
    }

    pub fn stop_watching(&mut self, cx: &mut Context<Self>) {
        self.client.stop_watching();
        if let Some(call) = &mut self.call {
            call.watching = None;
        }
        cx.notify();
    }

    /// Notices a share or a viewer that ended by itself, and redraws when the numbers change.
    pub fn watch_screens(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(call) = &mut self.call else { return };
        let mut notes = Vec::new();
        if let Some(sharing) = &call.sharing {
            let problem = sharing.share.problem();
            if problem.is_some() || !self.client.sharing() {
                notes.extend(problem.map(|text| (NotificationType::Warning, text)));
                self.client.stop_sharing();
                call.session.share_sound(None);
                call.sharing = None;
                cx.notify();
            }
        }
        if let Some(watching) = &call.watching {
            if watching.viewer.closed() {
                notes.extend(watching.viewer.problem().map(|text| (NotificationType::Error, text)));
                self.client.stop_watching();
                call.watching = None;
                cx.notify();
            } else if self.client.watching() != Some(watching.from) {
                notes.push((NotificationType::Info, format!("{} stopped sharing", watching.name)));
                call.watching = None;
                cx.notify();
            }
        }
        let numbers = call.sharing.as_ref().map(|sharing| sharing.lines(self.client.watchers()));
        if numbers != call.numbers {
            call.numbers = numbers;
            cx.notify();
        }
        for (kind, text) in notes {
            window.push_notification((kind, SharedString::from(text)), cx);
        }
    }
}

/// A button that changes one choice, lit while it is the current one.
fn option(
    id: impl Into<ElementId>,
    label: String,
    on: bool,
    choice: &Rc<RefCell<Choice>>,
    change: impl Fn(&mut Choice) + 'static,
) -> Button {
    let choice = choice.clone();
    Button::new(id).label(label).small().when(on, |this| this.primary()).on_click(move |_, window, _| {
        change(&mut choice.borrow_mut());
        window.refresh();
    })
}

/// Choosing how to share, then what: clicking a screen or window starts at once.
fn pick(app: &mut Earlybird, window: &mut Window, cx: &mut Context<Earlybird>) {
    // Test builds never look at the real screen.
    let sources = if cfg!(feature = "driver") { vec![Source::Pattern] } else { earlybird_screen::sources() };
    let sources = Rc::new(sources);
    let choice = Rc::new(RefCell::new(Choice::saved(&app.client.node())));
    let entity = cx.entity();
    window.open_dialog(cx, move |dialog, _, cx| {
        let p = palette(cx);
        let now = *choice.borrow();
        let heading = |text: &'static str| {
            div().pt_2().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(p.muted).child(text)
        };
        let row = || div().flex().flex_wrap().gap_2();
        let motions = row().children(MOTIONS.iter().map(|&(fps, label)| {
            option(("fps", fps as usize), label.to_owned(), fps == now.fps, &choice, move |c| c.fps = fps)
        }));
        let bitrates = row().children(BITRATES.iter().map(|&mbit| {
            let label = format!("{mbit} Mbit/s");
            option(("mbit", mbit as usize), label, mbit == now.mbit, &choice, move |c| c.mbit = mbit)
        }));
        let sound = if now.sound { "Computer sound: on" } else { "Computer sound: off" };
        let sound = option("sound", sound.to_owned(), now.sound, &choice, |c| c.sound = !c.sound);
        let mut list = div().id("share-sources").max_h(px(200.)).overflow_y_scroll().flex().flex_col().gap_1();
        for (n, source) in sources.iter().enumerate() {
            let icon = if matches!(source, Source::Window { .. }) { IconName::AppWindow } else { IconName::Monitor };
            let (entity, choice, source) = (entity.clone(), choice.clone(), source.clone());
            list = list.child(Button::new(("source", n)).icon(Icon::new(icon)).label(short(&source.name())).on_click(
                move |_, window, cx| {
                    window.close_dialog(cx);
                    let (choice, source) = (*choice.borrow(), source.clone());
                    entity.update(cx, |app, cx| app.start_share(source, choice, window, cx));
                },
            ));
        }
        let cost = format!(
            "Each person watching gets their own copy and uses about {} Mbit/s of your upload. \
             Windows draws a yellow border around what is being shared.",
            now.mbit
        );
        dialog.title("Share your screen").w(px(480.)).child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(heading("QUALITY"))
                .child(motions)
                .child(bitrates)
                .child(div().flex().child(sound))
                .child(heading("CLICK WHAT TO SHARE"))
                .child(list)
                .child(div().text_size(px(12.)).text_color(p.secondary).child(cost)),
        )
    });
}

/// The mark beside someone sharing: a button to watch, if we are in their channel and are not yet watching them.
pub fn mark(
    app: &Earlybird,
    who: Key,
    name: &str,
    here: bool,
    index: usize,
    cx: &mut Context<Earlybird>,
) -> AnyElement {
    let ours = who == app.client.node().me();
    let watching = app.call.as_ref().and_then(|call| call.watching.as_ref()).is_some_and(|w| w.from == who);
    if ours || !here || watching {
        return tag("LIVE", cx).into_any_element();
    }
    Button::new(("watch", index))
        .icon(Icon::new(IconName::MonitorPlay))
        .label("Watch")
        .accessibility_label(format!("Watch {name}'s screen"))
        .primary()
        .xsmall()
        .on_click(cx.listener(move |app, _, window, cx| app.watch_screen(who, window, cx)))
        .into_any_element()
}

/// What the voice panel says about sharing and watching.
pub fn status(app: &Earlybird, cx: &mut Context<Earlybird>) -> Vec<AnyElement> {
    let p = palette(cx);
    let Some(call) = &app.call else { return Vec::new() };
    let mut parts = Vec::new();
    if let Some(sharing) = &call.sharing {
        let (watchers, loss) = app.client.watchers();
        parts.push(
            div()
                .id("share-status")
                .aria_label(format!("Sharing {}, {}", sharing.name, watchers_text(watchers)))
                .test_support()
                .px_1()
                .text_size(px(11.))
                .text_color(p.muted)
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.accent)
                        .child("Sharing your screen"),
                )
                .children(sharing.lines((watchers, loss)).into_iter().map(|line| div().child(line)))
                .into_any_element(),
        );
    }
    if let Some(watching) = &call.watching {
        let text = format!("Watching {}'s screen", watching.name);
        parts.push(
            div()
                .id("watch-status")
                .aria_label(text.clone())
                .test_support()
                .px_1()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).child(text))
                .child(
                    Button::new("stop-watching").label("Stop").accessibility_label("Stop watching").xsmall().on_click(
                        cx.listener(|app, _, window, cx| {
                            app.stop_watching(cx);
                            app.focus_composer(window, cx);
                        }),
                    ),
                )
                .into_any_element(),
        );
    }
    parts
}
