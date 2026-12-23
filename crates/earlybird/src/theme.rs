//! Colours, after Kestrel's design (MIT): graphite with a copper accent, and a
//! warm paper theme for daytime.

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Hsla,
    pub sidebar: Hsla,
    pub rail: Hsla,
    pub surface: Hsla,
    pub elevated: Hsla,
    pub hover: Hsla,
    pub active: Hsla,
    pub text: Hsla,
    pub secondary: Hsla,
    pub muted: Hsla,
    pub border: Hsla,
    pub strong_border: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub online: Hsla,
    pub danger: Hsla,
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
        bg: solid(0x1B1C20),
        sidebar: solid(0x16171A),
        rail: solid(0x111215),
        surface: solid(0x22242A),
        elevated: solid(0x292C33),
        hover: faded(0xFFFFFF0F),
        active: faded(0xFFFFFF18),
        text: solid(0xEDEDEF),
        secondary: solid(0xB8BCC6),
        muted: solid(0x8A8F9C),
        border: faded(0xFFFFFF14),
        strong_border: faded(0xFFFFFF24),
        accent: solid(0xE07B47),
        on_accent: solid(0x14110F),
        online: solid(0x4CC38A),
        danger: solid(0xE55B64),
    }
}

fn light() -> Palette {
    Palette {
        bg: solid(0xFAF9F7),
        sidebar: solid(0xF3F1ED),
        rail: solid(0xEAE7E1),
        surface: solid(0xFFFFFF),
        elevated: solid(0xFFFFFF),
        hover: faded(0x0000000A),
        active: faded(0x00000012),
        text: solid(0x18191C),
        secondary: solid(0x454852),
        muted: solid(0x656976),
        border: faded(0x00000014),
        strong_border: faded(0x00000024),
        accent: solid(0xB4571F),
        on_accent: solid(0xFFFFFF),
        online: solid(0x1E8A58),
        danger: solid(0xC4343E),
    }
}

/// Sets our palette and makes the built-in widgets use the same colours.
pub fn apply(is_dark: bool, cx: &mut App) {
    let p = if is_dark { dark() } else { light() };
    cx.set_global(p);
    Theme::change(if is_dark { ThemeMode::Dark } else { ThemeMode::Light }, None, cx);
    Theme::update(cx, |theme| {
        theme.radius = px(4.);
        theme.radius_lg = px(8.);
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
        c.primary_hover = p.accent.opacity(0.88);
        c.primary_active = p.accent.opacity(0.76);
        c.primary_foreground = p.on_accent;
        c.button_primary = p.accent;
        c.button_primary_hover = p.accent.opacity(0.88);
        c.button_primary_active = p.accent.opacity(0.76);
        c.button_primary_foreground = p.on_accent;
        c.secondary = p.surface;
        c.secondary_hover = p.elevated;
        c.secondary_foreground = p.text;
        c.button = p.surface;
        c.button_hover = p.elevated;
        c.button_foreground = p.text;
        c.accent = p.hover;
        c.accent_foreground = p.text;
        c.ring = p.accent;
        c.caret = p.accent;
        c.selection = p.accent.opacity(0.35);
        c.danger = p.danger;
        c.success = p.online;
        c.title_bar = p.rail;
        c.title_bar_border = p.border;
    });
}
