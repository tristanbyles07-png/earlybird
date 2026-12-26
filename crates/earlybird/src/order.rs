//! The order of our servers: each of us drags them to where they want them. It is kept on this PC only.

use earlybird_core::ServerId;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::design::is_skies;
use crate::format::initials;
use crate::skies::GOLD;
use crate::skies::sky::{self, open};
use crate::skies::view::View;
use crate::theme::palette;

/// How large what one drags is, in Skies and in Simple.
const PANEL: (f32, f32) = (190., 116.);
const TILE: f32 = 48.;

/// How a server looks while it is dragged: its view in Skies, and its colour in Simple.
#[derive(Clone, Copy)]
pub enum Dragged {
    View(View),
    Colour(Hsla),
}

/// A server that is being dragged.
#[derive(Clone)]
struct Moving {
    server: ServerId,
    name: String,
    look: Dragged,
}

/// What is under the pointer meanwhile. `at`: where on the server it was taken hold of.
struct Held {
    moving: Moving,
    at: Point<Pixels>,
}

impl Render for Held {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Moving { name, look, .. } = &self.moving;
        let words = div().text_color(white()).font_weight(FontWeight::BOLD);
        let (wide, high) = if is_skies(cx) { PANEL } else { (TILE, TILE) };
        let held = div().relative().w(px(wide)).h(px(high)).overflow_hidden().shadow_lg();
        let held = match look {
            Dragged::View(view) => {
                let name =
                    words.absolute().top_3().left_4().right_3().truncate().text_size(px(19.)).child(name.clone());
                held.rounded(px(20.)).child(open(*view, sky::CARD, 1.)).child(name)
            }
            Dragged::Colour(hue) => {
                let name = words.size_full().flex().items_center().justify_center().text_size(px(17.));
                held.rounded(px(16.)).bg(*hue).child(name.child(initials(&self.moving.name)))
            }
        };
        // In the middle under the pointer.
        div().pl(self.at.x - px(wide / 2.)).pt(self.at.y - px(high / 2.)).child(held.opacity(0.92))
    }
}

/// Makes a server something to drag, and to drop another one on.
pub fn movable<E: StatefulInteractiveElement>(
    tile: E,
    server: ServerId,
    name: &str,
    look: Dragged,
    cx: &mut Context<Earlybird>,
) -> E {
    let moving = Moving { server, name: name.to_owned(), look };
    let (skies, hover) = (is_skies(cx), palette(cx).strong_border);
    tile.on_drag(moving, |moving, at, _, cx| {
        let moving = moving.clone();
        cx.new(|_| Held { moving, at })
    })
    .drag_over::<Moving>(move |style, moving, _, _| {
        if moving.server == server {
            style
        } else if skies {
            style.border(px(4.)).border_color(rgb(GOLD))
        } else {
            style.bg(hover)
        }
    })
    .on_drop(cx.listener(move |app, moving: &Moving, window, cx| app.put_server(moving.server, server, window, cx)))
}

impl Earlybird {
    /// Puts one of our servers where another one is. That one makes room.
    fn put_server(&mut self, server: ServerId, on: ServerId, window: &mut Window, cx: &mut Context<Self>) {
        let result = {
            let mut node = self.client.node();
            let mine = node.my_servers();
            let place = |id: ServerId| mine.iter().position(|one| *one == id);
            let Some((from, to)) = place(server).zip(place(on)) else { return };
            let before = if from < to { mine.get(to + 1).copied() } else { Some(on) };
            node.place_server(server, before)
        };
        self.report(result, window, cx);
        self.refresh(window, cx);
    }
}
