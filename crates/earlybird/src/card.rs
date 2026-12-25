//! Our profile as a picture, with our friend code on it, to share anywhere.

use std::sync::Arc;

use anyhow::{Context as _, Result};
use earlybird_screen::{Words, draw_words};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::{Disableable, Icon, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;
use image::imageops::{self, FilterType};
use image::{DynamicImage, ImageFormat, Rgba as Pixel, RgbaImage};

use crate::app::Earlybird;
use crate::files;
use crate::format::{colour, initials};
use crate::model::Who;
use crate::pictures;
use crate::theme::{Palette, palette};

/// Twice as large as on screen, so that it stays sharp.
const WIDTH: u32 = 680;
const HEIGHT: u32 = 600;
const BANNER: u32 = 240;
const PHOTO: u32 = 168;
const EDGE: u32 = 32;
const CORNER: f32 = 24.;

/// What the picture is made of.
struct Card {
    name: String,
    code: String,
    /// Behind initials, and in place of a banner.
    colour: Hsla,
    palette: Palette,
    photo: Option<Vec<u8>>,
    banner: Option<Vec<u8>>,
}

fn parts(colour: Hsla) -> [u8; 3] {
    let Rgba { r, g, b, .. } = colour.to_rgb();
    [r, g, b].map(|part| (part * 255.).round() as u8)
}

/// How much of a pixel lies within a box with round corners: none, all, or some at the edge.
fn within(x: u32, y: u32, (left, top, width, height): (u32, u32, u32, u32), round: f32) -> f32 {
    let from_middle = |at: u32, start: u32, long: u32| (at as f32 + 0.5 - start as f32 - long as f32 / 2.).abs();
    let (x, y) = (from_middle(x, left, width), from_middle(y, top, height));
    let (x, y) = (x - width as f32 / 2. + round, y - height as f32 / 2. + round);
    let outside = x.max(0.).hypot(y.max(0.)) + x.max(y).min(0.) - round;
    (0.5 - outside).clamp(0., 1.)
}

/// Fills a box with round corners, with one colour or a picture of the same size.
fn fill(on: &mut RgbaImage, place: (u32, u32, u32, u32), round: f32, with: impl Fn(u32, u32) -> [u8; 4]) {
    let (left, top, width, height) = place;
    for y in top..(top + height).min(on.height()) {
        for x in left..(left + width).min(on.width()) {
            let [r, g, b, a] = with(x - left, y - top);
            let solid = f32::from(a) / 255. * within(x, y, place, round);
            let below = on.get_pixel_mut(x, y);
            let mix = |over: u8, under: u8| (f32::from(over) * solid + f32::from(under) * (1. - solid)).round() as u8;
            let [br, bg, bb, ba] = below.0;
            *below = Pixel([mix(r, br), mix(g, bg), mix(b, bb), ba.max((solid * 255.) as u8)]);
        }
    }
}

/// Draws a line of words, in the middle of `width` if that is given, and says how high it is.
fn write(on: &mut RgbaImage, words: &Words, (x, y): (u32, u32), width: Option<u32>) -> Result<u32> {
    let drawn = draw_words(words)?;
    let picture = RgbaImage::from_raw(drawn.width, drawn.height, drawn.pixels).context("no words were drawn")?;
    let x = x + width.map_or(0, |width| width.saturating_sub(drawn.width) / 2);
    imageops::overlay(on, &picture, x.into(), y.into());
    Ok(drawn.height)
}

/// The first frame of a picture, cut to fill a box.
fn cut(data: &[u8], width: u32, height: u32) -> Option<RgbaImage> {
    let picture = pictures::first(data).ok()?;
    Some(picture.resize_to_fill(width, height, FilterType::Lanczos3).into_rgba8())
}

impl Card {
    fn draw(&self) -> Result<Vec<u8>> {
        let p = &self.palette;
        let solid = |colour: Hsla| {
            let [r, g, b] = parts(colour);
            move |_, _| [r, g, b, 255]
        };
        let mut card = RgbaImage::new(WIDTH, HEIGHT);
        fill(&mut card, (0, 0, WIDTH, HEIGHT), 0., solid(p.panel));
        let top = (0, 0, WIDTH, BANNER);
        match self.banner.as_deref().and_then(|data| cut(data, WIDTH, BANNER)) {
            Some(banner) => fill(&mut card, top, 0., |x, y| banner.get_pixel(x, y).0),
            None => fill(&mut card, top, 0., solid(self.colour)),
        }

        let ring = 12;
        let (left, above) = (EDGE, BANNER - PHOTO / 2);
        let around = (left - ring, above - ring, PHOTO + ring * 2, PHOTO + ring * 2);
        fill(&mut card, around, around.2 as f32 / 2., solid(p.panel));
        let place = (left, above, PHOTO, PHOTO);
        match self.photo.as_deref().and_then(|data| cut(data, PHOTO, PHOTO)) {
            Some(photo) => fill(&mut card, place, PHOTO as f32 / 2., |x, y| photo.get_pixel(x, y).0),
            None => {
                fill(&mut card, place, PHOTO as f32 / 2., solid(self.colour));
                let words = Words {
                    text: &initials(&self.name),
                    font: "Segoe UI",
                    size: 66.,
                    bold: true,
                    colour: [255; 3],
                    most: PHOTO,
                };
                write(&mut card, &words, (left, above + 38), Some(PHOTO))?;
            }
        }

        let inside = WIDTH - EDGE * 2;
        let line = |text, size, bold, colour| Words { text, font: "Segoe UI", size, bold, colour, most: inside };
        let mut y = above + PHOTO + 20;
        y += write(&mut card, &line(&self.name, 46., true, parts(p.bright)), (EDGE, y), None)?;
        y += write(&mut card, &line("Add me on Earlybird", 26., false, parts(p.secondary)), (EDGE, y), None)?;
        y += 20;
        let code = Words {
            text: &self.code,
            font: "Consolas",
            size: 46.,
            bold: false,
            colour: parts(p.bright),
            most: inside - 24,
        };
        fill(&mut card, (EDGE, y, inside, 92), 14., solid(p.rail));
        write(&mut card, &code, (EDGE, y + 19), Some(inside))?;

        for (x, y, pixel) in card.enumerate_pixels_mut() {
            pixel.0[3] = (within(x, y, (0, 0, WIDTH, HEIGHT), CORNER) * 255.).round() as u8;
        }
        let mut data = std::io::Cursor::new(Vec::new());
        DynamicImage::from(card).write_to(&mut data, ImageFormat::Png)?;
        Ok(data.into_inner())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    File,
    Clipboard,
}

impl Earlybird {
    fn make_card(&mut self, way: Way, window: &mut Window, cx: &mut Context<Self>) {
        let code = self.client.friend_code(false);
        let (who, photo, banner) = {
            let node = self.client.node();
            let who = Who::me(&node);
            let data = |id: Option<_>| id.and_then(|id| node.picture(&id));
            let (photo, banner) = (data(who.pictures.photo), data(who.pictures.banner));
            (who, photo, banner)
        };
        let palette = palette(cx);
        self.making_card = Some(cx.spawn_in(window, async move |this, cx| {
            let code = code.recv().await.unwrap_or_else(|_| Err(anyhow::anyhow!("the network has stopped")));
            let drawn = match code {
                Ok(code) => {
                    let (name, colour) = (who.name.to_string(), colour(&who.key));
                    let card = Card { name, code, colour, palette, photo, banner };
                    cx.background_executor().spawn(async move { card.draw() }).await
                }
                Err(error) => Err(error.context("your friend code cannot be used right now")),
            };
            let _ = this.update_in(cx, |app, window, cx| {
                app.making_card = None;
                cx.notify();
                match drawn {
                    Ok(data) if way == Way::File => {
                        files::keep(&format!("{} on Earlybird", who.name), "png", data, window, cx);
                    }
                    Ok(data) => {
                        let picture = Image::from_bytes(gpui_kit::ImageFormat::Png, data);
                        cx.write_to_clipboard(ClipboardItem::new_image(&Arc::new(picture)));
                        window.push_notification(
                            (NotificationType::Success, SharedString::from("Copied. Paste it where you like.")),
                            cx,
                        );
                    }
                    Err(error) => drop(app.report(Err(error), window, cx)),
                }
            });
        }));
        cx.notify();
    }
}

/// The buttons that make the picture, for our own profile in the settings.
pub fn buttons(app: &Entity<Earlybird>, cx: &App) -> Div {
    let busy = app.read(cx).making_card.is_some();
    let button = |id: &'static str, icon, label: &'static str, way: Way| {
        let app = app.clone();
        Button::new(id)
            .icon(Icon::new(icon))
            .label(label)
            .disabled(busy)
            .on_click(move |_, window, cx| app.update(cx, |app, cx| app.make_card(way, window, cx)))
    };
    div()
        .flex()
        .flex_wrap()
        .gap_2()
        .child(button("card-file", IconName::Save, "Save as a picture", Way::File))
        .child(button("card-copy", IconName::Copy, "Copy picture", Way::Clipboard))
}

#[cfg(test)]
mod tests {
    use gpui_kit::rgb;
    use image::{Rgba, RgbaImage};

    use super::{Card, HEIGHT, WIDTH};
    use crate::theme::ready_made;

    fn png(colour: [u8; 4]) -> Vec<u8> {
        let mut data = std::io::Cursor::new(Vec::new());
        RgbaImage::from_pixel(64, 32, Rgba(colour)).write_to(&mut data, image::ImageFormat::Png).unwrap();
        data.into_inner()
    }

    #[test]
    fn a_card_shows_the_photo_the_banner_and_the_code() {
        let palette = ready_made()[0].palette;
        let card = |photo, banner| {
            let (name, code) = ("Ada 🐦".to_owned(), "Earlybird/@KJEvSVbhk".to_owned());
            let card = Card { name, code, colour: rgb(0x1F75B8).into(), palette, photo, banner };
            image::load_from_memory(&card.draw().unwrap()).unwrap().into_rgba8()
        };
        let plain = card(None, None);
        assert_eq!(plain.dimensions(), (WIDTH, HEIGHT));
        assert_eq!(plain.get_pixel(0, 0).0[3], 0, "the corners are round");
        assert_eq!(plain.get_pixel(400, 40).0, [0x1F, 0x75, 0xB8, 255]);
        assert_eq!(plain.get_pixel(600, 280).0, [0x23, 0x24, 0x28, 255]);
        // White letters on the photo's place, and light ones in the box for the code.
        let light = |picture: &RgbaImage, xs: std::ops::Range<u32>, ys: std::ops::Range<u32>| {
            xs.flat_map(|x| ys.clone().map(move |y| (x, y)))
                .filter(|(x, y)| picture.get_pixel(*x, *y).0[0] > 230)
                .count()
        };
        assert!(light(&plain, 60..180, 180..300) > 200);
        assert!(light(&plain, 60..620, 460..580) > 800);

        let dressed = card(Some(png([200, 30, 30, 255])), Some(png([30, 200, 30, 255])));
        assert_eq!(dressed.get_pixel(116, 240).0, [200, 30, 30, 255]);
        assert_eq!(dressed.get_pixel(400, 40).0, [30, 200, 30, 255]);
        // Windows does not always smooth the edges of a letter the same way, so a few pixels may differ.
        let same = |one: &RgbaImage, other: &RgbaImage| {
            one.dimensions() == other.dimensions()
                && one.pixels().zip(other.pixels()).filter(|(one, other)| one != other).count() < 200
        };
        assert!(!same(&dressed, &plain));
        assert!(!same(&card(Some(png([200, 30, 30, 255])), None), &plain), "a photo alone is noticed");
        // What is no picture is left out, not a reason to fail.
        assert!(same(&card(Some(b"hello".to_vec()), None), &plain));
    }
}
