//! Our own stream while others can watch it: a small picture in a corner of the window, wherever we go in the app. It is
//! captured apart from the stream, so the stream never waits for it, and only while somebody can see it. It can be dragged
//! anywhere in the window.

use std::sync::Arc;

use earlybird_screen::{Preview, Source};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::TITLE_BAR_HEIGHT;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::design::{Design, corner, letters, style};
use crate::golive::image;
use crate::skies::frame::TOP;
use crate::stage::control;
use crate::theme::palette;

/// The setting for whether it is there. Whoever put it away does not get it back with the next stream.
const SHOWN: &str = "share/preview";
/// The setting for where it was dragged to.
const SPOT: &str = "share/preview-spot";

const SIZE: (f32, f32) = (320., 180.);
/// Between it and the edge of the window, and what is above it, until it is dragged somewhere else.
const EDGE: f32 = 16.;
/// How close to the edge of the window it can be dragged.
const NEAR: f32 = 8.;
const FPS: u32 = 15;

pub struct Mirror {
    app: WeakEntity<Earlybird>,
    source: Source,
    /// Whether it follows the screen. If not, that costs nothing.
    on: bool,
    picture: Option<Arc<RenderImage>>,
    problem: Option<SharedString>,
    /// Where it was dragged to, as parts of the way across the room it has and down it. So it stays in the window, and in
    /// the same corner, however large that is.
    spot: Option<Point<f32>>,
    /// Where on it the pointer holds it, while it is dragged.
    held: Option<Point<Pixels>>,
    live: Option<Preview>,
    _watching: Task<()>,
    _closing: Subscription,
}

impl Mirror {
    /// `spot` is where it was the last time, if it was dragged.
    pub fn new(app: WeakEntity<Earlybird>, source: Source, spot: Option<Point<f32>>, cx: &mut Context<Self>) -> Self {
        let closing = cx.on_release(|this, cx| {
            let picture = this.picture.take();
            // Not while a window is being drawn: it could not be taken out of that one.
            cx.defer(move |cx| picture.into_iter().for_each(|picture| cx.drop_image(picture, None)));
        });
        Self {
            app,
            source,
            on: false,
            picture: None,
            problem: None,
            spot,
            held: None,
            live: None,
            _watching: Task::ready(()),
            _closing: closing,
        }
    }

    /// Starts or stops following the screen.
    fn follow(&mut self, on: bool, scale: f32, cx: &mut Context<Self>) {
        if self.on == on {
            return;
        }
        (self.on, self.live, self.problem) = (on, None, None);
        self._watching = Task::ready(());
        self.show(None, cx);
        if !on {
            return;
        }
        let (sender, pictures) = async_channel::bounded(1);
        let room = ((SIZE.0 * scale) as u32, (SIZE.1 * scale) as u32);
        match Preview::start(self.source.clone(), room, FPS, sender) {
            Ok(live) => self.live = Some(live),
            Err(error) => self.problem = Some(format!("{error:#}").into()),
        }
        self._watching = cx.spawn(async move |this, cx| {
            while let Ok(picture) = pictures.recv().await {
                let shown = this.update(cx, |this, cx| match picture {
                    Ok(picture) => this.show(image(picture), cx),
                    Err(error) => {
                        this.problem = Some(format!("{error:#}").into());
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

    /// Where its upper left corner is.
    fn place(&self, window: &Window, cx: &App) -> Point<Pixels> {
        let room = room(window);
        let place = match self.spot {
            Some(spot) => room.origin + point(room.size.width * spot.x, room.size.height * spot.y),
            None => {
                let skies = self.app.upgrade().is_some_and(|app| app.read(cx).design == Design::Skies);
                let bars = if skies { px(TOP) } else { TITLE_BAR_HEIGHT };
                point(room.right() + px(NEAR - EDGE), bars + px(style(cx).header + 12.))
            }
        };
        place.max(&room.origin).min(&room.bottom_right())
    }

    fn take_hold(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.held = Some(event.position - self.place(window, cx));
        cx.notify();
    }

    /// The pointer moved, perhaps with the preview in its hand.
    fn drag(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(held) = self.held else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            return self.let_go(window, cx);
        }
        let room = room(window);
        let to = event.position - held - room.origin;
        let part = |to: Pixels, all: Pixels| if all > px(0.) { (to / all).clamp(0., 1.) } else { 0. };
        self.spot = Some(point(part(to.x, room.size.width), part(to.y, room.size.height)));
        cx.notify();
    }

    fn let_go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.held.take().is_none() {
            return;
        }
        cx.notify();
        let Some(spot) = self.spot else { return };
        let _ = self.app.update(cx, |app, cx| {
            let saved = app.client.node().set_setting(SPOT, &format!("{} {}", spot.x, spot.y));
            app.report(saved, window, cx);
        });
    }
}

fn read_spot(saved: &str) -> Option<Point<f32>> {
    let (x, y) = saved.split_once(' ')?;
    let part = |text: &str| text.parse::<f32>().ok().filter(|part| (0. ..=1.).contains(part));
    Some(point(part(x)?, part(y)?))
}

/// Where its upper left corner can be: anywhere that leaves all of it in the window, and the window's own buttons free.
fn room(window: &Window) -> Bounds<Pixels> {
    let from = point(px(NEAR), TITLE_BAR_HEIGHT);
    let all = window.viewport_size();
    let to = point(all.width - px(SIZE.0 + NEAR), all.height - px(SIZE.1 + NEAR));
    Bounds::from_corners(from, to.max(&from))
}

/// Follows the pointer while the preview is dragged, also where it is no longer on it.
fn hand(mirror: Entity<Mirror>) -> impl IntoElement {
    let listen = move |_: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        let drop = mirror.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture {
                mirror.update(cx, |mirror, cx| mirror.drag(event, window, cx));
            }
        });
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                drop.update(cx, |mirror, cx| mirror.let_go(window, cx));
            }
        });
    };
    canvas(|_, _, _| (), listen).absolute().inset_0()
}

impl Render for Mirror {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let place = self.place(window, cx);
        let round = corner(8., cx);
        let numbers = self.app.upgrade().and_then(|app| app.read(cx).call.as_ref()?.sharing.as_ref()?.numbers());
        let words = |title: &'static str, line: SharedString| {
            div()
                .px_4()
                .flex()
                .flex_col()
                .items_center()
                .gap_1()
                .text_center()
                .child(div().text_size(px(14.)).font_weight(FontWeight::BOLD).child(title))
                .child(div().text_size(letters(12., cx)).text_color(white().opacity(0.75)).child(line))
        };
        let inside = match (&self.picture, &self.problem) {
            (Some(picture), _) => div()
                .id("own-picture")
                .aria_label("What others see")
                .test_support()
                .size_full()
                .flex()
                .child(img(picture.clone()).size_full().object_fit(ObjectFit::Contain).rounded(round))
                .into_any_element(),
            (None, Some(problem)) => words("There is no preview", problem.clone()).into_any_element(),
            (None, None) if !self.on => {
                words("Your stream is still running", "The preview is paused until you are back.".into())
                    .into_any_element()
            }
            (None, None) => Spinner::new().color(white().opacity(0.7)).into_any_element(),
        };
        let mark = || {
            div()
                .flex_none()
                .px(px(6.))
                .rounded(px(6.))
                .text_size(letters(10., cx))
                .line_height(px(18.))
                .font_weight(FontWeight::BOLD)
        };
        let marks = div()
            .absolute()
            .top(px(8.))
            .left(px(8.))
            .flex()
            .gap_1()
            .child(mark().bg(palette(cx).alarm).child("LIVE"))
            .children(numbers.map(|numbers| mark().bg(black().opacity(0.6)).child(numbers)));
        let app = self.app.clone();
        let away = control("hide-own-stream", IconName::Minus, "Minimize the preview", move |_, window, cx| {
            let _ = app.update(cx, |app, cx| app.show_mirror(false, window, cx));
        });
        div()
            .id("own-stream")
            .aria_label("Your stream")
            .test_support()
            .absolute()
            .left(place.x)
            .top(place.y)
            .w(px(SIZE.0))
            .h(px(SIZE.1))
            .occlude()
            .map(|this| if self.held.is_some() { this.cursor_grabbing() } else { this.cursor_grab() })
            .on_mouse_down(MouseButton::Left, cx.listener(Self::take_hold))
            .flex()
            .items_center()
            .justify_center()
            .rounded(round)
            .bg(black())
            .text_color(white())
            .shadow_lg()
            .child(hand(cx.entity()))
            .child(inside)
            .child(marks)
            .child(div().absolute().top(px(4.)).right(px(4.)).rounded(px(6.)).bg(black().opacity(0.6)).child(away))
            // Over the picture, which would cover a border of its own.
            .child(div().absolute().inset_0().rounded(round).border_1().border_color(white().opacity(0.2)))
    }
}

impl Earlybird {
    /// Whether the preview of our stream was there last time, or never put away.
    pub fn wants_mirror(&self) -> bool {
        self.client.node().setting(SHOWN).as_deref() != Some("off")
    }

    /// Where it was dragged to, if it was.
    pub fn mirror_spot(&self) -> Option<Point<f32>> {
        read_spot(&self.client.node().setting(SPOT)?)
    }

    /// Brings the preview of our stream back, or puts it away.
    pub fn show_mirror(&mut self, show: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sharing) = self.call.as_mut().and_then(|call| call.sharing.as_mut()) else { return };
        sharing.mirrored = show;
        let saved = self.client.node().set_setting(SHOWN, if show { "on" } else { "off" });
        self.report(saved, window, cx);
        self.follow_mirror(window, cx);
        self.focus_composer(window, cx);
        cx.notify();
    }

    /// Has the preview follow our screen only while it can be seen. Asked all the time.
    pub fn follow_mirror(&self, window: &Window, cx: &mut Context<Self>) {
        let Some(sharing) = self.call.as_ref().and_then(|call| call.sharing.as_ref()) else { return };
        // The windows of test builds never come to the front.
        let here = cfg!(feature = "driver") || window.is_window_active();
        let on = here && sharing.mirrored && !self.stage_is_full();
        if sharing.mirror.read(cx).on != on {
            sharing.mirror.update(cx, |mirror, cx| mirror.follow(on, window.scale_factor(), cx));
        }
    }
}

/// The preview of our stream, over everything else.
pub fn view(app: &Earlybird) -> Option<AnyElement> {
    let sharing = app.call.as_ref()?.sharing.as_ref()?;
    let shown = sharing.mirrored && !app.stage_is_full();
    // Later than the rest, as the screen we watch would cover it otherwise.
    shown.then(|| deferred(sharing.mirror.clone()).into_any_element())
}

#[cfg(test)]
mod tests {
    use gpui_kit::point;

    use super::read_spot;

    #[test]
    fn it_returns_only_to_a_place_that_is_in_the_window() {
        assert_eq!(read_spot("0.25 1"), Some(point(0.25, 1.)));
        for wrong in ["", "0.5", "0.5 1.2", "-1 0", "NaN 0", "a b"] {
            assert_eq!(read_spot(wrong), None, "{wrong}");
        }
    }
}
