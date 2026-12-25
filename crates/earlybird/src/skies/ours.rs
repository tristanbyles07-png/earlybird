//! What lies behind the messages we send, in Skies: two colours of a view that run into each other, or one colour.
//! Only we see which. Others see our messages as they see everyone's.

use std::time::Duration;

use earlybird_core::Node;
use gpui_kit::*;

use super::view::View;
use crate::app::Earlybird;

/// The setting for it.
const CHOSEN: &str = "messages/own-colour";
/// How long a colour has to stay before it is kept, as one that is being looked for changes all the time.
const SETTLED: Duration = Duration::from_millis(400);

/// Words on something bright. Darker than elsewhere, so that no colour is too bright for white words and too dark for
/// these.
const DARK: u32 = 0x050508;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ours {
    /// The colours of the view behind the conversation.
    #[default]
    Here,
    /// Those of one view, wherever we write.
    Blend(View),
    Plain(u32),
}

/// Colours to choose from. Anyone who wants another one mixes it.
pub const PLAIN: [(&str, u32); 12] = [
    ("Plum", 0x5B3A8C),
    ("Berry", 0x9C2F5C),
    ("Rust", 0x9A4A1E),
    ("Forest", 0x2F6B45),
    ("Lagoon", 0x1F6A73),
    ("Night blue", 0x2F4FA8),
    ("Slate", 0x4A5068),
    ("Gold", 0xFFC65C),
    ("Rose", 0xFFA9B8),
    ("Mint", 0x9BE0B8),
    ("Sky", 0x8EC5FF),
    ("Lilac", 0xCDB4FF),
];

impl Ours {
    pub fn kept(node: &Node) -> Self {
        node.setting(CHOSEN).and_then(|text| Self::read(&text)).unwrap_or_default()
    }

    /// One that this version does not know counts as not chosen.
    fn read(text: &str) -> Option<Self> {
        if let Some(number) = text.strip_prefix("view ") {
            return View::ALL.get(number.parse::<usize>().ok()?).copied().map(Self::Blend);
        }
        let digits = text.strip_prefix('#').filter(|digits| digits.len() == 6)?;
        u32::from_str_radix(digits, 16).ok().map(Self::Plain)
    }

    fn write(self) -> String {
        match self {
            Self::Here => "here".to_owned(),
            Self::Blend(view) => format!("view {}", view.number()),
            Self::Plain(colour) => format!("#{colour:06X}"),
        }
    }

    /// One somebody mixed. It cannot be see-through, as words lie on it.
    pub fn mixed(colour: Hsla) -> Self {
        let Rgba { r, g, b, .. } = colour.to_rgb();
        let [r, g, b] = [r, g, b].map(|part| (part.clamp(0., 1.) * 255.).round() as u32);
        Self::Plain(r << 16 | g << 8 | b)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Here => "As the view behind them",
            Self::Blend(view) => view.name(),
            Self::Plain(colour) => {
                PLAIN.iter().find(|(_, one)| *one == colour).map_or("A colour of your own", |(name, _)| name)
            }
        }
    }

    /// What lies behind the words, where the view is `here`.
    pub fn behind(self, here: View) -> Background {
        let view = match self {
            Self::Here => here,
            Self::Blend(view) => view,
            Self::Plain(colour) => return rgb(colour).into(),
        };
        let [_, one, other] = view.colours().night.sky;
        linear_gradient(100., linear_color_stop(rgb(one), 0.), linear_color_stop(rgb(other), 1.))
            .color_space(ColorSpace::Oklab)
    }

    /// The words on it.
    pub fn ink(self) -> Hsla {
        match self {
            Self::Plain(colour) if is_bright(colour) => rgb(DARK).into(),
            _ => white(),
        }
    }
}

/// Whether dark words are easier to read on it than white ones.
fn is_bright(colour: u32) -> bool {
    // Where both are equally easy to read.
    light(rgb(colour)) > 0.1825
}

/// How light it is, from 0 to 1, as the rules for readable words measure it.
pub fn light(colour: Rgba) -> f32 {
    let part = |c: f32| if c <= 0.040_45 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    0.2126 * part(colour.r) + 0.7152 * part(colour.g) + 0.0722 * part(colour.b)
}

impl Earlybird {
    /// Shows our messages in this at once, in every window, and keeps it as soon as it stays.
    pub fn use_ours(&mut self, ours: Ours, window: &mut Window, cx: &mut Context<Self>) {
        self.ours = ours;
        self.tell_outside(cx, move |app, _, cx| {
            app.ours = ours;
            cx.notify();
        });
        self.keeping_ours = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SETTLED).await;
            let _ = this.update_in(cx, |app, window, cx| {
                let result = app.client.node().set_setting(CHOSEN, &app.ours.write());
                app.report(result, window, cx);
            });
        }));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Hsla, Rgba, rgb};

    use super::{Ours, PLAIN, light};
    use crate::skies::view::View;

    fn contrast(words: Hsla, below: Rgba) -> f32 {
        let (one, other) = (light(words.to_rgb()), light(below));
        (one.max(other) + 0.05) / (one.min(other) + 0.05)
    }

    #[test]
    fn what_was_chosen_is_read_again() {
        let views = View::ALL.map(Ours::Blend);
        let plain = PLAIN.map(|(_, colour)| Ours::Plain(colour));
        for ours in views.into_iter().chain(plain).chain([Ours::Here, Ours::Plain(0), Ours::Plain(0x00FF07)]) {
            assert_eq!(Ours::read(&ours.write()).unwrap_or_default(), ours);
        }
        for text in ["", "view 99", "view", "#12", "#GGGGGG", "#1234567", "stripes"] {
            assert_eq!(Ours::read(text), None, "{text}");
        }
    }

    #[test]
    fn a_mixed_colour_keeps_its_tone() {
        for colour in [0x000000, 0xFFFFFF, 0x5B3A8C, 0xFFC65C] {
            assert_eq!(Ours::mixed(Hsla::from(rgb(colour)).opacity(0.3)), Ours::Plain(colour));
        }
    }

    /// Whatever somebody mixes.
    #[test]
    fn words_can_be_read_on_every_colour() {
        let steps = || (0..=255u32).step_by(15);
        for (r, g) in steps().flat_map(|r| steps().map(move |g| (r, g))) {
            for b in steps() {
                let colour = r << 16 | g << 8 | b;
                let contrast = contrast(Ours::Plain(colour).ink(), rgb(colour));
                assert!(contrast >= 4.5, "{contrast:.2} on #{colour:06X}");
            }
        }
        for view in View::ALL {
            for colour in &view.colours().night.sky[1..] {
                let contrast = contrast(Ours::Blend(view).ink(), rgb(*colour));
                assert!(contrast >= 4.5, "{contrast:.2} on {}", view.name());
            }
        }
    }
}
