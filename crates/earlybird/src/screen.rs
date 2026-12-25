//! Sharing our screen with the voice channel we are in, and watching other people's.

use std::sync::Arc;

use anyhow::{Context as _, Result};
use earlybird_core::{Key, VideoFrame};
use earlybird_net::Ask;
use earlybird_screen::{Eased, Share, ShareSettings, Source, Viewer, ViewerStats, rate_text, sharpness};
use earlybird_voice::Chime;
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::{Icon, Sizable, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::design::{corner, letters};
use crate::golive::{self, Choice};
use crate::mirror::Mirror;
use crate::profile;
use crate::theme::palette;

/// Our own screen, being shared.
pub struct Sharing {
    share: Share,
    name: String,
    camera: bool,
    /// The computer's sound, for the call to send.
    pub sound: Option<async_channel::Receiver<Vec<f32>>>,
    /// The preview of it, and whether that is there or put away.
    pub mirror: Entity<Mirror>,
    pub mirrored: bool,
}

type Pictures = async_channel::Receiver<Arc<VideoFrame>>;

impl Sharing {
    pub fn title(&self) -> &'static str {
        if self.camera { "Showing your camera" } else { "Sharing your screen" }
    }

    /// What is sent: what, to how many, and the numbers from the last second.
    pub fn lines(&self, (watchers, loss): (usize, f32)) -> Vec<String> {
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

impl Sharing {
    /// How sharp and how often, once that is known.
    pub fn numbers(&self) -> Option<String> {
        let stats = self.share.stats();
        (stats.width > 0).then(|| format!("{} · {} fps", sharpness((stats.width, stats.height)), stats.fps))
    }

    /// All of it in a few words.
    pub fn label(&self, watchers: usize) -> String {
        format!("Sharing {}, {}", self.name, watchers_text(watchers))
    }
}

/// Where a screen we watch is to be seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// In the main window, in the place of the chat.
    Stage,
    /// In a window of its own.
    Outside,
    /// Something else was opened in the main window. It can still be heard.
    Nowhere,
}

/// Someone else's screen.
pub struct Watching {
    pub from: Key,
    name: String,
    pub viewer: Viewer,
    pub place: Place,
    /// Whether there was a picture when the stage was last drawn, and the numbers on it if they were shown.
    seen: (bool, Option<ViewerStats>),
}

impl Watching {
    pub fn title(&self) -> String {
        format!("{}'s screen", self.name)
    }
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
        let result = self.share(source, choice, window, cx);
        self.report(result, window, cx);
        self.focus_composer(window, cx);
    }

    fn share(&mut self, source: Source, choice: Choice, window: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let (mirrored, spot) = (self.wants_mirror(), self.mirror_spot());
        let call = self.call.as_mut().context("join a voice channel first")?;
        let settings = ShareSettings { fps: choice.fps, quality: choice.quality };
        let (pictures, queued) = async_channel::bounded(8);
        let (samples, sound) = async_channel::bounded(100);
        let (name, camera) = (short(&source.name()), matches!(source, Source::Camera { .. }));
        let share = Share::start(source.clone(), settings, pictures, choice.sound.then_some(samples))?;
        let control = share.control();
        let bitrate = settings.quality.bitrate(settings.fps);
        self.client.start_sharing(queued, bitrate, move |ask| match ask {
            Ask::KeyFrame => control.request_key_frame(),
            Ask::Bitrate(bitrate) => control.set_bitrate(bitrate),
        })?;
        let sound = choice.sound.then_some(sound);
        call.session.share_sound(sound.clone());
        let app = cx.weak_entity();
        let mirror = cx.new(|cx| Mirror::new(app, source, spot, cx));
        call.sharing = Some(Sharing { share, name, camera, sound, mirror, mirrored });
        self.follow_mirror(window, cx);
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
        let result = self.open_screen(key, window, cx);
        self.report(result, window, cx);
        self.focus_composer(window, cx);
    }

    fn open_screen(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let spot = self.client.voice().context("join their voice channel first")?;
        let call = self.call.as_mut().context("join their voice channel first")?;
        // One screen at a time. Let go of the old one first, so it is not left arriving if the new one fails.
        self.client.stop_watching();
        call.watching = None;
        let who = profile::known(&self.client, &self.client.node(), Some(spot.server), &key);
        let name = who.map_or_else(String::new, |who| who.name.to_string());
        let pictures = self.client.watch(key)?;
        let result = self.start_watching(key, name, pictures, window, cx);
        if result.is_err() {
            self.client.stop_watching();
        }
        result
    }

    fn start_watching(
        &mut self,
        from: Key,
        name: String,
        pictures: Pictures,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let viewer = Viewer::start(format!("{name}'s screen"), pictures, self.client.picture_lost())?;
        self.build_stage(viewer.surface(), from, &name, window, cx)?;
        if let Some(call) = &mut self.call {
            call.watching = Some(Watching { from, name, viewer, place: Place::Stage, seen: Default::default() });
        }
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
        self.follow_mirror(window, cx);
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
        let mut brought_back = false;
        if let Some(watching) = &mut call.watching {
            if watching.viewer.failed() {
                notes.extend(watching.viewer.problem().map(|text| (NotificationType::Error, text)));
                self.client.stop_watching();
                call.watching = None;
                cx.notify();
            } else if self.client.watching() != Some(watching.from) {
                notes.push((NotificationType::Info, format!("{} stopped sharing", watching.name)));
                call.watching = None;
                cx.notify();
            } else {
                // The person closed its window.
                brought_back = watching.place == Place::Outside && !watching.viewer.is_outside();
                let numbers = self.stage.awake.then(|| watching.viewer.stats());
                let seen = (watching.viewer.has_picture(), numbers);
                if seen != watching.seen {
                    watching.seen = seen;
                    cx.notify();
                }
            }
        }
        let numbers = call.sharing.as_ref().map(|sharing| sharing.lines(self.client.watchers()));
        if numbers != call.numbers {
            call.numbers = numbers;
            cx.notify();
        }
        if brought_back {
            self.show_stage(window, cx);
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
            .rounded(corner(8., cx))
            .bg(palette(cx).alarm)
            .text_color(rgb(0xFFFFFF))
            .text_size(letters(10., cx))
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
                .aria_label(sharing.label(watchers))
                .test_support()
                .px_1()
                .text_size(letters(11., cx))
                .text_color(p.muted)
                .child(
                    div()
                        .text_size(letters(12., cx))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.bright)
                        .child(sharing.title()),
                )
                .children(sharing.lines((watchers, loss)).into_iter().map(|line| div().child(line)))
                .when(!sharing.mirrored, |this| {
                    let show = Button::new("show-own-stream")
                        .label("Show preview")
                        .accessibility_label("Show the preview of your stream")
                        .xsmall()
                        .on_click(cx.listener(|app, _, window, cx| app.show_mirror(true, window, cx)));
                    this.child(div().pt_1().flex().child(show))
                })
                .into_any_element(),
        );
    }
    if let Some(watching) = &call.watching {
        let text = format!("Watching {}", watching.title());
        // On the stage, there are buttons for all of this.
        let show = match watching.place {
            Place::Stage => None,
            Place::Outside => Some("Show here"),
            Place::Nowhere => Some("Show"),
        };
        let show = show.map(|label| {
            Button::new("show-stage")
                .label(label)
                .accessibility_label("Show the screen you watch")
                .primary()
                .xsmall()
                .on_click(cx.listener(|app, _, window, cx| app.show_stage(window, cx)))
        });
        let stop = Button::new("stop-watching").label("Stop").accessibility_label("Stop watching").xsmall().on_click(
            cx.listener(|app, _, window, cx| {
                app.stop_watching(cx);
                app.focus_composer(window, cx);
            }),
        );
        let (beside, below) = if show.is_none() { (Some(stop), None) } else { (None, Some(stop)) };
        parts.push(
            div()
                .id("watch-status")
                .aria_label(text.clone())
                .test_support()
                .px_1()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().flex_1().min_w_0().truncate().text_size(letters(12., cx)).child(text))
                        .children(beside),
                )
                .children(below.map(|stop| div().flex().gap_2().children(show).child(stop)))
                .into_any_element(),
        );
    }
    parts
}
