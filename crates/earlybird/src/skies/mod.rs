//! The design with the skies: every server has a view of its own that fills the window, and everything else lies on it.

pub mod call;
pub mod frame;
pub mod friends;
mod home;
mod lounge;
mod menu;
pub mod moves;
pub mod ours;
pub mod people;
pub mod rail;
pub mod side;
pub mod sky;
pub mod start;
pub mod view;
pub mod wire;

use std::cell::RefCell;
use std::collections::HashMap;

pub use frame::{PEOPLE, alone, frame};
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::design::{Style, style};
use crate::pages::Place;
use crate::theme::{Look, Palette};
use sky::{Scenery, Sky};
use view::View;

/// The sign of whoever is talking, where it is always dark behind them.
pub const GOLD: u32 = 0xFFD27A;

/// Below this the people on the right fold away, and a stream has no chat beside it.
pub const ROOMY: f32 = 1080.;

/// The view behind what is open. Our own places all have the same one.
pub fn view_here(app: &Earlybird) -> View {
    let ours = app.pages.as_ref().is_some_and(|open| matches!(open.place, Place::App(_)));
    let beside = app.beside().filter(|_| !ours);
    beside.map_or(View::City, |id| view_of(app, &id))
}

pub fn view_of(app: &Earlybird, server: &earlybird_core::ServerId) -> View {
    app.client.node().server(server).map_or_else(|| View::given(server), View::of)
}

/// Words on a view, and what lies between it and them.
#[derive(Clone, Copy)]
pub struct Ink {
    pub words: Hsla,
    pub soft: Hsla,
    /// Behind something to click, and that while it is pointed at.
    pub over: Hsla,
    pub pointed: Hsla,
    /// Behind a line in a list, that while it is pointed at, and that of the one that is open.
    pub row: Hsla,
    pub row_pointed: Hsla,
    pub open: Hsla,
}

impl Ink {
    /// On the quiet view behind a conversation, by night or by day.
    pub fn behind(cx: &App) -> Self {
        Self::of(&style(cx))
    }

    fn of(style: &Style) -> Self {
        let pointed = style.over_sky.opacity((style.over_sky.a * 1.6).min(1.));
        let (row, row_pointed, open) = (style.row, style.row_pointed, style.sheet);
        Self { words: style.ink, soft: style.soft, over: style.over_sky, pointed, row, row_pointed, open }
    }

    /// On a view itself, which is the same by day.
    pub fn on_view() -> Self {
        let clear = |part: f32| white().opacity(part);
        // Its words are white by day as well, so what is below them has to be dark.
        let Self { row, row_pointed, open, .. } = Self::of(&crate::design::skies(true));
        Self { words: white(), soft: clear(0.92), over: clear(0.14), pointed: clear(0.22), row, row_pointed, open }
    }
}

/// The skies on screen. Each is drawn again only when it becomes another one or changes its size, however often what
/// lies on it changes.
#[derive(Default)]
pub struct Skies(RefCell<HashMap<(&'static str, usize), Entity<Sky>>>);

impl Skies {
    /// Fills what it is in. `place`: where on the screen this one is.
    pub fn show(&self, place: (&'static str, usize), scenery: Scenery, cx: &mut App) -> AnyElement {
        let mut skies = self.0.borrow_mut();
        let sky = skies.entry(place).or_insert_with(|| cx.new(|_| Sky(scenery)));
        if sky.read(cx).0 != scenery {
            // Another one, as this one would not be drawn again before the next time the window is.
            *sky = cx.new(|_| Sky(scenery));
        }
        let sky = sky.clone();
        let sky = sky.cached(StyleRefinement::default().size_full());
        div().absolute().inset_0().child(sky).into_any_element()
    }
}

/// What a button is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The one thing to do here.
    Main,
    Quiet,
    /// White, whatever is behind it.
    Bright,
    /// The same as quiet, on the colours of the call.
    OnCall,
}

/// A button as large as a finger.
pub fn button(id: impl Into<ElementId>, kind: Kind, cx: &App) -> Button {
    let button = Button::new(id).h(px(44.)).px(px(18.)).rounded(px(14.)).cursor_pointer();
    let of = |colour: Hsla, words: Hsla, pointed: Hsla| {
        ButtonCustomVariant::new(cx).color(colour).foreground(words).hover(pointed).active(pointed)
    };
    let clear = |part: f32| white().opacity(part);
    match kind {
        Kind::Main => button.primary(),
        Kind::Quiet => {
            let ink = Ink::behind(cx);
            // Said once more, as the toolkit pales a colour of one's own.
            button.custom(of(ink.over, ink.words, ink.pointed)).bg(ink.over)
        }
        Kind::Bright => button.custom(of(white(), rgb(0x17172F).into(), rgb(0xE9E6F5).into())).bg(white()),
        Kind::OnCall => button.custom(of(clear(0.13), white(), clear(0.24))).bg(clear(0.13)),
    }
}

/// Something quieter one can do as well: only words, until it is pointed at.
pub fn link(id: &'static str, name: &'static str, cx: &App) -> Button {
    link_on(style(cx).ink, id, name)
}

/// The same, where the words are of another colour.
fn link_on(words: Hsla, id: &'static str, name: &'static str) -> Button {
    let label = div().font_weight(FontWeight::SEMIBOLD).text_color(words).child(name);
    Button::new(id)
        .ghost()
        .h(px(44.))
        .px(px(18.))
        .rounded(px(14.))
        .cursor_pointer()
        .accessibility_label(name)
        .child(label)
}

/// A number that says how much is new.
pub fn count(new: usize, cx: &App) -> Div {
    badge(if new > 99 { "99+".to_owned() } else { new.to_string() }, cx)
}

pub fn badge(words: String, cx: &App) -> Div {
    let style = style(cx);
    div()
        .flex_none()
        .min_w(px(24.))
        .h(px(24.))
        .px(px(7.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(style.badge)
        .text_color(style.on_badge)
        .text_size(px(13.))
        .line_height(px(24.))
        .font_weight(FontWeight::BOLD)
        .child(words)
}

/// The quieter line below a name.
pub fn below(text: impl Into<SharedString>, ink: Ink) -> Div {
    div().truncate().text_size(px(14.)).line_height(px(19.)).text_color(ink.soft).child(text.into())
}

/// The colours of what lies on the skies. There is one set for the night and one for the day, whatever the view: what
/// differs from server to server is the view itself.
pub fn look(night: bool) -> Look {
    let palette = if night { at_night() } else { by_day() };
    Look { id: "skies".into(), name: "Skies".into(), dark: night, palette }
}

fn of(tone: u32) -> Hsla {
    rgba(tone).into()
}

fn at_night() -> Palette {
    Palette {
        bg: of(0x0E0F22FF),
        sidebar: of(0x17172FFF),
        rail: of(0x0C0C1EFF),
        panel: of(0x17172FFF),
        surface: of(0xFFFFFF17),
        field: of(0xFFFFFF17),
        elevated: of(0x1D1D3AFF),
        hover: of(0xFFFFFF1A),
        active: of(0xFFFFFF24),
        row: of(0xFFFFFF0A),
        bright: of(0xFFFFFFFF),
        text: of(0xF4F3FBFF),
        secondary: of(0xDAD8EAFF),
        muted: of(0xBDBBD3FF),
        link: of(0x9FC4FFFF),
        border: of(0xFFFFFF1C),
        strong_border: of(0xFFFFFF2E),
        shade: of(0x00000000),
        accent: of(0xFFD27AFF),
        on_accent: of(0x2A1D0BFF),
        button: of(0x2D2D48FF),
        online: of(0x6FE0A0FF),
        danger: of(0xFF9A9EFF),
        alarm: of(0xDA373CFF),
        gold: of(0xFFD27AFF),
    }
}

fn by_day() -> Palette {
    Palette {
        bg: of(0xF4F4FAFF),
        sidebar: of(0xFFFFFFFF),
        rail: of(0xECECF6FF),
        panel: of(0xFFFFFFFF),
        surface: of(0x1B1C3B12),
        field: of(0x1B1C3B12),
        elevated: of(0xFFFFFFFF),
        hover: of(0x1B1C3B14),
        active: of(0x1B1C3B1F),
        row: of(0x1B1C3B08),
        bright: of(0x1B1C3BFF),
        text: of(0x1B1C3BFF),
        secondary: of(0x3D3F63FF),
        muted: of(0x55577AFF),
        link: of(0x2F4FC0FF),
        border: of(0x1B1C3B1F),
        strong_border: of(0x1B1C3B33),
        shade: of(0x00000000),
        accent: of(0x1B1C3BFF),
        on_accent: of(0xFFFFFFFF),
        button: of(0xE4E4EFFF),
        online: of(0x1F7A3DFF),
        danger: of(0xB3261EFF),
        alarm: of(0xDA373CFF),
        gold: of(0xA86400FF),
    }
}

#[cfg(test)]
mod tests {
    use super::ours::light;
    use gpui_kit::{Hsla, Rgba, rgb, white};

    use super::view::{Scene, View};
    use super::{Ink, look, sky};
    use crate::design;

    /// What is seen where one colour lies on another.
    fn over(top: Hsla, below: Rgba) -> Rgba {
        let top = Rgba::from(top);
        let mix = |top_part: f32, part: f32| top_part * top.a + part * (1. - top.a);
        Rgba { r: mix(top.r, below.r), g: mix(top.g, below.g), b: mix(top.b, below.b), a: 1. }
    }

    fn check(words: Hsla, below: Rgba, least: f32, what: &str) {
        let (one, other) = (light(over(words, below)), light(below));
        let contrast = (one.max(other) + 0.05) / (one.min(other) + 0.05);
        assert!(contrast >= least, "{what}: {contrast:.2}, and it should be {least}");
    }

    /// All the colours there are in the sky behind a conversation, and those of the land.
    fn seen(scene: &Scene) -> Vec<Rgba> {
        let blend = sky::quiet(scene);
        let sky = (0..=40).map(|n| blend.at(n as f32 / 40.));
        sky.chain([rgb(scene.far), rgb(scene.near)]).collect()
    }

    #[test]
    fn words_can_be_read_in_every_view() {
        // Those of our own on Home, which are on the city, by night and by day.
        let (ink, city) = (Ink::on_view(), &View::City.colours().open);
        for below in city.sky.into_iter().chain([city.far, city.near]).map(rgb) {
            for (row, what) in
                [(ink.row, "a line on Home"), (ink.row_pointed, "one pointed at"), (ink.open, "an open one")]
            {
                check(ink.words, over(row, below), 4.5, what);
            }
        }
        for view in View::ALL {
            for night in [true, false] {
                let (style, p) = (design::skies(night), look(night).palette);
                let ink = Ink::of(&style);
                let at = |what: &str| format!("{what}, {}, {}", view.name(), if night { "night" } else { "day" });
                for below in seen(view.behind(night)) {
                    check(ink.words, below, 4.5, &at("a name on the sky"));
                    check(ink.soft, below, 4.5, &at("a line on the sky"));
                    check(ink.words, over(ink.pointed, below), 4.5, &at("a button on the sky"));
                    for (row, what) in [(style.row, "a channel"), (style.row_pointed, "a channel pointed at")] {
                        check(ink.words, over(row, below), 4.5, &at(what));
                        check(ink.soft, over(row, below), 4.5, &at(what));
                    }
                    let sheet = over(style.sheet, below);
                    for (words, what) in [(p.text, "text"), (p.secondary, "a second line"), (p.muted, "a time")] {
                        check(words, sheet, 4.5, &at(what));
                    }
                    let said = over(p.surface, sheet);
                    check(p.text, said, 4.5, &at("what somebody said"));
                    check(p.link, said, 4.5, &at("a link"));
                    check(p.muted, said, 4.5, &at("the hint where one writes"));
                    check(p.danger, sheet, 4.5, &at("a warning"));
                }
                for (words, what) in
                    [(p.text, "text"), (p.muted, "a hint"), (p.link, "a link"), (p.danger, "a warning")]
                {
                    check(words, over(p.surface, p.panel.into()), 4.5, &format!("{what} in a box of a dialog"));
                }
                check(p.on_accent, p.accent.into(), 4.5, "the main button");
                check(style.on_badge, style.badge.into(), 4.5, "how much is new");
            }
            for below in seen(&view.colours().night) {
                let button = over(white().opacity(0.13), below);
                check(white(), button, 4.5, &format!("a button in a call, {}", view.name()));
            }
            // Names of servers are large, and on the upper part of the sky.
            check(white(), rgb(view.colours().open.sky[0]), 4.5, &format!("a server at home, {}", view.name()));
            check(white(), rgb(view.colours().open.near), 4.5, &format!("who is talking at home, {}", view.name()));
        }
    }
}
