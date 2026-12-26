//! The two designs of the window, which one somebody chose, and what differs between them besides the colours: corners,
//! heights and letters. Parts take these from here. What a design puts together differently asks `is_skies`.

use earlybird_core::Node;
use gpui_kit::base::{ScrollbarStyles, ScrollbarThumbStyle, ScrollbarTrackStyle};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Theme, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::ease::Ease;
use crate::skies;
use crate::theme::{self, Look, Palette, palette};

/// The settings that hold what somebody chose.
const DESIGN: &str = "design";
const LIGHT: &str = "design/light";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Design {
    /// Every server has a view with a sky of its own, which fills the window.
    Skies,
    /// Only what one is doing: what is new, one conversation, or a few of them side by side. See `simple`.
    Simple,
}

/// What it is for somebody who chose nothing.
const USUAL: Design = Design::Skies;
/// Whether we know that there are two of them.
const TOLD: &str = "design/told";

/// Whether Skies is dark or bright.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Light {
    Night,
    Day,
    /// As Windows shows its own apps.
    Windows,
}

/// What somebody chose.
pub fn kept(node: &Node) -> (Design, Light) {
    let chosen = node.setting(DESIGN);
    // So that tests can start in either.
    #[cfg(feature = "driver")]
    let chosen = chosen.or_else(|| std::env::var("EARLYBIRD_DESIGN").ok());
    let design = match chosen.as_deref() {
        Some("skies") => Design::Skies,
        Some("simple") => Design::Simple,
        _ => USUAL,
    };
    let light = match node.setting(LIGHT).as_deref() {
        Some("night") => Light::Night,
        Some("day") => Light::Day,
        _ => Light::Windows,
    };
    (design, light)
}

/// What a design sets besides the palette. Lengths are in pixels.
#[derive(Clone, Debug)]
pub struct Style {
    pub design: Design,
    pub night: bool,
    /// How high the bar across the top of a column is, and how large the words in it are.
    pub header: f32,
    pub title: f32,
    /// Corners of what one clicks, and of boxes around other things.
    pub corner: f32,
    pub card: f32,
    /// Letters: in lists, beneath a name, and above a group.
    pub text: f32,
    pub small: f32,
    pub label: f32,
    pub said: f32,
    /// Corners of code in a message.
    pub code: f32,
    /// The letters of headings.
    pub heading: SharedString,
    /// Behind messages. In Skies hardly any of the view is seen through it.
    pub sheet: Hsla,
    /// Behind a channel in the list, and one pointed at.
    pub row: Hsla,
    pub row_pointed: Hsla,
    /// Words right on the sky, quieter ones, and what lies between them and it.
    pub ink: Hsla,
    pub soft: Hsla,
    pub over_sky: Hsla,
    /// The sign of whoever is talking.
    pub talking: Hsla,
    /// Behind a number that says how much is new, and the number itself.
    pub badge: Hsla,
    pub on_badge: Hsla,
}

impl Global for Style {}

impl Style {
    /// The same with nothing of the view behind words, and none of those paler than others.
    fn stronger(self) -> Self {
        let whole = |colour: Hsla| Hsla { a: 1., ..colour };
        Self {
            sheet: whole(self.sheet),
            row: whole(self.row),
            row_pointed: whole(self.row_pointed),
            soft: self.ink,
            over_sky: self.over_sky.opacity((self.over_sky.a * 1.8).min(1.)),
            ..self
        }
    }

    /// Corners of a box in the page: a card in a message, or where one writes.
    pub fn box_corner(&self) -> f32 {
        if self.design == Design::Skies { 14. } else { 12. }
    }
}

pub fn style(cx: &App) -> Style {
    let style = cx.global::<Style>();
    match theme::here() {
        Some(here) if style.design == Design::Simple => simple(&here, style.night),
        _ => style.clone(),
    }
}

pub fn is_skies(cx: &App) -> bool {
    cx.global::<Style>().design == Design::Skies
}

/// The letters of the system. Those of Skies may only come from here, so that others can take their place.
const SYSTEM: &str = ".SystemUIFont";
const HEADINGS: &str = "Segoe UI";

fn simple(p: &Palette, night: bool) -> Style {
    Style {
        design: Design::Simple,
        night,
        header: 48.,
        title: 16.,
        corner: 8.,
        card: 14.,
        text: 15.,
        small: 12.,
        label: 13.,
        said: 16.,
        code: 6.,
        heading: SYSTEM.into(),
        sheet: p.bg,
        row: p.sidebar,
        row_pointed: p.hover,
        ink: p.bright,
        soft: p.muted,
        over_sky: p.hover,
        talking: p.online,
        badge: p.alarm,
        on_badge: rgb(0xFFFFFF).into(),
    }
}

pub fn skies(night: bool) -> Style {
    let of = |night_tone: u32, day_tone: u32| -> Hsla { rgba(if night { night_tone } else { day_tone }).into() };
    Style {
        design: Design::Skies,
        night,
        header: 68.,
        title: 20.,
        corner: 14.,
        card: 20.,
        text: 16.,
        small: 13.,
        label: 14.,
        said: 16.,
        code: 12.,
        heading: HEADINGS.into(),
        sheet: of(0x0B0B1DF7, 0xFFFFFFF7),
        row: of(0x1C1B38E0, 0xFFFFFFB8),
        row_pointed: of(0x2A2950E8, 0xFFFFFFDB),
        ink: of(0xFFFFFFFF, 0x1B1C3BFF),
        soft: of(0xE9E6F5FF, 0x3D3F63FF),
        over_sky: of(0x0405184D, 0xFFFFFF80),
        talking: of(0xFFD27AFF, 0xE58A00FF),
        badge: rgb(0xFFD27A).into(),
        on_badge: rgb(0x2A1D0B).into(),
    }
}

/// Dresses the whole app. `look` is the theme of the simple design.
pub fn apply(design: Design, night: bool, look: &Look, cx: &mut App) {
    let strong = cx.global::<Ease>().strong;
    let look = if design == Design::Simple { look.clone() } else { skies::look(night) };
    let look = if strong { look.stronger() } else { look };
    cx.set_global(match design {
        Design::Simple => simple(&look.palette, look.dark),
        Design::Skies if strong => skies(night).stronger(),
        Design::Skies => skies(night),
    });
    theme::apply(&look, cx);
    let style = style(cx);
    Theme::update(cx, |theme| {
        // Everything the toolkit draws is measured by this: its buttons, boxes and the words in them.
        theme.font_size = px(if design == Design::Skies { 18. } else { 16. });
        theme.radius = px(style.corner);
        theme.radius_lg = px(style.card);
        if design == Design::Skies {
            // What is chosen shows as if it were pressed, and there a darker gold would look switched off.
            theme.colors.button_primary_active = theme.colors.button_primary;
            // Clear of the bar across the top, which is higher here.
            theme.notification.margins.top = px(skies::frame::TOP + 8.);
        }
    });
    scroll_bars(design, night, cx);
}

/// How wide a scroll bar is, and how far from the edge.
const BAR: f32 = 6.;
const BAR_EDGE: f32 = 4.;

/// Scroll bars are slim and round, with nothing behind them. In Skies the one that is held is of the same gold as
/// everything else that is on.
fn scroll_bars(design: Design, night: bool, cx: &mut App) {
    let p = palette(cx);
    let (still, pointed, held) = match (design, night) {
        (Design::Skies, true) => (rgba(0xFFFFFF57).into(), rgba(0xFFFFFF94).into(), rgb(skies::GOLD).into()),
        (Design::Skies, false) => (rgba(0x1D18366B).into(), rgba(0x1D1836A8).into(), rgb(0xE08A2C).into()),
        (Design::Simple, _) => (p.muted.opacity(0.45), p.muted.opacity(0.75), p.accent),
    };
    Theme::update(cx, |theme| {
        theme.colors.scrollbar = transparent_black();
        theme.colors.scrollbar_thumb = still;
        theme.colors.scrollbar_thumb_hover = pointed;
    });
    // The toolkit has no colour for the one that is held, nor a width. It forgets these with every update of the theme.
    let thumb = move |colour: Hsla| {
        move |style: ScrollbarThumbStyle| {
            style.bg(colour).width(px(BAR)).inset(px(BAR_EDGE)).radius(px(BAR / 2.)).min_length(px(48.))
        }
    };
    let nothing = |style: ScrollbarTrackStyle| style.bg(transparent_black()).border_color(transparent_black());
    let styles = ScrollbarStyles::default()
        .track(nothing)
        .track_hover(nothing)
        .track_active(nothing)
        .thumb(thumb(still))
        .thumb_hover(thumb(pointed))
        .thumb_active(thumb(held));
    let theme = cx.global_mut::<gpui_kit::base::Theme>();
    theme.scrollbar = theme.scrollbar.clone().with_styles(styles);
}

/// Whether Windows shows its own apps dark.
pub fn windows_is_dark(window: &Window) -> bool {
    matches!(window.appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark)
}

impl Earlybird {
    /// Whether Skies would be dark now.
    fn is_night(&self, window: &Window) -> bool {
        match self.light {
            Light::Night => true,
            Light::Day => false,
            Light::Windows => windows_is_dark(window),
        }
    }

    /// Dresses the app as chosen.
    pub fn dress(&self, window: &Window, cx: &mut App) {
        apply(self.design, self.is_night(window), &self.look, cx);
    }

    /// Said once to those who had Earlybird before there were two designs: this is why it looks different, and here is
    /// the way back.
    pub fn say_what_is_new(&self, window: &mut Window, cx: &mut Context<Self>) {
        {
            let node = self.client.node();
            let new_here = node.display_name().is_none();
            if node.setting(TOLD).is_some() || node.set_setting(TOLD, "yes").is_err() {
                return;
            }
            if new_here || node.setting(DESIGN).is_some() {
                return;
            }
        }
        let app = cx.entity();
        let choose = move |id: &'static str, label: &'static str, design: Design, cx: &mut Context<Notification>| {
            let app = app.clone();
            let button = skies::button(id, if design == USUAL { skies::Kind::Main } else { skies::Kind::Quiet }, cx);
            button.h(px(40.)).label(label).on_click(cx.listener(move |note, _, window, cx| {
                note.dismiss(window, cx);
                app.update(cx, |app, cx| app.use_design(design, window, cx));
            }))
        };
        let note = Notification::new().title("Earlybird has a new look").autohide(false).content(move |_, _, cx| {
            let words = "Each of your servers has a view of its own now, and fills the window. The look you know is still \
                         here. You can change it at any time in the settings, under Look.";
            let ways = [
                choose("keep-look", "Keep it", Design::Skies, cx),
                choose("simple-look", "Use Simple", Design::Simple, cx),
            ];
            let words = div().text_color(palette(cx).secondary).child(words);
            div().flex().flex_col().gap_3().child(words).child(div().flex().gap_2().children(ways)).into_any_element()
        });
        window.push_notification(note, cx);
    }

    pub fn use_design(&mut self, design: Design, window: &mut Window, cx: &mut Context<Self>) {
        self.design = design;
        self.show_members = design == Design::Skies || self.simple.kept;
        self.simple.open = false;
        self.dress(window, cx);
        let name = if design == Design::Skies { "skies" } else { "simple" };
        let result = self.client.node().set_setting(DESIGN, name);
        self.report(result, window, cx);
        cx.refresh_windows();
    }

    pub fn use_light(&mut self, light: Light, window: &mut Window, cx: &mut Context<Self>) {
        self.light = light;
        self.dress(window, cx);
        let name = match light {
            Light::Night => "night",
            Light::Day => "day",
            Light::Windows => "windows",
        };
        let result = self.client.node().set_setting(LIGHT, name);
        self.report(result, window, cx);
        cx.refresh_windows();
    }

    /// From night to day, or back.
    pub fn turn_light(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let light = if self.is_night(window) { Light::Day } else { Light::Night };
        self.use_light(light, window, cx);
    }
}

/// Words in the letters of headings.
pub fn heading(size: f32, cx: &App) -> Div {
    let style = style(cx);
    div()
        .font_family(style.heading)
        .text_size(px(size))
        .line_height(px((size * 1.3).round()))
        .font_weight(if style.design == Design::Skies { FontWeight::BLACK } else { FontWeight::BOLD })
        .text_color(palette(cx).bright)
}

/// The words above something. They are written in capitals, and shown without.
pub fn label(text: SharedString) -> SharedString {
    if text.chars().any(char::is_lowercase) {
        return text;
    }
    quietly(&text).into()
}

/// The same words without the capitals, except those that always have them.
pub fn quietly(text: &str) -> String {
    let words = text.replace(" — ", ", ");
    let words = words.split(' ').enumerate().map(|(n, word)| match (n, word) {
        (_, "PC" | "GIF") => word.to_owned(),
        (0, _) => {
            let mut letters = word.chars();
            letters.next().map(String::from).unwrap_or_default() + &letters.as_str().to_lowercase()
        }
        _ => word.to_lowercase(),
    });
    words.collect::<Vec<_>>().join(" ")
}

/// How large small letters are, given what they are in the plain design. In Skies none are smaller than these.
pub fn letters(plain: f32, cx: &App) -> Pixels {
    px(if is_skies(cx) { plain.max(13.) } else { plain })
}

/// How round something is, given what it is in the plain design.
pub fn corner(plain: f32, cx: &App) -> Pixels {
    px(match plain {
        _ if !is_skies(cx) => (plain * 1.5).min(18.),
        ..5. => 10.,
        5. ..7. => 12.,
        7. ..10. => 14.,
        _ => 20.,
    })
}

#[cfg(test)]
mod tests {
    use earlybird_core::Node;

    use super::{Design, LIGHT, Light, USUAL, kept, quietly};

    #[test]
    fn quiet_words_keep_the_capitals_they_need() {
        assert_eq!(quietly("SHARED FROM THIS PC"), "Shared from this PC");
        assert_eq!(quietly("PLAY GIF PHOTOS"), "Play GIF photos");
        assert_eq!(quietly("SHEEP — 1"), "Sheep, 1");
    }

    #[test]
    fn nothing_kept_means_the_usual_design() {
        let dir = tempfile::tempdir().unwrap();
        let node = Node::open(dir.path()).unwrap();
        assert_eq!(kept(&node), (USUAL, Light::Windows));
        node.set_setting("design", "simple").unwrap();
        node.set_setting(LIGHT, "day").unwrap();
        assert_eq!(kept(&node), (Design::Simple, Light::Day));
        node.set_setting("design", "skies").unwrap();
        assert_eq!(kept(&node).0, Design::Skies);
        // Such as one that a later version has.
        node.set_setting("design", "cubes").unwrap();
        assert_eq!(kept(&node).0, USUAL);
    }
}
