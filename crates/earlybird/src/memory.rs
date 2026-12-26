//! What is remembered from one start to the next, besides what was said: where we were, what was half written, and where
//! the window was.

use std::time::Duration;

use earlybird_core::{EventId, Node, ServerId};
use gpui_kit::{App, Bounds, Context, DisplayId, Pixels, Size, Window, WindowBounds, point, px, size};

use crate::app::Earlybird;
use crate::ease;
use crate::format::{hex, unhex};

/// The setting with the server or conversation that was open. Empty at home.
const OPEN: &str = "open";
/// The setting with where the main window was, and how large.
const WINDOW: &str = "window";
/// How soon after the last letter what is half written is kept.
const SOON: Duration = Duration::from_millis(800);
const USUAL: Size<Pixels> = size(px(1280.), px(800.));
pub const SMALLEST: Size<Pixels> = size(px(900.), px(560.));

/// The setting with the channel of a server that was open last.
fn last_key(server: &ServerId) -> String {
    format!("last/{}", hex(server))
}

pub fn last_channel(node: &Node, server: &ServerId) -> Option<EventId> {
    unhex(&node.setting(&last_key(server))?)
}

/// Where the main window goes: where it was, or in the middle of the first screen.
pub fn window_place(node: Option<&Node>, cx: &App) -> (Option<DisplayId>, WindowBounds) {
    let screens = cx.displays();
    let visible: Vec<_> = screens.iter().map(|screen| screen.visible_bounds()).collect();
    let stored = node.and_then(|node| node.setting(WINDOW));
    match stored.and_then(|stored| read_place(&stored, &visible)) {
        Some((screen, bounds)) => (Some(screens[screen].id()), bounds),
        None => (None, WindowBounds::centered(None, USUAL, cx)),
    }
}

/// The same place with everything in the window as large as usual, which it always opens with.
fn at_usual_size(place: WindowBounds, size: u32) -> WindowBounds {
    let by = size as f32 / 100.;
    let of = |bounds: Bounds<Pixels>| Bounds::new(bounds.origin * by, bounds.size.map(|side| side * by));
    match place {
        WindowBounds::Windowed(bounds) => WindowBounds::Windowed(of(bounds)),
        WindowBounds::Maximized(bounds) => WindowBounds::Maximized(of(bounds)),
        WindowBounds::Fullscreen(bounds) => WindowBounds::Fullscreen(of(bounds)),
    }
}

fn write_place(place: WindowBounds) -> String {
    let Bounds { origin, size } = place.get_bounds();
    let large = if matches!(place, WindowBounds::Windowed(_)) { "" } else { " large" };
    format!("{} {} {} {}{large}", origin.x.as_f32(), origin.y.as_f32(), size.width.as_f32(), size.height.as_f32())
}

/// Reads where a window was, and on which of these screens that is. Nothing if its title bar could not be reached there.
fn read_place(stored: &str, screens: &[Bounds<Pixels>]) -> Option<(usize, WindowBounds)> {
    let mut parts = stored.split(' ');
    let mut number = || parts.next()?.parse::<f32>().ok().filter(|number| number.is_finite()).map(px);
    let origin = point(number()?, number()?);
    let bounds = Bounds::new(origin, size(number()?, number()?).max(&SMALLEST));
    let grip = origin + point(bounds.size.width / 2., px(16.));
    let on = screens.iter().position(|screen| screen.contains(&grip) && screen.contains(&bounds.center()))?;
    let large = parts.next() == Some("large");
    Some((on, if large { WindowBounds::Maximized(bounds) } else { WindowBounds::Windowed(bounds) }))
}

impl Earlybird {
    /// Goes to where we were when Earlybird was closed.
    pub fn go_back(&mut self) {
        let node = self.client.node();
        let Some(open) = node.setting(OPEN) else { return };
        self.server = unhex(&open);
        self.at_home = self.server.is_none_or(|id| node.talk(&id).is_some());
    }

    /// Notes down where we are.
    pub fn note_place(&self) {
        // Before there is anywhere to be, the first server is still to open by itself.
        if self.main.is_some() || (self.server.is_none() && !self.at_home) {
            return;
        }
        let node = self.client.node();
        let note = |key: &str, id: Option<[u8; 32]>| {
            let id = id.map_or_else(String::new, |id| hex(&id));
            if node.setting(key).as_ref() != Some(&id) {
                let _ = node.set_setting(key, &id);
            }
        };
        note(OPEN, self.server);
        if let Some((server, channel)) = self.server.zip(self.channel).filter(|(server, _)| node.talk(server).is_none())
        {
            note(&last_key(&server), Some(channel));
        }
    }

    /// Whether what is half written here is kept: not in a window of its own, which may show the same conversation.
    fn keeps_written(&self) -> bool {
        self.main.is_none() || self.is_inside()
    }

    /// Keeps what is in the message box, for when this channel is opened again. A window of its own keeps nothing.
    pub fn keep_half_written(&self, cx: &App) {
        let Some(page) = self.page.filter(|_| self.keeps_written() && self.editing.is_none()) else { return };
        let _ = self.client.node().keep_half_written(&page, &self.composer.read(cx).value());
    }

    /// Puts what was half written in this channel back into the message box.
    pub fn show_half_written(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.page.filter(|_| self.keeps_written());
        let text = page.and_then(|page| self.client.node().half_written(&page)).unwrap_or_default();
        self.set_composer(&text, window, cx);
    }

    /// Keeps all of this, once nothing has changed for a moment.
    pub fn remember_soon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.keeps_written() {
            return;
        }
        self.remembering = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SOON).await;
            let _ = this.update_in(cx, |this, window, cx| {
                // A minimised window does not say whether it was large, nor does one that fills the screen for a while.
                if this.main.is_none() && window.is_visible() && !window.is_fullscreen() {
                    this.window_at = Some(at_usual_size(window.window_bounds(), ease::shown(window)));
                }
                this.remember(cx);
            });
        });
    }

    fn remember(&self, cx: &App) {
        self.keep_half_written(cx);
        if let Some(place) = self.window_at {
            let (node, place) = (self.client.node(), write_place(place));
            if node.setting(WINDOW).as_ref() != Some(&place) {
                let _ = node.set_setting(WINDOW, &place);
            }
        }
    }

    /// Has the main window remember until it is closed, and once more then.
    pub fn start_remembering(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.subscriptions.extend([
            cx.observe_window_bounds(window, |this, window, cx| this.remember_soon(window, cx)),
            cx.on_release(|this, cx| this.remember(cx)),
            // Such as for a new version, with the window still there.
            cx.on_app_quit(|this, cx| {
                this.remember(cx);
                async {}
            }),
        ]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    #[test]
    fn a_window_goes_where_it_was_unless_that_is_gone() {
        let both = [bounds(0., 0., 1920., 1040.), bounds(1920., 0., 2560., 1400.)];
        let laptop = [bounds(0., 0., 1280., 680.)];
        for place in [
            WindowBounds::Windowed(bounds(100., 50., 1000., 700.)),
            WindowBounds::Maximized(bounds(2100.5, 80., 1400., 900.)),
        ] {
            let stored = write_place(place);
            let screen = usize::from(place.get_bounds().origin.x > px(1920.));
            assert_eq!(read_place(&stored, &both), Some((screen, place)));
        }
        // The second screen is gone, or this one is much smaller now.
        assert_eq!(read_place("2100 80 1400 900", &laptop), None);
        assert_eq!(read_place("-300 -400 2000 1600", &laptop), None, "its title bar is above the screen");
        // Never too small to use, and never what makes no sense.
        let small = WindowBounds::Windowed(Bounds::new(point(px(10.), px(10.)), SMALLEST));
        assert_eq!(read_place("10 10 1 1", &both), Some((0, small)));
        for damaged in ["", "large", "1 2 3", "a b c d", "NaN 0 900 600", "inf 0 900 600"] {
            assert_eq!(read_place(damaged, &both), None, "{damaged}");
        }
    }
}
