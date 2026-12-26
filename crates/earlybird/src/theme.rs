//! Colours. The ones to start with are in the manner of Discord: cool greys that get darker towards the edges, and one
//! bright blue. A theme can set every one of them.

use std::collections::BTreeMap;

use anyhow::{Context as _, Result, ensure};
use gpui_kit::component::{TITLE_BAR_HEIGHT, Theme, ThemeMode};
use gpui_kit::*;
use serde::{Deserialize, Serialize};

use crate::sidebar::HEADER;

/// The colours, each with what it is called in a theme file and what people read beside it.
macro_rules! palette {
    ($($(#[$about:meta])* $name:ident: $label:literal,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct Palette {
            $($(#[$about])* pub $name: Hsla,)*
        }

        impl Palette {
            pub const PARTS: &[(&str, &str)] = &[$((stringify!($name), $label),)*];

            pub fn part(&mut self, name: &str) -> Option<&mut Hsla> {
                match name {
                    $(stringify!($name) => Some(&mut self.$name),)*
                    _ => None,
                }
            }
        }
    };
}

palette! {
    /// Behind messages.
    bg: "Messages",
    /// Behind channels and members.
    sidebar: "Channels and members",
    /// Behind servers, and the title bar.
    rail: "Servers and title bar",
    /// Our own corner under the channels, and profiles.
    panel: "Your corner and profiles",
    /// Set into the page: code, reactions.
    surface: "Cards and code",
    /// What you type into.
    field: "Message box",
    /// Menus and hints, above everything.
    elevated: "Menus and hints",
    hover: "Pointed at",
    active: "Chosen",
    /// The message pointed at.
    row: "Message pointed at",
    /// Names and headings.
    bright: "Names and headings",
    text: "Text",
    secondary: "Quieter text",
    muted: "Quietest text",
    link: "Links",
    border: "Lines",
    strong_border: "Lines around boxes",
    /// The line under each header.
    shade: "Line under headers",
    accent: "Main buttons",
    on_accent: "Words on main buttons",
    /// Buttons that are neither the main one nor a warning.
    button: "Other buttons",
    online: "Online and speaking",
    /// Words that warn.
    danger: "Warnings",
    /// Behind white words that warn.
    alarm: "Buttons that warn",
    /// The owner's crown.
    gold: "The owner's crown",
}

/// Those that lie over others and may be see-through.
const SEE_THROUGH: [&str; 6] = ["hover", "active", "row", "border", "strong_border", "shade"];

impl Global for Palette {}

pub fn palette(cx: &App) -> Palette {
    *cx.global::<Palette>()
}

fn solid(hex: u32) -> Hsla {
    rgb(hex).into()
}

fn faded(hex_with_alpha: u32) -> Hsla {
    rgba(hex_with_alpha).into()
}

fn dark() -> Palette {
    Palette {
        bg: solid(0x313338),
        sidebar: solid(0x2B2D31),
        rail: solid(0x1E1F22),
        panel: solid(0x232428),
        surface: solid(0x2B2D31),
        field: solid(0x383A40),
        elevated: solid(0x111214),
        hover: faded(0x4E50584D),
        active: faded(0x4E505899),
        row: faded(0x02020214),
        bright: solid(0xF2F3F5),
        text: solid(0xDBDEE1),
        secondary: solid(0xB5BAC1),
        muted: solid(0xA0A6AF),
        border: faded(0xFFFFFF14),
        strong_border: faded(0xFFFFFF24),
        shade: faded(0x04040566),
        accent: solid(0x5865F2),
        on_accent: solid(0xFFFFFF),
        button: solid(0x4E5058),
        link: solid(0x00A8FC),
        online: solid(0x2DC770),
        danger: solid(0xFB8287),
        alarm: solid(0xDA373C),
        gold: solid(0xF0B132),
    }
}

fn light() -> Palette {
    Palette {
        bg: solid(0xFFFFFF),
        sidebar: solid(0xF2F3F5),
        rail: solid(0xE3E5E8),
        panel: solid(0xE9EBEE),
        surface: solid(0xF2F3F5),
        field: solid(0xEBEDEF),
        elevated: solid(0xFFFFFF),
        hover: faded(0x4E505818),
        active: faded(0x4E50582E),
        row: faded(0x0404050A),
        bright: solid(0x060607),
        text: solid(0x313338),
        secondary: solid(0x4E5058),
        muted: solid(0x5C5E66),
        border: faded(0x06060714),
        strong_border: faded(0x06060729),
        shade: faded(0x0606071A),
        accent: solid(0x5865F2),
        on_accent: solid(0xFFFFFF),
        button: solid(0xE0E2E6),
        link: solid(0x0066CC),
        online: solid(0x1F7A3D),
        danger: solid(0xBA252A),
        alarm: solid(0xDA373C),
        gold: solid(0xB07A00),
    }
}

fn midnight() -> Palette {
    Palette {
        bg: solid(0x000000),
        sidebar: solid(0x0B0B0D),
        rail: solid(0x000000),
        panel: solid(0x121214),
        surface: solid(0x17171A),
        field: solid(0x1C1C20),
        elevated: solid(0x1A1A1E),
        hover: faded(0x6A6C764D),
        active: faded(0x6A6C7680),
        button: solid(0x2E2F36),
        ..dark()
    }
}

/// After the bird on the icon.
fn crow() -> Palette {
    Palette {
        bg: solid(0x241A3D),
        sidebar: solid(0x1D1433),
        rail: solid(0x150E27),
        panel: solid(0x1A122F),
        surface: solid(0x2D2149),
        field: solid(0x342753),
        elevated: solid(0x0F0A1D),
        hover: faded(0x8C74C433),
        active: faded(0x8C74C459),
        secondary: solid(0xC3B8DA),
        muted: solid(0xAB9FC6),
        accent: solid(0xC2347A),
        button: solid(0x4A3A70),
        link: solid(0xFFB454),
        ..dark()
    }
}

fn forest() -> Palette {
    Palette {
        bg: solid(0x1F2B24),
        sidebar: solid(0x19241E),
        rail: solid(0x121A16),
        panel: solid(0x16201A),
        surface: solid(0x27362D),
        field: solid(0x2C3D33),
        elevated: solid(0x0D130F),
        hover: faded(0x6E94804D),
        active: faded(0x6E948073),
        secondary: solid(0xB4C6BB),
        muted: solid(0x9DB1A5),
        accent: solid(0x277A4D),
        button: solid(0x3D5447),
        link: solid(0x74D6A5),
        ..dark()
    }
}

fn paper() -> Palette {
    Palette {
        bg: solid(0xFBF6EC),
        sidebar: solid(0xF3ECDD),
        rail: solid(0xE8DFCB),
        panel: solid(0xEDE5D3),
        surface: solid(0xF3ECDD),
        field: solid(0xF0E8D7),
        elevated: solid(0xFFFDF8),
        hover: faded(0x7A5C2E1F),
        active: faded(0x7A5C2E38),
        bright: solid(0x2A2118),
        text: solid(0x3B3228),
        secondary: solid(0x574A3B),
        muted: solid(0x665846),
        accent: solid(0x9A4B27),
        button: solid(0xDFD4BD),
        link: solid(0x8A4408),
        gold: solid(0x9A6A00),
        ..light()
    }
}

/// A theme: every colour, and whether it is a dark one, which decides what buttons do when pointed at.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// How it is kept in the settings.
    pub id: String,
    pub name: String,
    pub dark: bool,
    pub palette: Palette,
}

/// Those the app comes with. The first is what it starts with.
pub fn ready_made() -> [Look; 6] {
    let look = |id: &str, name: &str, dark, palette| Look { id: id.into(), name: name.into(), dark, palette };
    [
        look("dark", "Dark", true, dark()),
        look("light", "Light", false, light()),
        look("midnight", "Midnight", true, midnight()),
        look("crow", "Crow", true, crow()),
        look("forest", "Forest", true, forest()),
        look("paper", "Paper", false, paper()),
    ]
}

/// A theme file: one theme to send to a friend, or to write by hand.
#[derive(Serialize, Deserialize)]
struct Written {
    #[serde(rename = "earlybird-theme")]
    version: u32,
    name: String,
    dark: bool,
    /// By name, such as `"bg": "#313338"`. Two more digits make one see-through. Those left out are as in Dark or Light.
    colours: BTreeMap<String, String>,
}

const VERSION: u32 = 1;
const MAX_NAME_CHARS: usize = 40;

/// Writes a colour such as #F0B132, or #F0B13280 if it is see-through.
pub fn write_colour(colour: Hsla) -> String {
    let Rgba { r, g, b, a } = colour.to_rgb();
    // Rounded, or a theme would get a little darker each time it is saved.
    let [r, g, b, a] = [r, g, b, a].map(|part| (part * 255.).round() as u8);
    if a == 0xFF { format!("#{r:02X}{g:02X}{b:02X}") } else { format!("#{r:02X}{g:02X}{b:02X}{a:02X}") }
}

fn read_colour(text: &str) -> Option<Hsla> {
    let digits = text.trim().strip_prefix('#').filter(|digits| digits.bytes().all(|b| b.is_ascii_hexdigit()))?;
    match digits.len() {
        6 => Some(solid(u32::from_str_radix(digits, 16).ok()?)),
        8 => Some(faded(u32::from_str_radix(digits, 16).ok()?)),
        _ => None,
    }
}

/// How well `one` stands out from `other`, from 1, not at all, to 21, black on white. As web pages are judged.
fn contrast(one: Hsla, other: Hsla) -> f32 {
    let light = |colour: Hsla| {
        let Rgba { r, g, b, .. } = colour.to_rgb();
        let [r, g, b] =
            [r, g, b].map(|part| if part <= 0.040_45 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (one, other) = (light(one), light(other));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

impl Look {
    /// Sets a colour. Those that lie at the bottom cannot be see-through.
    pub fn set(&mut self, name: &str, mut colour: Hsla) {
        if !SEE_THROUGH.contains(&name) {
            colour.a = 1.;
        }
        if let Some(part) = self.palette.part(name) {
            *part = colour;
        }
    }

    /// The words that stand out least from what is behind them, and by how much.
    fn faintest(&self) -> (&'static str, f32) {
        let p = &self.palette;
        [
            ("text on messages", p.text, p.bg),
            ("names on messages", p.bright, p.bg),
            ("text on channels and members", p.secondary, p.sidebar),
            ("names on channels and members", p.bright, p.sidebar),
            ("text on profiles", p.text, p.panel),
            ("text on cards and code", p.text, p.surface),
            ("text in the message box", p.text, p.field),
            ("text on menus", p.text, p.elevated),
            ("words on main buttons", p.on_accent, p.accent),
            ("words on other buttons", p.bright, p.button),
            ("links", p.link, p.bg),
        ]
        .map(|(what, words, behind)| (what, contrast(words, behind)))
        .into_iter()
        .min_by(|one, other| one.1.total_cmp(&other.1))
        .unwrap_or(("", 21.))
    }

    /// What is hard to read with it, to warn of.
    pub fn hard_to_read(&self) -> Option<&'static str> {
        let (what, contrast) = self.faintest();
        (contrast < 3.).then_some(what)
    }

    /// Whether it can be used. With words nobody can see there would be no way back.
    pub fn check(&self) -> Result<()> {
        ensure!(!self.name.trim().is_empty(), "give the theme a name");
        let (what, contrast) = self.faintest();
        ensure!(contrast >= 1.5, "{what} cannot be seen with these colours");
        Ok(())
    }

    pub fn write(&self) -> String {
        let mut palette = self.palette;
        let colours = Palette::PARTS
            .iter()
            .filter_map(|(name, _)| Some(((*name).to_owned(), write_colour(*palette.part(name)?))));
        let written =
            Written { version: VERSION, name: self.name.clone(), dark: self.dark, colours: colours.collect() };
        serde_json::to_string_pretty(&written).unwrap_or_default()
    }

    /// Reads a theme file. `id` is what the theme is to be kept as.
    pub fn read(text: &str, id: String) -> Result<Self> {
        let written: Written = serde_json::from_str(text).context("that is not a theme")?;
        ensure!(written.version == VERSION, "that theme is from a newer version of Earlybird");
        let name: String = written.name.chars().filter(|c| !c.is_control()).take(MAX_NAME_CHARS).collect();
        let palette = if written.dark { dark() } else { light() };
        let mut look = Self { id, name: name.trim().to_owned(), dark: written.dark, palette };
        for (name, colour) in &written.colours {
            // What a later version may colour is passed over.
            if look.palette.part(name).is_some() {
                look.set(name, read_colour(colour).with_context(|| format!("{name} is no colour like #F0B132"))?);
            }
        }
        look.check()?;
        Ok(look)
    }
}

/// `colour` with some of `into` mixed in.
fn mix(colour: Hsla, into: u32, part: f32) -> Hsla {
    let (one, other) = (colour.to_rgb(), rgb(into));
    let mix = |one: f32, other: f32| one + (other - one) * part;
    Rgba { r: mix(one.r, other.r), g: mix(one.g, other.g), b: mix(one.b, other.b), a: one.a }.into()
}

/// What is seen where a colour lies on another.
fn over(top: Hsla, below: Hsla) -> Hsla {
    let (over, under) = (top.to_rgb(), below.to_rgb());
    let mix = |one: f32, other: f32| one * over.a + other * (1. - over.a);
    Rgba { r: mix(over.r, under.r), g: mix(over.g, under.g), b: mix(over.b, under.b), a: 1. }.into()
}

/// `colour` with as much of `into` mixed in as it takes to stand out from all of these.
fn until_clear(colour: Hsla, into: u32, from: &[Hsla], least: f32) -> Hsla {
    let steps = (0..=20).map(|step| mix(colour, into, step as f32 / 20.));
    let clear = |colour: &Hsla| from.iter().all(|other| contrast(*colour, *other) >= least);
    steps.into_iter().find(clear).unwrap_or(solid(into))
}

impl Look {
    /// The same theme for whoever has a hard time telling colours apart: words, lines and buttons stand out more.
    pub fn stronger(&self) -> Self {
        let mut look = self.clone();
        let p = &mut look.palette;
        let (far, near) = if self.dark { (0xFFFFFF, 0) } else { (0, 0xFFFFFF) };
        let behind = [p.bg, p.sidebar, p.rail, p.panel, p.elevated, over(p.surface, p.bg), over(p.field, p.bg)];
        for (words, least) in [
            (&mut p.bright, 15.),
            (&mut p.text, 12.),
            (&mut p.secondary, 9.),
            (&mut p.muted, 7.),
            (&mut p.link, 7.),
            (&mut p.online, 7.),
            (&mut p.danger, 7.),
            (&mut p.gold, 7.),
        ] {
            *words = until_clear(*words, far, &behind, least);
        }
        (p.border, p.strong_border, p.shade) = (p.muted.opacity(0.55), p.muted, p.muted.opacity(0.55));
        for shade in [&mut p.hover, &mut p.active, &mut p.row] {
            shade.a = (shade.a * 1.8).min(1.);
        }
        p.button = until_clear(p.button, near, &[p.bright], 7.);
        let away = if contrast(p.on_accent, solid(0)) > contrast(p.on_accent, solid(0xFFFFFF)) { 0 } else { 0xFFFFFF };
        p.accent = until_clear(p.accent, away, &[p.on_accent], 7.);
        p.alarm = until_clear(p.alarm, 0, &[solid(0xFFFFFF)], 7.);
        look
    }
}

/// Uses a theme, and makes the built-in widgets use the same colours.
pub fn apply(look: &Look, cx: &mut App) {
    let p = look.palette;
    // When pointed at, and when pressed.
    let deeper = |colour| [mix(colour, 0, 0.2), mix(colour, 0, 0.32)];
    let plain = if look.dark {
        [mix(p.button, 0xFFFFFF, 0.17), mix(p.button, 0xFFFFFF, 0.28)]
    } else {
        [mix(p.button, 0, 0.06), mix(p.button, 0, 0.11)]
    };
    let [main_pointed, main_pressed] = deeper(p.accent);
    let [alarm_pointed, alarm_pressed] = deeper(p.alarm);
    cx.set_global(p);
    Theme::change(if look.dark { ThemeMode::Dark } else { ThemeMode::Light }, None, cx);
    Theme::update(cx, |theme| {
        theme.radius = px(4.);
        theme.radius_lg = px(8.);
        // Below the headers, whose buttons stay in reach.
        theme.notification.margins.top = TITLE_BAR_HEIGHT + px(HEADER + 8.);
        let c = &mut theme.colors;
        c.background = p.bg;
        c.foreground = p.text;
        c.border = p.border;
        c.input = p.strong_border;
        c.muted = p.surface;
        c.muted_foreground = p.muted;
        c.popover = p.elevated;
        c.popover_foreground = p.text;
        c.primary = p.accent;
        c.primary_hover = main_pointed;
        c.primary_active = main_pressed;
        c.primary_foreground = p.on_accent;
        c.button_primary = p.accent;
        c.button_primary_hover = main_pointed;
        c.button_primary_active = main_pressed;
        c.button_primary_foreground = p.on_accent;
        [c.secondary, c.secondary_hover, c.secondary_active] = [p.button, plain[0], plain[1]];
        c.secondary_foreground = p.bright;
        [c.button, c.button_hover, c.button_active] = [p.button, plain[0], plain[1]];
        c.button_foreground = p.bright;
        c.accent = p.hover;
        c.accent_foreground = p.bright;
        [c.link, c.link_hover, c.link_active] = [p.link; 3];
        c.ring = p.accent;
        c.caret = p.bright;
        c.selection = p.accent.opacity(0.4);
        c.danger = p.danger;
        c.button_danger = p.alarm;
        c.button_danger_hover = alarm_pointed;
        c.button_danger_active = alarm_pressed;
        c.button_danger_foreground = solid(0xFFFFFF);
        c.success = p.online;
        c.title_bar = p.rail;
        c.title_bar_border = p.rail;
        c.overlay = faded(0x000000B0);
    });
}

#[cfg(test)]
mod tests {
    use super::{Look, Palette, contrast, light, over, ready_made, solid, write_colour};

    #[test]
    fn the_ready_made_themes_can_be_read() {
        assert!((contrast(solid(0), solid(0xFFFFFF)) - 21.).abs() < 0.01);
        for look in ready_made() {
            look.check().unwrap();
            let (what, contrast) = look.faintest();
            assert!(contrast >= 4.5, "{}: {what} only stand out by {contrast:.1}", look.name);
        }
    }

    #[test]
    fn even_the_quietest_words_can_be_read() {
        let looks = ready_made().into_iter().chain([true, false].map(crate::skies::look));
        let mut faint = Vec::new();
        for look in looks {
            for (strong, least) in [(false, 4.5), (true, 7.)] {
                let look = if strong { look.stronger() } else { look.clone() };
                let p = look.palette;
                let mut check = |what: &str, words, behind| {
                    let contrast = contrast(words, behind);
                    if contrast < least {
                        faint.push(format!("{}: {what} only {contrast:.2}, not {least}", look.name));
                    }
                };
                for (place, behind) in [
                    ("messages", p.bg),
                    ("channels", p.sidebar),
                    ("the title bar", p.rail),
                    ("profiles", p.panel),
                    ("cards", over(p.surface, p.bg)),
                    ("the message box", over(p.field, p.bg)),
                    ("menus", p.elevated),
                ] {
                    for (what, words) in
                        [("quiet words", p.secondary), ("the quietest", p.muted), ("a warning", p.danger)]
                    {
                        check(&format!("{what} on {place}"), words, behind);
                    }
                }
                check("the main button", p.on_accent, p.accent);
                check("other buttons", p.bright, p.button);
            }
        }
        assert!(faint.is_empty(), "{}", faint.join("\n"));
    }

    #[test]
    fn a_theme_survives_its_file() {
        for look in ready_made() {
            let mut again = Look::read(&look.write(), look.id.clone()).unwrap();
            let mut look = look;
            for (name, label) in Palette::PARTS {
                let [before, after] =
                    [&mut look, &mut again].map(|look| write_colour(*look.palette.part(name).unwrap()));
                assert_eq!(before, after, "{label}");
            }
            assert_eq!((again.name, again.dark), (look.name, look.dark));
        }
    }

    #[test]
    fn a_theme_written_by_hand_may_be_short_but_not_wrong() {
        let read = |text: &str| Look::read(text, "own".into());
        let hand =
            |colours: &str| format!(r#"{{"earlybird-theme":1,"name":" Sea ","dark":false,"colours":{{{colours}}}}}"#);
        let look = read(&hand(r##""accent":"#0a7abf","bg":"#f0f8ff80","hover":"#00000010","moon":"cheese""##)).unwrap();
        assert_eq!((look.name.as_str(), look.dark), ("Sea", false));
        assert_eq!(write_colour(look.palette.accent), "#0A7ABF");
        assert_eq!(write_colour(look.palette.bg), "#F0F8FF", "there is nothing behind it to see");
        assert_eq!(write_colour(look.palette.hover), "#00000010");
        assert_eq!(look.palette.text, light().text);

        let why = |text: &str| read(text).unwrap_err().to_string();
        assert!(why(&hand(r#""bg":"blue""#)).contains("bg is no colour"));
        assert!(why(&hand(r##""bg":"#313338","text":"#313338""##)).contains("cannot be seen"));
        assert!(why("hello").contains("not a theme"));
        assert!(why(&hand("").replace(":1,", ":2,")).contains("newer version"));
        assert!(why(&hand("").replace(" Sea ", r" \u0007 ")).contains("a name"));
    }
}
