//! People as birds: a head where there is little room, and a whole one where there is a wire to sit on. Everybody starts
//! as the same crow and makes it their own; whoever would rather be seen by their photo has it for a face.

pub mod drawing;
pub mod maker;
pub mod shapes;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use earlybird_core::{Bird, Key, Part};
use earlybird_net::Mood;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::design::style;
use crate::gallery::{Reel, Spot, draw, draw_once};
use crate::model::Who;
use crate::profile::circle;
use drawing::{ABOVE, BOX, Drawing, HIGH, LEFT, Layer, SLEEP, WIDE};
use shapes::FEATHER_COLOURS;

/// How long someone takes to fall asleep, or to cover their eyes. A little more than its pictures take.
pub const TURNS: Duration = Duration::from_millis(700);
/// From this size on, a sleeping bird moves without being pointed at.
const LARGE: f32 = 48.;

/// Whether someone can be reached, as far as we know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Being {
    /// Their copy is not running.
    Gone,
    Here,
    Away,
    Busy,
}

impl Being {
    pub fn is_here(self) -> bool {
        self != Self::Gone
    }

    /// As it is said beside someone's name. Those who are simply there say what they do.
    pub fn words(self) -> Option<&'static str> {
        match self {
            Self::Gone | Self::Here => None,
            Self::Away => Some("Away"),
            Self::Busy => Some("Do not disturb"),
        }
    }
}

/// What someone was before, what they are now, and since when.
#[derive(Clone, Copy)]
struct Turn {
    from: Mood,
    mood: Mood,
    since: Instant,
}

/// Where someone comes from, and since when, if they are on their way.
type Turning = (Mood, Option<Instant>);

/// What everybody was when they were last drawn, to see who changes.
#[derive(Default)]
pub struct Moods(HashMap<Key, Turn>);

impl Moods {
    /// How someone is drawn who is like that now: where they come from, and when they left that, if it was just now.
    fn see(&mut self, key: Key, mood: Mood, now: Instant) -> Turning {
        let turn = self.0.entry(key).or_insert(Turn { from: mood, mood, since: now });
        if turn.mood != mood {
            *turn = Turn { from: turn.mood, mood, since: now };
        }
        let turning = turn.from != turn.mood && now.duration_since(turn.since) < TURNS;
        (turn.from, turning.then_some(turn.since))
    }
}

/// The bird of someone who has not made one: the same crow for all, with a few feathers in a colour of their own.
pub fn given(key: &Key) -> Bird {
    Bird::default().with(Part::FeatherColour, 1 + usize::from(key[0]) % (FEATHER_COLOURS.len() - 1))
}

pub fn bird_of(who: &Who) -> Bird {
    who.bird.unwrap_or(given(&who.key).with_picture(who.pictures.photo.is_some()))
}

/// How a bird is drawn.
#[derive(Clone, Copy)]
pub struct Shown {
    /// How wide its box is. What it wears reaches above that.
    pub size: f32,
    pub whole: bool,
    /// What it wears may reach above its box. If not, a head is a little smaller under a tall hat.
    pub over: bool,
    /// A photo that moves does so.
    pub moving: bool,
    /// The colour of what rises from it while it sleeps.
    pub ink: Hsla,
    /// The colour of the sun behind it, if it sits in a view.
    pub sun: Option<u32>,
}

impl Shown {
    /// How large one unit of the drawing is, and how many of them it is moved to the side and down.
    fn placed(&self, bird: &Bird) -> [f32; 3] {
        let unit = self.size / BOX;
        if self.whole || self.over {
            return [unit, 0., 0.];
        }
        let [large, aside, down] = drawing::fitted(bird);
        [unit * large, aside / large, down / large]
    }
}

impl Earlybird {
    pub fn being(&self, key: &Key) -> Being {
        // Not both locks at once.
        let me = self.client.node().me();
        if *key != me && !self.client.is_online(key) {
            return Being::Gone;
        }
        match self.client.mood_of(key) {
            Mood::Here => Being::Here,
            Mood::Away => Being::Away,
            Mood::Busy => Being::Busy,
        }
    }

    /// The mood somebody is drawn in. Those who are gone do not sleep.
    fn mood_shown(&self, key: &Key) -> Mood {
        match self.being(key) {
            Being::Away => Mood::Away,
            Being::Busy => Mood::Busy,
            Being::Gone | Being::Here => Mood::Here,
        }
    }

    /// Someone's bird as they are now.
    pub fn bird(&self, who: &Who, shown: Shown, cx: &mut Context<Self>) -> Div {
        let mood = self.mood_shown(&who.key);
        let turn = self.moods.borrow_mut().see(who.key, mood, Instant::now());
        let bird = bird_of(who);
        let photo = who.pictures.photo.filter(|_| bird.picture);
        let photo = photo.and_then(|id| self.picture(id, spot(shown.size), cx));
        self.any_bird(bird, photo, mood, turn, shown, cx)
    }

    /// A bird that is only looked at, such as one that could be ours.
    pub fn tried(&self, bird: Bird, photo: Option<Arc<Reel>>, mood: Mood, shown: Shown, cx: &mut Context<Self>) -> Div {
        self.any_bird(bird, photo, mood, (mood, None), shown, cx)
    }

    /// Draws it, unless it is drawn already. Gives whether it is.
    pub fn is_drawn(&self, bird: Bird, photo: bool, mood: Mood, shown: Shown, cx: &mut Context<Self>) -> bool {
        let layers: &[Layer] = if photo { &[Layer::Behind, Layer::Before] } else { &[Layer::All] };
        let wide = self.gallery.pixels(WIDE * shown.placed(&bird)[0]);
        let still = |layer| Drawing { bird, whole: shown.whole, layer, from: mood, mood, sun: shown.sun };
        // All of them are asked for, whatever the first one gives.
        let missing = layers.iter().filter(|layer| self.drawing(still(**layer), wide, cx).is_none()).count();
        missing == 0
    }

    /// The same, on its way from one mood to another: which one that was, and when it left it.
    pub fn any_bird(
        &self,
        bird: Bird,
        photo: Option<Arc<Reel>>,
        mood: Mood,
        turn: Turning,
        shown: Shown,
        cx: &mut Context<Self>,
    ) -> Div {
        let [unit, aside, down] = shown.placed(&bird);
        let moving = shown.moving || self.always_move;
        let layer = |layer: Layer, cx: &mut Context<Self>| {
            let drawing = Drawing { bird, whole: shown.whole, layer, from: mood, mood, sun: shown.sun };
            self.layer(drawing, turn, (aside - LEFT, down - ABOVE), unit, cx)
        };
        let high = if shown.whole { shown.size * HIGH / BOX } else { shown.size };
        let place = div().flex_none().relative().w(px(shown.size)).h(px(high));
        let place = match photo {
            Some(photo) => {
                let [left, top, wide, high] = drawing::photo_at(mood, shown.whole);
                let [left, top, wide, high] = [left + aside, top + down, wide, high].map(|side| side * unit);
                let photo = draw(&photo, moving, |image| image.rounded_full(), cx);
                let photo =
                    div().absolute().left(px(left)).top(px(top)).w(px(wide)).h(px(high)).rounded_full().children(photo);
                let (behind, before) = (layer(Layer::Behind, cx), layer(Layer::Before, cx));
                place.child(behind).child(photo).child(before)
            }
            None => place.child(layer(Layer::All, cx)),
        };
        // Clear of a hat.
        let far = if bird.get(Part::Hat) == 0 { 0. } else { shown.size * 5. / BOX };
        place.children((mood == Mood::Away).then(|| self.asleep(shown, cx).ml(px(far))))
    }

    /// One of the pictures that make a bird, with its box at `x` and `y`. All in units of the drawing but for `unit`,
    /// which is how large one is.
    fn layer(
        &self,
        drawing: Drawing,
        (from, turning): Turning,
        (x, y): (f32, f32),
        unit: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let wide = self.gallery.pixels(WIDE * unit);
        let turn = Drawing { from, ..drawing };
        let picture = match turning {
            // Until the pictures of it are drawn, they sit as before.
            Some(since) => match self.drawing(turn, wide, cx) {
                Some(reel) => draw_once(&reel, since, cx),
                None => {
                    let before = Drawing { mood: from, ..turn };
                    self.drawing(before, wide, cx).and_then(|reel| draw(&reel, false, |image| image, cx))
                }
            },
            None => match self.drawing(drawing, wide, cx) {
                Some(reel) => draw(&reel, false, |image| image, cx),
                None => self.drawn_before(turn, wide).and_then(|reel| draw_once(&reel, Instant::now() - TURNS, cx)),
            },
        };
        let place = div().absolute().left(px(x * unit)).top(px(y * unit));
        place.w(px(WIDE * unit)).h(px(WIDE * unit * drawing.high())).children(picture)
    }

    /// What rises from someone asleep.
    fn asleep(&self, shown: Shown, cx: &mut Context<Self>) -> Div {
        let [left, top, wide, high] = SLEEP.map(|side| side * shown.size / BOX);
        let ink = Rgba::from(shown.ink);
        let part = |side: f32| (side.clamp(0., 1.) * 255.).round() as u32;
        let ink = (part(ink.r) << 16) | (part(ink.g) << 8) | part(ink.b);
        let moving = shown.moving || self.always_move || shown.size >= LARGE;
        let letters = self.sleeping(ink, self.gallery.pixels(wide), cx);
        let letters = letters.and_then(|reel| draw(&reel, moving, |image| image, cx));
        div().absolute().left(px(left)).top(px(top)).w(px(wide)).h(px(high)).children(letters)
    }

    /// A photo by itself, as it was before there were birds. It too shows whether its owner can be reached.
    pub fn only_photo(&self, who: &Who, photo: Option<Arc<Reel>>, shown: Shown, cx: &mut Context<Self>) -> Div {
        let mood = self.mood_shown(&who.key);
        let turn = self.moods.borrow_mut().see(who.key, mood, Instant::now());
        let face = circle(self, photo, shown.size, shown.moving, cx);
        if mood == Mood::Here && turn.1.is_none() {
            return face;
        }
        // What is drawn before a photo, moved so that it lies right on this one.
        let [left, top, wide, _] = drawing::photo_at(Mood::Here, false);
        let drawing =
            Drawing { bird: Bird::default(), whole: false, layer: Layer::Before, from: mood, mood, sun: None };
        let dark = self.layer(drawing, turn, (-LEFT - left, -ABOVE - top), shown.size / wide, cx);
        face.child(dark).children((mood == Mood::Away).then(|| self.asleep(shown, cx)))
    }
}

/// How large a photo is opened for a bird of this size.
fn spot(size: f32) -> Spot {
    match size * 44. / BOX {
        wide if wide <= Spot::Row.width() => Spot::Row,
        wide if wide <= Spot::Photo.width() => Spot::Photo,
        _ => Spot::Portrait,
    }
}

/// A small sign at the edge of someone, for whether they can be reached. `behind` is the colour around it.
pub fn sign(being: Being, size: f32, behind: Hsla) -> Div {
    // As in the drawings of the birds: a dot seven wide, in a ring.
    let unit = (size / BOX).max(0.5);
    let (dot, ring) = ((14. * unit).round(), (2.4 * unit).round().max(2.));
    let colour: Hsla = match being {
        Being::Gone => rgb(0x8A87A0),
        Being::Here => rgb(0x3ECF8E),
        Being::Away => rgb(0xFFC23D),
        Being::Busy => rgb(0xF0525A),
    }
    .into();
    let hole = |across: f32, left: f32, top: f32| {
        div().absolute().left(px(left)).top(px(top)).size(px(across)).rounded_full().bg(behind)
    };
    let face = div().relative().size(px(dot)).rounded_full().overflow_hidden().bg(colour);
    let face = match being {
        Being::Here => face,
        Being::Gone => face.child(hole(dot / 2., dot / 4., dot / 4.)),
        // A moon.
        Being::Away => face.child(hole(dot * 0.8, dot * -0.12, dot * -0.12)),
        Being::Busy => face.flex().items_center().justify_center().child(
            div().w(px((dot * 0.58).round())).h(px((dot * 0.2).round().max(2.))).rounded_full().bg(rgb(0xFFFFFF)),
        ),
    };
    div().absolute().right(px(-ring)).bottom(px(-ring)).p(px(ring)).rounded_full().bg(behind).child(face)
}

/// The colour around a sign where there is a view behind it.
pub fn around_sign(cx: &App) -> Hsla {
    if style(cx).night { rgb(0x17142B).into() } else { rgb(0xFFFFFF).into() }
}

/// Someone's head as it is seen where there is little room.
pub fn head(app: &Earlybird, who: &Who, size: f32, moving: bool, cx: &mut Context<Earlybird>) -> Div {
    let shown = Shown { size, whole: false, over: false, moving, ink: style(cx).ink, sun: None };
    app.bird(who, shown, cx)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use earlybird_core::{Bird, Part};
    use earlybird_net::Mood;
    use gpui_kit::{DevicePixels, SvgRenderer, SvgSize, size};

    use super::drawing::{Drawing, Layer, WIDE, sleeping};
    use super::shapes::*;
    use super::{Moods, TURNS, given};

    /// How many choices there are for each part.
    const CHOICES: [(Part, usize); 13] = [
        (Part::Kind, KINDS.len()),
        (Part::Colour, COLOURS.len()),
        (Part::Hat, HATS.len()),
        (Part::Glasses, GLASSES.len()),
        (Part::Extra, EXTRAS.len()),
        (Part::Feathers, FEATHERS.len()),
        (Part::Feet, FEET.len()),
        (Part::Eyes, EYES.len()),
        (Part::Beak, BEAKS.len()),
        (Part::Markings, MARKS.len()),
        (Part::EyeColour, EYE_COLOURS.len()),
        (Part::FeatherColour, FEATHER_COLOURS.len()),
        (Part::BeakColour, BEAK_COLOURS.len()),
    ];

    /// The picture, `wide` across.
    fn picture(renderer: &SvgRenderer, svg: &str, wide: i32, high: i32) -> Vec<u8> {
        let parsed = renderer.parse_svg(svg.as_bytes()).unwrap_or_else(|error| panic!("{error}: {svg}"));
        let size = size(DevicePixels(wide), DevicePixels(high));
        renderer.render_parsed(&parsed, SvgSize::ExactSize(size)).unwrap().as_bytes(0).unwrap().to_vec()
    }

    #[test]
    fn everything_one_can_choose_is_seen() {
        let renderer = SvgRenderer::new(Arc::new(()));
        for whole in [false, true] {
            let still =
                |bird| Drawing { bird, whole, layer: Layer::All, from: Mood::Here, mood: Mood::Here, sun: None };
            let high = (80. * still(Bird::default()).high()) as i32;
            let draw = |drawing: Drawing| picture(&renderer, &drawing.steps()[0].0, 80, high);
            let start = Bird::default();
            for (part, count) in CHOICES {
                let mut seen: Vec<Vec<u8>> = Vec::new();
                for choice in 0..count {
                    let bird = start.with(part, choice);
                    let now = draw(still(bird));
                    let same = seen.iter().position(|before| *before == now);
                    // What a crow has by itself, feet that a head does not show, and a belly below it.
                    let unseen = !whole && (part == Part::Feet || (part == Part::Markings && choice == 1));
                    let its_own = part == Part::Feathers && choice == 1;
                    assert_eq!(same.is_some(), choice > 0 && unseen || its_own, "{part:?} {choice}, whole: {whole}");
                    seen.push(now);
                }
            }
            for mood in [Mood::Away, Mood::Busy] {
                let changed = draw(Drawing { from: mood, mood, ..still(start) }) != draw(still(start));
                assert!(changed, "{mood:?}, whole: {whole}");
            }
        }
        for (letters, _) in sleeping(0xFFFFFF) {
            assert!(picture(&renderer, &letters, 48, 60).iter().any(|part| *part > 0));
        }
    }

    #[test]
    fn someone_turns_once_and_then_sits_still() {
        let (mut moods, start) = (Moods::default(), Instant::now());
        let key = [7; 32];
        assert_eq!(moods.see(key, Mood::Away, start), (Mood::Away, None), "was so before we looked");
        assert_eq!(moods.see(key, Mood::Here, start), (Mood::Away, Some(start)));
        let later = start + Duration::from_millis(100);
        assert_eq!(moods.see(key, Mood::Here, later), (Mood::Away, Some(start)));
        assert_eq!(moods.see(key, Mood::Here, start + TURNS).1, None);
    }

    #[test]
    fn everybody_starts_as_a_crow() {
        for first in 0..=255 {
            let bird = given(&[first; 32]);
            let feathers = bird.get(Part::FeatherColour);
            assert!((1..FEATHER_COLOURS.len()).contains(&feathers));
            assert_eq!(bird.with(Part::FeatherColour, 0), Bird::default());
        }
    }

    #[test]
    fn every_kind_has_eyes_of_a_colour_that_suits_it() {
        assert!(EYES[0].iris, "what they have by themselves");
        for (number, kind) in KINDS.iter().enumerate() {
            let look = |mood| {
                let bird = of_kind(number);
                Drawing { bird, whole: true, layer: Layer::All, from: mood, mood, sun: None }.steps()[0].0.clone()
            };
            let iris = format!("#{:06x}", kind.iris);
            assert!(look(Mood::Here).contains(&iris), "{}", kind.name);
            assert_ne!(look(Mood::Here), look(Mood::Away), "{}", kind.name);
        }
    }

    /// For looking at them: writes a sheet of birds to the file that this names.
    #[test]
    #[ignore = "only for looking at the birds: needs EARLYBIRD_SHEET"]
    fn draw_a_sheet() {
        let path = std::env::var("EARLYBIRD_SHEET").unwrap();
        let renderer = SvgRenderer::new(Arc::new(()));
        type One = (Bird, Mood, Layer);
        let mut rows: Vec<(bool, Vec<One>)> = Vec::new();
        let kinds = |mood| (0..KINDS.len()).map(move |n| (of_kind(n), mood, Layer::All)).collect::<Vec<_>>();
        for whole in [true, false] {
            for mood in [Mood::Here, Mood::Away, Mood::Busy] {
                rows.push((whole, kinds(mood)));
            }
        }
        for part in [Part::Hat, Part::Glasses, Part::Extra, Part::Feathers, Part::Eyes, Part::Beak, Part::Feet] {
            let count = CHOICES.iter().find(|(one, _)| *one == part).unwrap().1;
            let all = (0..count).map(|n| (of_kind(n % KINDS.len()).with(part, n), Mood::Here, Layer::All));
            rows.push((part == Part::Feet || part == Part::Hat, all.collect()));
        }
        rows.push((
            true,
            [Mood::Here, Mood::Busy].map(|mood| (of_kind(1).with(Part::Hat, 3), mood, Layer::Behind)).to_vec(),
        ));
        rows.push((
            true,
            [Mood::Here, Mood::Busy].map(|mood| (of_kind(1).with(Part::Hat, 3), mood, Layer::Before)).to_vec(),
        ));
        const CELL: i32 = 150;
        let (width, height) = (CELL * 9, rows.len() as i32 * 190);
        let mut sheet = image::RgbaImage::from_pixel(width as u32, height as u32, image::Rgba([46, 42, 88, 255]));
        for (y, (whole, row)) in rows.into_iter().enumerate() {
            for (x, (bird, mood, layer)) in row.into_iter().enumerate() {
                let drawing = Drawing { bird, whole, layer, from: mood, mood, sun: whole.then_some(0xFFE9B8) };
                let high = (CELL as f32 * drawing.high()) as i32;
                let mut pixels = picture(&renderer, &drawing.steps()[0].0, CELL, high);
                pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|pixel| pixel.swap(0, 2));
                let one = image::RgbaImage::from_raw(CELL as u32, high as u32, pixels).unwrap();
                image::imageops::overlay(&mut sheet, &one, x as i64 * CELL as i64, y as i64 * 190);
            }
        }
        sheet.save(path).unwrap();
        assert_eq!(WIDE, 80.);
    }

    fn of_kind(number: usize) -> Bird {
        Bird::default().with(Part::Kind, number)
    }
}
