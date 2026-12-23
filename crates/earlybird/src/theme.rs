//! Colours, in the manner of Discord: cool greys that get darker towards the edges, and one bright blue.

use gpui_kit::component::{TITLE_BAR_HEIGHT, Theme, ThemeMode};
use gpui_kit::*;

use crate::sidebar::HEADER;

#[derive(Clone, Copy)]
pub struct Palette {
    /// Behind messages.
    pub bg: Hsla,
    /// Behind channels and members.
    pub sidebar: Hsla,
    /// Behind servers, and the title bar.
    pub rail: Hsla,
    /// Our own corner under the channels, and profiles.
    pub panel: Hsla,
    /// Set into the page: code, reactions.
    pub surface: Hsla,
    /// What you type into.
    pub field: Hsla,
    /// Menus and hints, above everything.
    pub elevated: Hsla,
    pub hover: Hsla,
    pub active: Hsla,
    /// The message pointed at.
    pub row: Hsla,
    /// Names and headings.
    pub bright: Hsla,
    pub text: Hsla,
    pub secondary: Hsla,
    pub muted: Hsla,
    pub border: Hsla,
    pub strong_border: Hsla,
    /// The line under each header.
    pub shade: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub link: Hsla,
    pub online: Hsla,
    /// Words that warn.
    pub danger: Hsla,
    /// Behind white words that warn.
    pub alarm: Hsla,
    /// The owner's crown.
    pub gold: Hsla,
}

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
        link: solid(0x00A8FC),
        online: solid(0x2DC770),
        danger: solid(0xFA777C),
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
        link: solid(0x0066CC),
        online: solid(0x1F7A3D),
        danger: solid(0xC52B30),
        alarm: solid(0xDA373C),
        gold: solid(0xB07A00),
    }
}

pub fn of(is_dark: bool) -> Palette {
    if is_dark { dark() } else { light() }
}

/// Sets our palette and makes the built-in widgets use the same colours.
pub fn apply(is_dark: bool, cx: &mut App) {
    let p = of(is_dark);
    // Buttons that are neither the main one nor a warning.
    let plain = if is_dark { [0x4E5058, 0x6D6F78, 0x80848E] } else { [0xE0E2E6, 0xD3D6DB, 0xC7CAD1] }.map(solid);
    cx.set_global(p);
    Theme::change(if is_dark { ThemeMode::Dark } else { ThemeMode::Light }, None, cx);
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
        c.primary_hover = solid(0x4752C4);
        c.primary_active = solid(0x3C45A5);
        c.primary_foreground = p.on_accent;
        c.button_primary = p.accent;
        c.button_primary_hover = solid(0x4752C4);
        c.button_primary_active = solid(0x3C45A5);
        c.button_primary_foreground = p.on_accent;
        [c.secondary, c.secondary_hover, c.secondary_active] = plain;
        c.secondary_foreground = p.bright;
        [c.button, c.button_hover, c.button_active] = plain;
        c.button_foreground = p.bright;
        c.accent = p.hover;
        c.accent_foreground = p.bright;
        [c.link, c.link_hover, c.link_active] = [p.link; 3];
        c.ring = p.accent;
        c.caret = p.bright;
        c.selection = p.accent.opacity(0.4);
        c.danger = p.danger;
        c.button_danger = p.alarm;
        c.button_danger_hover = solid(0xA12828);
        c.button_danger_active = solid(0x8F2325);
        c.button_danger_foreground = p.on_accent;
        c.success = p.online;
        c.title_bar = p.rail;
        c.title_bar_border = p.rail;
        c.overlay = faded(0x000000B0);
    });
}
