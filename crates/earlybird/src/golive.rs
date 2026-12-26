//! The window for going live: picking a screen or an app, seeing what others will see, and how sharp it will be.

use std::sync::Arc;

use anyhow::Result;
use earlybird_core::Node;
use earlybird_screen::{Picture, Preview, Quality, Source, glimpses, is_for_calls};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Icon, Selectable, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;
use image::{Frame, RgbaImage};

use crate::app::Earlybird;
use crate::design::{heading, is_skies, letters};
use crate::ease::Reachable;
use crate::profile::small_heading;
use crate::skies;
use crate::theme::palette;

/// Settings remembering how we last shared.
const QUALITY: &str = "share/quality";
const FPS: &str = "share/fps";
const SOUND: &str = "share/sound";

const RATES: [u32; 2] = [30, 60];

const PREVIEW_FPS: u32 = 15;

/// How large everything is, in one of the designs.
struct Sizes {
    width: f32,
    /// The list of what there is to share, and the small pictures in it.
    list: f32,
    glimpse: (f32, f32),
    preview: (f32, f32),
    /// How much of the window is needed for all but the preview, which gives way in a low window.
    rest: f32,
}

impl Sizes {
    fn now(cx: &App) -> Self {
        if is_skies(cx) {
            Self { width: 912., list: 248., glimpse: (74., 44.), preview: (604., 340.), rest: 372. }
        } else {
            Self { width: 800., list: 272., glimpse: (96., 54.), preview: (464., 261.), rest: 368. }
        }
    }
}

/// How to share.
#[derive(Clone, Copy)]
pub struct Choice {
    pub quality: Quality,
    pub fps: u32,
    pub sound: bool,
}

impl Choice {
    fn saved(node: &Node) -> Self {
        let number = |key| node.setting(key).and_then(|v| v.parse::<u32>().ok());
        let lines = number(QUALITY);
        Self {
            quality: Quality::ALL.into_iter().find(|q| Some(q.lines()) == lines).unwrap_or(Quality::P1080),
            fps: number(FPS).filter(|fps| RATES.contains(fps)).unwrap_or(60),
            sound: node.setting(SOUND).as_deref() != Some("off"),
        }
    }

    fn save(self, node: &Node) -> Result<()> {
        node.set_setting(QUALITY, &self.quality.lines().to_string())?;
        node.set_setting(FPS, &self.fps.to_string())?;
        node.set_setting(SOUND, if self.sound { "on" } else { "off" })
    }
}

/// What there is to share. Test builds never look at the real screen: they get the test pattern, and windows that the
/// test made itself, as "handle:title" between semicolons.
fn sources() -> Vec<Source> {
    if !cfg!(feature = "driver") {
        return earlybird_screen::sources();
    }
    let windows = std::env::var("EARLYBIRD_TEST_WINDOWS").unwrap_or_default();
    let window = |one: &str| {
        let (handle, title) = one.split_once(':')?;
        Some(Source::Window { handle: handle.parse().ok()?, title: title.to_owned(), minimized: false })
    };
    std::iter::once(Source::Pattern).chain(windows.split(';').filter_map(window)).collect()
}

/// Sends the cameras there are, once they are found. Test builds never look for real ones.
fn cameras() -> async_channel::Receiver<Vec<Source>> {
    let (sender, found) = async_channel::bounded(1);
    if cfg!(feature = "driver") {
        let one = |name: String| Source::Camera { id: name.clone(), name };
        let _ = sender.try_send(std::env::var("EARLYBIRD_TEST_CAMERA").ok().map(one).into_iter().collect());
    } else {
        // Without them there are still the screens.
        let _ = earlybird_screen::cameras(sender);
    }
    found
}

struct GoLive {
    app: Entity<Earlybird>,
    focus: FocusHandle,
    sources: Vec<Source>,
    /// A small picture of each, where there is one.
    glimpses: Vec<Option<Arc<RenderImage>>>,
    chosen: usize,
    choice: Choice,
    /// What the chosen one shows now.
    picture: Option<Arc<RenderImage>>,
    problem: Option<SharedString>,
    /// The chosen one is for calls, so its sound is not shared.
    for_calls: bool,
    live: Option<Preview>,
    _watching: Task<()>,
    _glimpsing: Task<()>,
    _finding: Task<()>,
    _closing: Subscription,
}

pub fn open(app: &mut Earlybird, window: &mut Window, cx: &mut Context<Earlybird>) {
    let choice = Choice::saved(&app.client.node());
    let (entity, scale) = (cx.entity(), window.scale_factor());
    let golive = cx.new(|cx| GoLive::new(entity, choice, scale, cx));
    // The keyboard comes along once the pop-up is open, so that Enter goes live.
    let focus = golive.read(cx).focus.clone();
    window.defer(cx, move |window, cx| focus.focus(window, cx));
    window.open_dialog(cx, move |dialog, window, cx| {
        let on_enter = golive.clone();
        let width = px(Sizes::now(cx).width).min(window.viewport_size().width - px(40.));
        let dialog = if is_skies(cx) {
            // The heading is above the list, so that the preview gets the whole height.
            dialog.p(px(24.)).rounded(px(26.)).close_button(false)
        } else {
            dialog.title("Share your screen")
        };
        dialog.w(width).child(golive.clone()).on_ok(move |_, window, cx| {
            on_enter.update(cx, |this, cx| this.go(window, cx));
            false
        })
    });
}

pub fn image(picture: Picture) -> Option<Arc<RenderImage>> {
    // The toolkit wants blue first too, whatever this type is called.
    let pixels = RgbaImage::from_raw(picture.width, picture.height, picture.pixels)?;
    Some(Arc::new(RenderImage::new(vec![Frame::new(pixels)])))
}

impl GoLive {
    fn new(app: Entity<Earlybird>, choice: Choice, scale: f32, cx: &mut Context<Self>) -> Self {
        let sources = sources();
        let (sender, found) = async_channel::unbounded();
        let (width, height) = Sizes::now(cx).glimpse;
        let room = ((width * scale) as u32, (height * scale) as u32);
        // Without them there are icons.
        let _ = glimpses(sources.clone(), room, sender);
        let glimpsing = cx.spawn(async move |this, cx| {
            while let Ok((place, picture)) = found.recv().await {
                let shown = this.update(cx, |this: &mut Self, cx| {
                    this.glimpses[place] = image(picture);
                    cx.notify();
                });
                if shown.is_err() {
                    break;
                }
            }
        });
        let found = cameras();
        let finding = cx.spawn(async move |this, cx| {
            let Ok(cameras) = found.recv().await else { return };
            // They come last, so that the others keep their places. No glimpse of them: that would turn them on.
            let _ = this.update(cx, |this: &mut Self, cx| {
                this.glimpses.extend(cameras.iter().map(|_| None));
                this.sources.extend(cameras);
                cx.notify();
            });
        });
        let closing = cx.on_release(|this, cx| {
            let pictures: Vec<_> = this.glimpses.drain(..).flatten().chain(this.picture.take()).collect();
            // Not while a window is being drawn: they could not be taken out of that one.
            cx.defer(move |cx| pictures.into_iter().for_each(|picture| cx.drop_image(picture, None)));
        });
        let mut this = Self {
            app,
            focus: cx.focus_handle(),
            glimpses: vec![None; sources.len()],
            sources,
            chosen: 0,
            choice,
            picture: None,
            problem: None,
            for_calls: false,
            live: None,
            _watching: Task::ready(()),
            _glimpsing: glimpsing,
            _finding: finding,
            _closing: closing,
        };
        this.look(scale, cx);
        this
    }

    /// Starts showing the chosen one.
    fn look(&mut self, scale: f32, cx: &mut Context<Self>) {
        self.live = None;
        self.problem = None;
        self.show(None, cx);
        let Some(source) = self.sources.get(self.chosen).cloned() else { return };
        self.for_calls = is_for_calls(&source);
        let (sender, pictures) = async_channel::bounded(1);
        let (width, height) = Sizes::now(cx).preview;
        let room = ((width * scale) as u32, (height * scale) as u32);
        match Preview::start(source, room, PREVIEW_FPS, sender) {
            Ok(live) => self.live = Some(live),
            Err(error) => self.problem = Some(format!("{error:#}").into()),
        }
        self._watching = cx.spawn(async move |this, cx| {
            while let Ok(picture) = pictures.recv().await {
                let shown = this.update(cx, |this, cx| match picture {
                    Ok(picture) => this.show(image(picture), cx),
                    Err(error) => {
                        this.problem = Some(format!("This cannot be shown: {error:#}.").into());
                        this.show(None, cx);
                    }
                });
                if shown.is_err() {
                    break;
                }
            }
        });
    }

    fn show(&mut self, picture: Option<Arc<RenderImage>>, cx: &mut Context<Self>) {
        if let Some(before) = std::mem::replace(&mut self.picture, picture) {
            cx.drop_image(before, None);
        }
        cx.notify();
    }

    /// The sharpest that makes sense for the chosen one. A window can be as large as the largest screen.
    fn best(&self) -> Quality {
        let of = |source: &Source| match source {
            Source::Screen { width, height, .. } => Some(Quality::best_for((*width, *height))),
            _ => None,
        };
        let chosen = self.sources.get(self.chosen).and_then(of);
        chosen.or_else(|| self.sources.iter().filter_map(of).max()).unwrap_or(Quality::P1440)
    }

    fn is_camera(&self) -> bool {
        matches!(self.sources.get(self.chosen), Some(Source::Camera { .. }))
    }

    fn go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.sources.get(self.chosen).cloned() else { return };
        // What was asked for is remembered, whatever this screen can do.
        let (asked, choice) = (
            self.choice,
            Choice {
                quality: self.choice.quality.min(self.best()),
                sound: self.choice.sound && !self.is_camera(),
                ..self.choice
            },
        );
        window.close_dialog(cx);
        self.app.update(cx, |app, cx| {
            let saved = asked.save(&app.client.node());
            app.report(saved, window, cx);
            app.start_share(source, choice, window, cx);
        });
    }

    /// One thing to share, in the list.
    fn row(&self, n: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = palette(cx);
        let (skies, (width, height)) = (is_skies(cx), Sizes::now(cx).glimpse);
        let (source, on) = (&self.sources[n], n == self.chosen);
        let (icon, name) = match source {
            Source::Window { title, .. } => (IconName::AppWindow, title.clone()),
            Source::Camera { name, .. } => (IconName::Camera, name.clone()),
            _ => (IconName::Monitor, source.name()),
        };
        let round = if skies { px(10.) } else { px(4.) };
        let small = div()
            .flex_none()
            .w(px(width))
            .h(px(height))
            .rounded(round)
            .bg(p.rail)
            .flex()
            .items_center()
            .justify_center()
            .map(|this| match &self.glimpses[n] {
                Some(picture) => {
                    this.child(img(picture.clone()).size_full().object_fit(ObjectFit::Contain).rounded(round))
                }
                None => this.child(Icon::new(icon).size_5().text_color(p.muted)),
            });
        let words = div().flex_1().min_w_0();
        let words = if skies {
            let (name, about) = said(source);
            let about = about.map(|about| div().truncate().text_size(px(14.)).text_color(p.secondary).child(about));
            let name =
                div().truncate().text_size(px(16.)).font_weight(FontWeight::BOLD).text_color(p.bright).child(name);
            words.line_height(px(20.)).child(name).children(about)
        } else {
            let words = words.line_clamp(2).text_ellipsis().text_size(px(13.)).line_height(px(17.));
            words.text_color(if on { p.bright } else { p.text }).child(name.clone())
        };
        div()
            .id(("source", n))
            .aria_label(name)
            .test_support()
            .flex_none()
            .p(px(6.))
            .flex()
            .items_center()
            .gap_3()
            .rounded(if skies { px(16.) } else { px(8.) })
            .cursor_pointer()
            .reachable(cx)
            .border_2()
            .border_color(if on { p.accent } else { p.accent.opacity(0.) })
            .when(on, |this| this.bg(p.active))
            .when(!on, |this| this.hover(|s| s.bg(p.hover)))
            .child(small)
            .child(words)
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.chosen != n {
                    this.chosen = n;
                    this.look(window.scale_factor(), cx);
                }
            }))
    }

    fn preview(&self, height: f32, cx: &App) -> Div {
        let p = palette(cx);
        let minimized = matches!(self.sources.get(self.chosen), Some(Source::Window { minimized: true, .. }));
        let words = |text: SharedString| {
            div().w_full().px_6().whitespace_normal().text_center().text_color(p.secondary).child(text)
        };
        let round = if is_skies(cx) { px(20.) } else { px(8.) };
        let frame = div().w_full().h(px(height)).rounded(round).bg(p.rail).overflow_hidden();
        let frame = frame.flex().items_center().justify_center();
        match (&self.picture, &self.problem) {
            (Some(picture), _) => frame.child(
                div()
                    .id("preview")
                    .aria_label("Preview")
                    .test_support()
                    .size_full()
                    // Without this a tall picture gets the height that goes with this width, and most is cut off.
                    .flex()
                    .child(img(picture.clone()).size_full().object_fit(ObjectFit::Contain).rounded(round)),
            ),
            (None, Some(problem)) => frame.child(words(problem.clone())),
            (None, None) if minimized => {
                frame.child(words("This window is minimized. Others see it once you open it.".into()))
            }
            (None, None) => frame.child(Spinner::new().color(p.secondary)),
        }
    }
}

/// What a source is called in Skies, and what is said below that. Most windows put what is open in them before the name
/// of the app.
fn said(source: &Source) -> (String, Option<String>) {
    match source {
        Source::Screen { width, height, .. } => (source.name(), Some(format!("{width} by {height}"))),
        Source::Window { title, .. } => {
            let parted = [" - ", " – ", " — "].iter().filter_map(|dash| title.rsplit_once(dash));
            match parted.max_by_key(|(open, _)| open.len()) {
                Some((open, app)) if !open.trim().is_empty() && !app.trim().is_empty() => {
                    (app.trim().to_owned(), Some(open.trim().to_owned()))
                }
                _ => (title.clone(), None),
            }
        }
        Source::Camera { .. } | Source::Pattern => (source.name(), None),
    }
}

/// A few things of which one is chosen. In Skies they are one long button.
fn choices(buttons: Vec<(Button, bool)>, cx: &App) -> Div {
    let skies = is_skies(cx);
    let buttons = buttons.into_iter().map(move |(button, on)| {
        let button = button.selected(on).when(on, |this| this.primary());
        if !skies {
            return button;
        }
        button.when(!on, |this| this.ghost()).h(px(44.)).px(px(16.)).rounded(px(14.)).cursor_pointer()
    });
    let row = div().flex().children(buttons);
    if skies { row.p(px(4.)).rounded(px(18.)).bg(palette(cx).surface) } else { row.gap_2() }
}

impl Render for GoLive {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let (skies, sizes) = (is_skies(cx), Sizes::now(cx));
        let is_camera = |source: &Source| matches!(source, Source::Camera { .. });
        let all = self.sources.len();
        let cameras = self.sources.iter().position(is_camera).unwrap_or(all);
        let screens = self.sources[..cameras].iter().filter(|s| !matches!(s, Source::Window { .. })).count();
        let mut list =
            div().id("share-sources").w_full().flex_1().min_h_0().overflow_y_scroll().flex().flex_col().gap_1().pr_1();
        for (title, group) in [("SCREENS", 0..screens), ("CAMERAS", cameras..all), ("APPS", screens..cameras)] {
            if !group.is_empty() {
                list = list.child(small_heading(title, cx).flex_none().px_2().pt_1());
                list = list.children(group.map(|n| self.row(n, cx)).collect::<Vec<_>>());
            }
        }
        let list = div()
            .w(px(sizes.list))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .when(skies, |this| this.child(heading(22., cx).px_2().pb(px(10.)).child("Share your screen")))
            .child(list);

        let best = self.best();
        let quality = self.choice.quality.min(best);
        let qualities = Quality::ALL.into_iter().map(|one| {
            let button = Button::new(("quality", one.lines() as usize))
                .label(format!("{}p", one.lines()))
                .when(one > best, |this| this.disabled(true).tooltip("Your screen is not that sharp"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.choice.quality = one;
                    cx.notify();
                }));
            (button, one == quality)
        });
        let qualities = choices(qualities.collect(), cx);
        let rates = RATES.into_iter().map(|fps| {
            let label = if skies { fps.to_string() } else { format!("{fps} fps") };
            let button = Button::new(("fps", fps as usize))
                .label(label)
                .accessibility_label(format!("{fps} fps"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.choice.fps = fps;
                    cx.notify();
                }));
            (button, fps == self.choice.fps)
        });
        let rates = choices(rates.collect(), cx);
        let part = |title, inside: Div| {
            div().flex().flex_col().items_start().gap_2().child(small_heading(title, cx)).child(inside)
        };
        let [sharp, often] = if skies { ["SHARPNESS", "PICTURES A SECOND"] } else { ["QUALITY", "FRAME RATE"] };
        let how = div().flex().gap(px(28.)).child(part(sharp, qualities)).child(part(often, rates));

        let app = matches!(self.sources.get(self.chosen), Some(Source::Window { .. }));
        let silent = self.for_calls || self.is_camera();
        let sound = if app { "Share the app's sound too" } else { "Share the computer's sound too" };
        let calls = match (self.for_calls, app) {
            _ if self.is_camera() => "A camera has no sound: you are heard through your microphone, as always.",
            (true, _) => "This app is for calls, so its sound is never shared.",
            (_, true) => "Nobody hears your call twice: it is never part of the sound.",
            (_, false) => "Calls are left out: this one, and those in Discord and other apps for calls.",
        };
        let switch = Switch::new("sound")
            .checked(self.choice.sound && !silent)
            .disabled(silent)
            .accessibility_label(sound)
            .on_click(cx.listener(|this, on: &bool, _, cx| {
                this.choice.sound = *on;
                cx.notify();
            }));
        let name = div().text_color(p.text);
        let name = if skies { name.text_size(px(16.)).font_weight(FontWeight::BOLD) } else { name.text_size(px(14.)) };
        let small = |text: String| div().text_size(letters(12., cx)).text_color(p.muted).child(text);
        let sound = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .child(div().min_w_0().child(name.child(sound)).child(small(calls.to_owned())))
            .child(switch);
        let cost = small(format!(
            "Uses about {} Mbit/s of your upload for each person watching.",
            quality.bitrate(self.choice.fps) / 1_000_000
        ));

        let button = |id: &'static str, kind| if skies { skies::button(id, kind, cx) } else { Button::new(id) };
        let cancel = button("cancel", skies::Kind::Quiet).label("Cancel");
        let cancel = if skies { cancel.bg(p.surface) } else { cancel.ghost() };
        let go = button("go-live", skies::Kind::Main).primary().icon(Icon::new(IconName::MonitorUp)).label("Go live");
        let go = go.disabled(self.sources.is_empty()).on_click(cx.listener(|this, _, window, cx| this.go(window, cx)));
        let buttons =
            div().flex_none().flex().gap_2().child(cancel.on_click(|_, window, cx| window.close_dialog(cx))).child(go);

        let height = (window.viewport_size().height - px(sizes.rest)).min(px(sizes.preview.1)).max(px(110.));
        let height = f32::from(height);
        let right = div().flex_1().min_w_0().flex().flex_col().gap_4();
        let right = right.child(self.preview(height, cx)).child(how).child(sound);
        let whole = div().track_focus(&self.focus).flex();
        if skies {
            let last = div().pt_1().flex().items_center().gap_4();
            let last = last.child(cost.flex_1().min_w_0()).child(buttons);
            return whole.h(px(height + 236.)).gap(px(24.)).child(list).child(right.child(last));
        }
        let all = div().h(px(height + 172.)).flex().gap_4().child(list).child(right.child(cost));
        whole.flex_col().gap_4().child(all).child(div().flex().justify_end().child(buttons))
    }
}

#[cfg(test)]
mod tests {
    use earlybird_screen::Source;

    use super::said;

    #[test]
    fn a_window_is_called_by_its_app() {
        let called = |title: &str| said(&Source::Window { handle: 1, title: title.to_owned(), minimized: false });
        let two = |app: &str, open: &str| (app.to_owned(), Some(open.to_owned()));
        assert_eq!(called("Notes - Notepad"), two("Notepad", "Notes"));
        assert_eq!(called("a - b – Mozilla Firefox"), two("Mozilla Firefox", "a - b"));
        assert_eq!(called("Test game"), ("Test game".to_owned(), None));
        assert_eq!(called(" - Paint"), (" - Paint".to_owned(), None));
        let screen = Source::Screen { handle: 1, number: 2, main: false, width: 2560, height: 1440 };
        assert_eq!(said(&screen), two("Screen 2", "2560 by 1440"));
    }
}
