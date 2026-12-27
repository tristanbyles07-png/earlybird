//! The parts of the screen that are drawn again only when something in them changes. Scrolling through messages, for
//! one, leaves the lists on either side as they are.

use std::cell::Cell;

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::around::Regions;
use crate::design::{Design, is_skies};
use crate::gallery::Clock;
use crate::profile::Pointed;
use crate::skies::{self, Skies};
use crate::theme::{self, Palette, coloured, within};
use crate::{aside, chat, members, sidebar, simple};

type Draw = fn(&mut Earlybird, &mut Context<Earlybird>) -> AnyElement;

/// Tests see in the log what was drawn.
pub fn drew(_what: &str) {
    #[cfg(feature = "driver")]
    eprintln!("drew: {_what}");
}

pub struct Part {
    app: WeakEntity<Earlybird>,
    name: &'static str,
    draw: Draw,
    /// Those of what it is in. It is also drawn by itself, without anything around it to say so.
    colours: Cell<Option<Palette>>,
    _changes: Subscription,
}

impl Part {
    pub fn new(app: &Entity<Earlybird>, name: &'static str, draw: Draw, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self {
            app: app.downgrade(),
            name,
            draw,
            colours: Cell::default(),
            // Any change to the app may be a change here. Smaller ones are told to one part alone: see `redraw`.
            _changes: cx.observe(app, |_, _, cx| cx.notify()),
        })
    }
}

impl Render for Part {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        drew(self.name);
        let (draw, id, colours) = (self.draw, cx.entity_id(), self.colours.get());
        let drawn = within(colours, || self.app.update(cx, |app, cx| Clock::drawing(id, cx, |cx| draw(app, cx))));
        coloured(colours, drawn.unwrap_or_else(|_| div().into_any_element()))
    }
}

pub struct Parts {
    rail: Entity<Part>,
    /// The column of channels, or of people at home, with our own corner below it.
    left: Entity<Part>,
    messages: Entity<Part>,
    members: Entity<Part>,
    /// The bar with the call we are in. Skies only.
    call: Entity<Part>,
    aside: Entity<Part>,
    pub skies: Skies,
}

impl Parts {
    pub fn new(app: &Entity<Earlybird>, cx: &mut App) -> Self {
        Self {
            rail: Part::new(app, "rail", |app, cx| sidebar::rail(app, cx).into_any_element(), cx),
            left: Part::new(
                app,
                "left",
                |app, cx| match app.design {
                    Design::Skies => skies::side::left(app, cx),
                    Design::Simple if app.pages.is_some() => sidebar::pages(app, cx),
                    Design::Simple => simple::places::list(app, cx),
                },
                cx,
            ),
            messages: Part::new(app, "messages", chat::messages, cx),
            members: Part::new(
                app,
                "members",
                |app, cx| match app.server {
                    Some(server) if app.design == Design::Skies || is_skies(cx) => {
                        skies::people::panel(app, server, cx)
                    }
                    Some(server) => members::panel(app, server, cx).into_any_element(),
                    None => div().into_any_element(),
                },
                cx,
            ),
            call: Part::new(app, "call", skies::call::bar, cx),
            aside: Part::new(app, "aside", aside::list, cx),
            skies: Skies::default(),
        }
    }

    /// A part that fills what it is in, in the colours that hold there: those it was asked for `within`.
    fn placed(part: &Entity<Part>, cx: &App) -> AnyElement {
        part.read(cx).colours.set(theme::here());
        part.clone().cached(StyleRefinement::default().size_full()).into_any_element()
    }

    /// A column of a set width, as high as there is room.
    fn column(part: &Entity<Part>, region: &FocusHandle, width: f32, cx: &App) -> AnyElement {
        let inside = Self::placed(part, cx);
        div().flex_none().w(px(width)).h_full().track_focus(region).child(inside).into_any_element()
    }

    pub fn rail(&self, regions: &Regions, cx: &App) -> AnyElement {
        Self::column(&self.rail, &regions.rail, sidebar::RAIL, cx)
    }

    pub fn left(&self, regions: &Regions, width: f32, cx: &App) -> AnyElement {
        Self::column(&self.left, &regions.left, width, cx)
    }

    pub fn members(&self, regions: &Regions, width: f32, cx: &App) -> AnyElement {
        Self::column(&self.members, &regions.members, width, cx)
    }

    /// Fills what it is in.
    pub fn call(&self, cx: &App) -> AnyElement {
        Self::placed(&self.call, cx)
    }

    /// Fills what it is in.
    pub fn aside(&self, cx: &App) -> AnyElement {
        Self::placed(&self.aside, cx)
    }

    /// Fills what it is in.
    pub fn messages(&self, cx: &App) -> AnyElement {
        Self::placed(&self.messages, cx)
    }

    pub fn messages_id(&self) -> EntityId {
        self.messages.entity_id()
    }

    /// Draws the part again that shows what the pointer went onto or left.
    pub fn redraw(&self, what: Pointed, cx: &mut App) {
        let part = match what {
            Pointed::Message(_) | Pointed::Tools(_) => &self.messages,
            Pointed::Member(_) => &self.members,
            Pointed::Me => &self.left,
        };
        part.update(cx, |_, cx| cx.notify());
    }
}
