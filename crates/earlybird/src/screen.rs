//! Sharing our screen with the voice channel we are in, and watching other people's.

use anyhow::{Context as _, Result};
use earlybird_core::Key;
use earlybird_net::Ask;
use earlybird_screen::{Eased, Share, ShareSettings, Source, Viewer, rate_text, sharpness};
use earlybird_voice::Chime;
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::{Icon, Sizable, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::golive::{self, Choice};
use crate::profile;
use crate::theme::palette;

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
            lines.push(format!("{} · {} fps · {rate}", sharpness((stats.width, stats.height)), stats.fps));
            let on = if stats.hardware { "graphics card" } else { "processor" };
            lines.push(format!("H.264 on the {on} · {:.1}% lost", loss * 100.0));
        }
        lines.extend(stats.eased.map(|why| {
            let why = match why {
                Eased::Connection => "Lowered for a slow connection",
                Eased::Computer => "Lowered so this PC keeps up",
            };
            why.to_owned()
        }));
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
            golive::open(self, window, cx);
        }
    }

    pub fn start_share(&mut self, source: Source, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.share(source, choice);
        self.report(result, window, cx);
        self.focus_composer(window, cx);
    }

    fn share(&mut self, source: Source, choice: Choice) -> Result<()> {
        let call = self.call.as_mut().context("join a voice channel first")?;
        let settings = ShareSettings { fps: choice.fps, quality: choice.quality };
        let (pictures, queued) = async_channel::bounded(8);
        let (samples, sound) = async_channel::bounded(100);
        let name = short(&source.name());
        let share = Share::start(source, settings, pictures, choice.sound.then_some(samples))?;
        let control = share.control();
        let bitrate = settings.quality.bitrate(settings.fps);
        self.client.start_sharing(queued, bitrate, move |ask| match ask {
            Ask::KeyFrame => control.request_key_frame(),
            Ask::Bitrate(bitrate) => control.set_bitrate(bitrate),
        })?;
        let sound = choice.sound.then_some(sound);
        call.session.share_sound(sound.clone());
        call.sharing = Some(Sharing { share, name, sound });
        self.chime(Chime::Live);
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
        let who = profile::known(&self.client, &self.client.node(), Some(spot.server), &key);
        let name = who.map_or_else(String::new, |who| who.name.to_string());
        let pictures = self.client.watch(key)?;
        // Test builds run on a desktop someone may be using, so their windows never take the keyboard.
        let focus = !cfg!(feature = "driver");
        let lost = self.client.picture_lost();
        let viewer = Viewer::open(format!("{name}'s screen"), pictures, focus, lost)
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
        return div()
            .flex_none()
            .px(px(5.))
            .rounded(px(8.))
            .bg(palette(cx).alarm)
            .text_color(rgb(0xFFFFFF))
            .text_size(px(10.))
            .line_height(px(16.))
            .font_weight(FontWeight::BOLD)
            .child("LIVE")
            .into_any_element();
    }
    Button::new(("watch", index))
        .icon(Icon::new(IconName::MonitorPlay))
        .label("Watch")
        .accessibility_label(format!("Watch {name}'s screen"))
        .primary()
        .xsmall()
        .on_click(cx.listener(move |app, _, window, cx| {
            // The rest of the row opens their profile.
            cx.stop_propagation();
            app.watch_screen(who, window, cx);
        }))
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
                        .text_color(p.bright)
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
