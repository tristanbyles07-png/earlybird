//! Someone's screen in the main window: in the place of the chat, or over the whole screen. The viewer draws the picture
//! itself, into a part of the window that is handed to it. The controls that the pointer brings up go over that.

use std::time::{Duration, Instant};

use anyhow::Result;
use earlybird_core::{Key, Node};
use earlybird_screen::{Corners, Surface};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;
use windows::Win32::UI::WindowsAndMessaging::SetCursor;

use crate::app::Earlybird;
use crate::binds::{Does, hint};
use crate::design::{Design, letters};
use crate::ease::Reachable;
use crate::screen::{Place, Watching};
use crate::skies::frame::ROUND;
use crate::volume::{self, Panel};

/// How long the controls stay once the pointer is still.
const REST: Duration = Duration::from_millis(2500);
/// How high the bar at the bottom is. With the pointer on it, the controls stay.
const BAR: f32 = 64.;

/// The setting for whether the conversation is beside the voice channel we are in.
const CHAT: &str = "lounge/chat";

/// What the main window has for the screen we watch.
#[derive(Default)]
pub struct Stage {
    /// The part of the window that the viewer draws.
    patch: Option<WindowCompositionSurface>,
    volume: Option<Entity<Panel>>,
    /// Whether it takes up the whole screen.
    full: bool,
    /// Whether the conversation stays beside it, if there is room for both. Skies only.
    pub chat: bool,
    /// Whether the controls are there.
    pub awake: bool,
    /// Whether the last click was on the picture itself, so that another makes it a double-click.
    clicked: bool,
    pointer: Point<Pixels>,
    moved: Option<Instant>,
    /// Takes the controls away again.
    _resting: Option<Task<()>>,
}

impl Stage {
    /// As it was left the last time.
    pub fn of(node: &Node) -> Self {
        Self { chat: node.setting(CHAT).as_deref() == Some("on"), ..Self::default() }
    }
}

/// Hands a new part of the window to the viewer.
fn patch(surface: &Surface, window: &Window) -> Result<WindowCompositionSurface> {
    let patch = window.enable_window_composition()?.create_native_surface()?;
    let place = patch.platform_surface()?;
    place.set_visible(false)?;
    surface.show_in(place.platform_handle()?)?;
    // After trouble with the graphics card, the window has new ones of everything.
    let again = surface.clone();
    place.set_compositor_recreated_callback(std::rc::Rc::new(move |handle| again.show_in(handle)))?;
    Ok(patch)
}

/// The real pixels something covers.
fn pixels(bounds: Bounds<Pixels>, scale: f32) -> Bounds<DevicePixels> {
    let real = |at: Point<Pixels>| at.map(|side| DevicePixels((side.as_f32() * scale).round() as i32));
    Bounds::from_corners(real(bounds.origin), real(bounds.bottom_right()))
}

impl Earlybird {
    pub fn watching(&self) -> Option<&Watching> {
        self.call.as_ref()?.watching.as_ref()
    }

    /// Whether someone's screen is where the chat would be.
    pub fn on_stage(&self) -> bool {
        self.watching().is_some_and(|watching| watching.place == Place::Stage)
    }

    /// Whether someone's screen is all there is to see.
    pub fn stage_is_full(&self) -> bool {
        self.stage.full && self.on_stage()
    }

    /// How round the screen we watch is: like the part of the window it is in.
    fn stage_corners(&self) -> Pixels {
        if self.design == Design::Skies && !self.stage_is_full() { px(ROUND) } else { px(0.) }
    }

    /// Makes the window ready for a screen that is about to be watched.
    pub fn build_stage(
        &mut self,
        surface: &Surface,
        from: Key,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.strike_stage(window);
        self.stage.patch = Some(patch(surface, window)?);
        self.stage.volume = Some(volume::on_stage(self, from, name, cx));
        Ok(())
    }

    /// Gives the part of the window back.
    fn strike_stage(&mut self, window: &Window) {
        self.stage.volume = None;
        if let Some(patch) = self.stage.patch.take()
            && let Ok(composition) = window.enable_window_composition()
        {
            let _ = composition.remove_surface(patch.id());
        }
    }

    /// Shows the screen we watch in this window, wherever it was before.
    pub fn show_stage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(watching) = self.call.as_mut().and_then(|call| call.watching.as_mut()) else { return };
        watching.viewer.bring_back();
        watching.place = Place::Stage;
        self.go_to_lounge(window, cx);
    }

    /// Opens the page of the voice channel we are in. The screen we watch is there, unless it has a window of its own.
    pub fn open_lounge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.in_main(cx, |app, window, cx| app.open_lounge(window, cx)) || self.call.is_none() {
            return;
        }
        if self.watching().is_some_and(|watching| watching.place != Place::Outside) {
            return self.show_stage(window, cx);
        }
        self.go_to_lounge(window, cx);
    }

    fn go_to_lounge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_page(None, window, cx);
        self.lounge = true;
        if self.design == Design::Skies {
            self.moves.stop();
            self.rail.close();
            (self.menu_open, self.members_over) = (false, false);
            // Its server comes with it: the channels beside it are those of the call. A guest does not have it.
            let spot = self.client.voice().filter(|_| self.client.visiting().is_none());
            if let Some(spot) = spot.filter(|spot| self.beside() != Some(spot.server)) {
                (self.server, self.channel) = (Some(spot.server), None);
                (self.friends.open, self.at_home) = (false, false);
            }
        }
        self.focus_composer(window, cx);
        // What was said meanwhile is no longer being read.
        self.refresh(window, cx);
    }

    /// Has the conversation beside the voice channel we are in, or not.
    pub fn show_chat_beside(&mut self, show: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.stage.chat = show;
        let saved = self.client.node().set_setting(CHAT, if show { "on" } else { "off" });
        self.report(saved, window, cx);
        self.focus_composer(window, cx);
        self.refresh(window, cx);
    }

    /// Makes room for something else. The screen we watch can still be heard.
    pub fn clear_stage(&mut self) {
        self.lounge = false;
        let watching = self.call.as_mut().and_then(|call| call.watching.as_mut());
        if let Some(watching) = watching.filter(|watching| watching.place == Place::Stage) {
            watching.place = Place::Nowhere;
        }
    }

    /// Moves the screen we watch to a window of its own.
    pub fn pop_out_stage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(watching) = self.call.as_mut().and_then(|call| call.watching.as_mut()) else { return };
        // Test builds run on a desktop someone may be using, so their windows never take the keyboard.
        watching.viewer.pop_out(!cfg!(feature = "driver"));
        watching.place = Place::Outside;
        self.focus_composer(window, cx);
        self.refresh(window, cx);
    }

    /// Has the screen we watch take up our whole screen, or go back.
    pub fn fill_screen(&mut self, full: bool, window: &mut Window, cx: &mut Context<Self>) {
        let full = full && self.on_stage();
        if self.stage.full != full {
            self.stage.full = full;
            self.stage.clicked = false;
            window.toggle_fullscreen();
            cx.notify();
        }
    }

    pub fn toggle_full(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fill_screen(!self.stage.full, window, cx);
    }

    /// Has the window follow what became of the screen we watch. Asked whenever it is drawn.
    pub fn follow_stage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.on_stage() {
            return;
        }
        self.stage.awake = false;
        // It may have ended, or something else was opened.
        self.fill_screen(false, window, cx);
        if let Some(watching) = self.watching() {
            // Nobody sees it, so it need not be drawn.
            watching.viewer.set_size(0, 0);
        }
        if let Some(patch) = &self.stage.patch {
            let _ = patch.platform_surface().and_then(|place| place.set_visible(false));
            if self.watching().is_none() {
                // Not in the middle of drawing.
                cx.defer_in(window, |app, window, _| {
                    if app.watching().is_none() {
                        app.strike_stage(window);
                    }
                });
            }
        }
    }

    /// The pointer went somewhere. `over`: that is on the stage, which ends at `bottom`.
    fn point_on_stage(
        &mut self,
        over: bool,
        event: &MouseMoveEvent,
        bottom: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Windows also says so when only something under it has changed.
        if self.stage.pointer == event.position {
            return;
        }
        self.stage.pointer = event.position;
        // Someone who drags the volume may leave the stage doing so.
        let busy = event.pressed_button.is_some() && self.stage.awake;
        if !over && !busy {
            return self.rest_stage(cx);
        }
        let on_controls = busy || event.position.y > bottom - px(BAR);
        self.stage.moved = (!on_controls).then(Instant::now);
        if self.stage.awake {
            return;
        }
        self.stage.awake = true;
        self.stage._resting = Some(cx.spawn_in(window, async move |app, cx| {
            loop {
                cx.background_executor().timer(REST / 10).await;
                let resting = app.update_in(cx, |app, window, cx| {
                    let rests = app.stage.moved.is_some_and(|moved| moved.elapsed() >= REST);
                    if rests {
                        app.rest_stage(cx);
                        if app.stage_is_full() && window.is_window_hovered() {
                            // Until it moves again.
                            // SAFETY: a plain call, for the pointer over our own window.
                            unsafe { SetCursor(None) };
                        }
                    }
                    rests || !app.stage.awake
                });
                if resting.unwrap_or(true) {
                    break;
                }
            }
        }));
        cx.notify();
    }

    /// Takes the controls away.
    fn rest_stage(&mut self, cx: &mut Context<Self>) {
        if self.stage.awake {
            self.stage.awake = false;
            cx.notify();
        }
    }
}

/// The part of the window that the viewer draws, kept in the right place, and what follows the pointer there.
fn picture(app: Entity<Earlybird>) -> impl IntoElement {
    let follow = app.clone();
    let place = move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
        let app = app.read(cx);
        let Some((watching, patch)) = app.watching().zip(app.stage.patch.as_ref()) else { return };
        let scale = window.scale_factor();
        let bounds = pixels(bounds, scale);
        let round = (app.stage_corners().as_f32() * scale).round() as u32;
        watching.viewer.set_corners(Corners { left: round, right: round });
        watching.viewer.set_size(bounds.size.width.0.max(0) as u32, bounds.size.height.0.max(0) as u32);
        let shown = patch.platform_surface().and_then(|place| {
            place.set_bounds(bounds)?;
            place.set_visible(watching.viewer.has_picture())
        });
        if let Err(error) = shown {
            eprintln!("the stream could not be placed: {error:#}");
        }
    };
    let listen = move |bounds: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        let leave = follow.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture {
                let over = bounds.contains(&event.position);
                follow.update(cx, |app, cx| app.point_on_stage(over, event, bounds.bottom(), window, cx));
            }
        });
        window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture {
                leave.update(cx, |app, cx| app.rest_stage(cx));
            }
        });
    };
    canvas(place, listen).absolute().inset_0()
}

/// A button over the picture. It looks the same in every theme, as what is behind it does not follow them.
pub fn control(
    id: &'static str,
    icon: IconName,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let label = label.into();
    let tip = label.clone();
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .test_support()
        .occlude()
        .flex_none()
        .size(px(36.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .cursor_pointer()
        .reachable_in(white())
        .hover(|s| s.bg(white().opacity(0.18)))
        .active(|s| s.bg(white().opacity(0.28)))
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .on_click(on_click)
        .child(Icon::new(icon).size(px(20.)).text_color(white()))
}

/// What the pointer brings up: whose screen it is and how it arrives, and what can be done with it.
fn controls(app: &Earlybird, watching: &Watching, cx: &mut Context<Earlybird>) -> impl IntoElement + use<> {
    let dark = |down: bool| {
        let (from, to) = (linear_color_stop(black().opacity(0.75), 0.), linear_color_stop(black().opacity(0.), 1.));
        linear_gradient(if down { 180. } else { 0. }, from, to)
    };
    let stats = watching.viewer.stats();
    let numbers = (stats.width > 0).then(|| stats.text());
    let round = app.stage_corners();
    let top = div()
        .h(px(BAR))
        .rounded_t(round)
        .px_4()
        .pt_3()
        .flex()
        .items_start()
        .gap_3()
        .bg(dark(true))
        .child(div().min_w_0().truncate().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(watching.title()))
        .children(numbers.map(|numbers| {
            div()
                .id("stream-numbers")
                .aria_label(numbers.clone())
                .test_support()
                .flex_none()
                .text_size(letters(12., cx))
                .line_height(px(22.))
                .text_color(white().opacity(0.75))
                .child(numbers)
        }));
    let full = app.stage.full;
    let (icon, label) = match full {
        true => (IconName::Minimize, "Leave full screen (Esc)"),
        false => (IconName::Maximize, "Full screen (F11)"),
    };
    let bottom = div()
        .h(px(BAR))
        .rounded_b(round)
        .px_3()
        .pb_2()
        .flex()
        .items_end()
        .gap_1()
        .bg(dark(false))
        .children(app.stage.volume.clone().map(|volume| div().occlude().w(px(190.)).child(volume)))
        .child(div().flex_1())
        .child(control(
            "stage-out",
            IconName::PictureInPicture2,
            hint("Open in its own window", Does::PopOut, cx),
            cx.listener(|app, _, window, cx| app.pop_out_stage(window, cx)),
        ))
        .child(control("stage-full", icon, label, cx.listener(|app, _, window, cx| app.toggle_full(window, cx))))
        .child(control(
            "stage-stop",
            IconName::X,
            "Stop watching",
            cx.listener(|app, _, window, cx| {
                app.stop_watching(cx);
                app.focus_composer(window, cx);
            }),
        ));
    div().absolute().inset_0().flex().flex_col().justify_between().text_color(white()).child(top).child(bottom)
}

/// The screen we watch, as large as there is room.
pub fn view(app: &Earlybird, window: &mut Window, cx: &mut Context<Earlybird>) -> Option<AnyElement> {
    let watching = app.watching().filter(|_| app.on_stage())?;
    let waiting = (!watching.viewer.has_picture()).then(|| {
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .text_color(white().opacity(0.7))
            .child(format!("Waiting for {}…", watching.title()))
    });
    let alone = !window.has_active_dialog(cx);
    let awake = app.stage.awake && alone;
    if let Some(volume) = app.stage.volume.as_ref().filter(|_| awake) {
        // It may have been changed on their profile.
        let now = volume::of_screen(app, &watching.from);
        volume.update(cx, |volume, cx| volume.follow(now, window, cx));
    }
    // The picture takes no clicks, nor lets them through to what it covers. So this lies over it.
    let round = app.stage_corners();
    let cover = div().absolute().inset_0().rounded(round);
    let cover = if alone {
        let press = cx.listener(|app, event: &MouseDownEvent, window, cx| {
            // Not if the first one was on the button, which has moved from under the pointer.
            let twice = event.click_count == 2 && app.stage.clicked;
            app.stage.clicked = event.click_count == 1;
            if twice {
                app.toggle_full(window, cx);
            }
        });
        cover.on_mouse_down(MouseButton::Left, press).children(awake.then(|| controls(app, watching, cx)))
    } else {
        // A dialog darkens what is behind it, but not the picture.
        cover.bg(cx.theme().overlay)
    };
    let stage = div()
        .id("stage")
        .aria_label(watching.title())
        .test_support()
        .relative()
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_hidden()
        .rounded(round)
        .bg(black())
        .children(waiting)
        .child(picture(cx.entity()))
        .child(deferred(cover));
    Some(stage.into_any_element())
}
