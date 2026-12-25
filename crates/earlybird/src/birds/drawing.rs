//! One bird as an SVG, from its shapes and what was chosen. The app turns that into a picture once for each size.

use std::fmt::Write;
use std::time::Duration;

use earlybird_core::{Bird, Part};
use earlybird_net::Mood;

use super::shapes::*;

/// What is drawn, in the units of the shapes: the box itself, and room around it for hats and wings.
pub const BOX: f32 = 64.;
pub const LEFT: f32 = 8.;
pub const ABOVE: f32 = 22.;
pub const WIDE: f32 = BOX + 2. * LEFT;
/// How far down a head and a whole bird reach.
pub const HEAD_HIGH: f32 = 62.;
pub const HIGH: f32 = 76.;
/// Where the wire is under a whole bird.
pub const WIRE: f32 = 68.;
/// The middle of a photo, and how wide it is.
const PHOTO: (f32, f32, f32) = (32., 32.5, 44.);

/// How long it takes to fall asleep or to cover the eyes, and in how many pictures.
const STEPS: u32 = 14;
const STEP: Duration = Duration::from_millis(40);

const DARK: [f32; 3] = [20., 8., 24.];
const PALE: [f32; 3] = [255., 246., 226.];
const TOES: u32 = 0xFFB52E;
/// The feet that are boots, in the list of feet.
const BOOTS: usize = 5;

/// Which part of the picture: a photo lies between the two others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Layer {
    All,
    Behind,
    Before,
}

/// Everything that tells one picture of a bird from another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Drawing {
    pub bird: Bird,
    /// With its body and feet, or only the head.
    pub whole: bool,
    pub layer: Layer,
    /// Where it comes from, and what it is now. The same, if it sits still.
    pub from: Mood,
    pub mood: Mood,
}

/// How far a bird is asleep, and how far its wings are over its eyes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Pose {
    asleep: f32,
    covered: f32,
}

impl Pose {
    fn of(mood: Mood) -> Self {
        let on = |yes| f32::from(u8::from(yes));
        Self { asleep: on(mood == Mood::Away), covered: on(mood == Mood::Busy) }
    }

    fn between(self, to: Self, done: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * done;
        Self { asleep: mix(self.asleep, to.asleep), covered: mix(self.covered, to.covered) }
    }

    /// The body of someone asleep sinks onto its feet: how far down, how much wider and how much lower it is. A head
    /// stays where it is.
    fn sinks(self, whole: bool) -> (f32, f32, f32) {
        let part = if whole { self.asleep } else { 0. };
        (9. * part, 1. + 0.04 * part, 1. - 0.05 * part)
    }
}

/// Where the photo is, in the units of the shapes: from the left, from the top, how wide and how high.
pub fn photo_at(mood: Mood, whole: bool) -> [f32; 4] {
    let (down, wider, higher) = Pose::of(mood).sinks(whole);
    let (x, y, size) = PHOTO;
    let (x, y) = (32. + (x - 32.) * wider, 56. + (y - 56.) * higher + down);
    let (w, h) = (size * wider, size * higher);
    [x - w / 2., y - h / 2., w, h]
}

fn towards(colour: u32, to: [f32; 3], part: f32) -> u32 {
    [16, 8, 0].iter().zip(to).fold(0, |all, (shift, to)| {
        let from = ((colour >> shift) & 0xFF) as f32;
        all | (((from * (1. - part) + to * part).round() as u32) << shift)
    })
}

fn darker(colour: u32, part: f32) -> u32 {
    towards(colour, DARK, part)
}

fn paler(colour: u32, part: f32) -> u32 {
    towards(colour, PALE, part)
}

fn is_bright(colour: u32) -> bool {
    let part = |shift: u32, share: f32| ((colour >> shift) & 0xFF) as f32 * share;
    part(16, 0.3) + part(8, 0.59) + part(0, 0.11) > 0.55 * 255.
}

/// One of a list, or its first for a number that this version does not know.
fn one<T>(list: &[T], number: usize) -> &T {
    list.get(number).unwrap_or(&list[0])
}

/// What is written so far.
struct Page(String);

impl Page {
    fn put(&mut self, outline: &str, fill: &str, more: &str) {
        if !outline.is_empty() {
            let _ = write!(self.0, r#"<path d="{outline}" fill="{fill}"{more}/>"#);
        }
    }

    fn fill(&mut self, outline: &str, colour: u32) {
        self.put(outline, &format!("#{colour:06x}"), "");
    }

    fn flat(&mut self, shape: Flat) {
        self.put(shape.0, shape.1, "");
    }

    fn line(&mut self, outline: &str, colour: &str, width: f32, more: &str) {
        let line = r#"stroke-linecap="round" stroke-linejoin="round""#;
        self.put(outline, "none", &format!(r#" stroke="{colour}" stroke-width="{width}" {line}{more}"#));
    }

    fn group(&mut self, transform: &str, opacity: f32, draw: impl FnOnce(&mut Self)) {
        if opacity > 0. {
            let _ = write!(self.0, r#"<g transform="{transform}" opacity="{opacity:.3}">"#);
            draw(self);
            self.0.push_str("</g>");
        }
    }
}

/// The colours of a bird. One of its own keeps the pattern of its kind, in shades of that colour.
struct Coat {
    body: u32,
    cap: u32,
    mask: u32,
    wing: u32,
    bar: u32,
    chest: u32,
    around: String,
    feathers: u32,
    /// Behind the eyes.
    face: u32,
    rim: u32,
}

impl Coat {
    fn of(bird: &Bird, kind: &Kind, eyes: &Eyes) -> Self {
        let own = one(&COLOURS, bird.get(Part::Colour)).1;
        let or = |shade: fn(u32, f32) -> u32, part: f32, by_itself: Option<u32>| {
            own.map(|own| shade(own, part)).or(by_itself).unwrap_or(kind.body)
        };
        let body = own.unwrap_or(kind.body);
        let cap = or(darker, 0.24, kind.top.map(|(.., colour)| colour));
        let mask = or(paler, 0.8, kind.mask);
        // The caps of these two reach below the eyes.
        let capped = matches!(kind.name, "Robin" | "Chickadee");
        let face = if kind.mask.is_some() {
            mask
        } else if capped {
            cap
        } else {
            body
        };
        let rim = if eyes.iris {
            darker(if kind.mask.is_some() { body } else { face }, 0.42)
        } else {
            kind.rim.filter(|_| own.is_none()).unwrap_or(darker(face, 0.14))
        };
        let around = own.map(|own| format!("#{:06x}", darker(own, 0.55)));
        let by_itself = match own {
            Some(own) => Some(if kind.top.is_some() { cap } else { own }),
            None => kind.crest_colour,
        };
        Self {
            body,
            cap,
            mask,
            wing: or(darker, 0.26, Some(kind.wing)),
            bar: or(paler, 0.7, kind.bar),
            chest: or(paler, 0.4, Some(kind.chest)),
            around: around.or(kind.around.map(|around| around.1.to_owned())).unwrap_or_default(),
            feathers: one(&FEATHER_COLOURS, bird.get(Part::FeatherColour)).1.or(by_itself).unwrap_or(kind.body),
            face,
            rim,
        }
    }
}

const SHADES: &str = r##"<defs><linearGradient id="low" gradientUnits="userSpaceOnUse" x1="26" y1="8" x2="36" y2="57"><stop offset="0" stop-color="#fff" stop-opacity=".14"/><stop offset=".45" stop-color="#fff" stop-opacity="0"/><stop offset="1" stop-color="#1a0818" stop-opacity=".2"/></linearGradient><linearGradient id="beak" x1="0" y1="0" x2="1" y2=".6"><stop offset=".45" stop-color="#fff" stop-opacity=".16"/><stop offset=".55" stop-color="#3a1400" stop-opacity=".2"/></linearGradient></defs>"##;

/// A drawing `wide` and `high`, that begins at `left` and `top`.
fn sheet([left, top, wide, high]: [f32; 4], draw: impl FnOnce(&mut Page)) -> String {
    let mut page = Page(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{left} {top} {wide} {high}" width="{wide}" height="{high}">"#
    ));
    draw(&mut page);
    page.0.push_str("</svg>");
    page.0
}

impl Drawing {
    /// How high the picture is for its width.
    pub fn high(&self) -> f32 {
        (ABOVE + if self.whole { HIGH } else { HEAD_HIGH }) / WIDE
    }

    /// The pictures of it, one after the other, and how long each is seen.
    pub fn steps(&self) -> Vec<(String, Duration)> {
        let (from, to) = (Pose::of(self.from), Pose::of(self.mood));
        if from == to {
            return vec![(self.svg(to), Duration::ZERO)];
        }
        let steps = (1..=STEPS).map(|step| from.between(to, settling(step as f32 / STEPS as f32)));
        steps.map(|pose| (self.svg(pose), STEP)).collect()
    }

    fn svg(&self, pose: Pose) -> String {
        let high = ABOVE + if self.whole { HIGH } else { HEAD_HIGH };
        sheet([-LEFT, -ABOVE, WIDE, high], |page| {
            page.0.push_str(SHADES);
            let (down, wider, higher) = pose.sinks(self.whole);
            let sinks = format!("translate(32 {}) scale({wider} {higher}) translate(-32 -56)", 56. + down);
            if self.layer != Layer::Before {
                if self.whole {
                    self.feet(page);
                }
                page.group(&sinks, 1., |page| self.behind(page));
            }
            page.group(&sinks, 1., |page| match self.layer {
                Layer::All => {
                    self.face(pose, page);
                    self.worn(pose, page);
                }
                Layer::Behind => {}
                Layer::Before => self.worn(pose, page),
            });
        })
    }

    fn kind(&self) -> &'static Kind {
        KINDS.get(self.bird.get(Part::Kind)).unwrap_or(&KINDS[0])
    }

    fn coat(&self) -> Coat {
        Coat::of(&self.bird, self.kind(), one(&EYES, self.bird.get(Part::Eyes)))
    }

    fn feet(&self, page: &mut Page) {
        let number = self.bird.get(Part::Feet);
        let (feet, body) = (one(&FEET, number), self.coat().body);
        let toes = one(&BEAK_COLOURS, self.bird.get(Part::BeakColour)).1.unwrap_or(TOES);
        page.fill(feet.legs, darker(toes, 0.22));
        page.fill(feet.toes, toes);
        page.line(feet.ridge, &format!("#{:06x}", darker(toes, 0.16)), 0.8, "");
        page.fill(feet.claws, darker(toes, 0.72));
        page.fill(feet.shoe, if number == BOOTS { 0xE0483E } else { darker(body, 0.2) });
        page.put(feet.sole, "#120c26", r#" opacity=".55""#);
        page.fill(THIGH, darker(body, 0.14));
    }

    /// What is behind a photo: the feathers on top, and the body.
    fn behind(&self, page: &mut Page) {
        let (bird, kind, coat) = (&self.bird, self.kind(), self.coat());
        if one(&HATS, bird.get(Part::Hat)).1.is_empty() {
            let feathers = one(&FEATHERS, bird.get(Part::Feathers)).1.unwrap_or(kind.crest);
            page.fill(feathers, coat.feathers);
            page.put(feathers, "url(#low)", "");
        }
        let body = self.body();
        page.fill(body, coat.body);
        if self.layer != Layer::All {
            return page.put(body, "url(#low)", "");
        }
        if kind.mask.is_some() {
            page.fill(MASK, coat.mask);
        }
        if let Some((whole, head, _)) = kind.top {
            page.fill(if self.whole { whole } else { head }, coat.cap);
        }
        let mark = one(&MARKS, bird.get(Part::Markings));
        if let Some(shape) = mark.shape.filter(|_| self.whole || !mark.low) {
            page.flat(shape);
        }
        if let Some(around) = kind.around {
            page.put(around.0, &coat.around, "");
        }
        if self.whole {
            page.put(CHEST, &format!("#{:06x}", coat.chest), r#" opacity=".6""#);
        }
        page.put(body, "url(#low)", "");
    }

    fn body(&self) -> &'static str {
        match self.layer {
            Layer::Behind | Layer::Before => ROUND,
            Layer::All if self.whole => BODY,
            Layer::All if self.kind().head_beak.is_some() && self.bird.get(Part::Beak) == 0 => CROW_HEAD,
            Layer::All => HEAD,
        }
    }

    fn face(&self, pose: Pose, page: &mut Page) {
        let (bird, kind, coat) = (&self.bird, self.kind(), self.coat());
        let eyes = one(&EYES, bird.get(Part::Eyes));
        page.fill(eyes.rim, coat.rim);
        page.fill(eyes.lids, darker(coat.face, 0.07));
        let line = if is_bright(coat.face) { format!("#{:06x}", darker(coat.face, 0.62)) } else { "#fff".into() };
        // Under the wings there is nothing to see of them. A head has no wings, so it only shuts them.
        let shut = if self.whole { f32::from(u8::from(pose.covered > 0.8)) } else { pose.covered };
        page.group("", (1. - pose.asleep) * (1. - shut), |page| {
            page.put(eyes.white, "#fff", "");
            if eyes.iris {
                let (_, iris, edge) = *one(&EYE_COLOURS, bird.get(Part::EyeColour));
                page.fill(IRIS_OUT, edge);
                page.fill(IRIS_IN, iris);
                page.fill(PUPIL, 0x33190F);
                page.put(GLINT, "#fff", "");
            }
            page.line(eyes.lines, &line, 2.4, "");
        });
        page.group("", pose.asleep, |page| page.line(NAP, &line, 2.4, ""));
        page.group("", if self.whole { 0. } else { pose.covered }, |page| page.line(SHUT, &line, 2.4, ""));
        // Rosy cheeks are larger.
        if bird.get(Part::Markings) != 2 {
            page.put(BLUSH, "#ff7f9c", r#" opacity=".5""#);
        }
        let by_itself = kind.head_beak.filter(|_| !self.whole).unwrap_or(kind.beak);
        let beak = one(&BEAKS, bird.get(Part::Beak)).1.unwrap_or(by_itself);
        page.fill(beak, one(&BEAK_COLOURS, bird.get(Part::BeakColour)).1.unwrap_or(kind.beak_colour));
        page.put(beak, "url(#beak)", "");
    }

    /// What it wears, and its wings.
    fn worn(&self, pose: Pose, page: &mut Page) {
        let (bird, photo) = (&self.bird, self.layer != Layer::All);
        if photo {
            // It is darker while its owner is not to be reached.
            let dark = 0.55 * pose.asleep + if self.whole { 0. } else { 0.4 * pose.covered };
            page.put(DIM, "#120c26", &format!(r#" opacity="{dark:.3}""#));
        }
        let extra = one(&EXTRAS, bird.get(Part::Extra));
        let up = if extra.neck && !self.whole { "translate(0 -1.5)" } else { "" };
        page.group(up, 1., |page| {
            extra.pieces.into_iter().flatten().for_each(|piece| page.flat(piece));
            // A photo has no eyes for eyebrows, but a head for headphones.
            if let Some(line) = extra.line.filter(|_| !photo || extra.pieces[0].is_some()) {
                page.line(line.0, line.1, 3., "");
            }
        });
        if !photo {
            let glasses = one(&GLASSES, bird.get(Part::Glasses));
            page.flat(glasses.lens);
            page.line(glasses.frame.0, glasses.frame.1, 2.2, "");
            if glasses.shines {
                page.put(SHINE, "#fff", r#" opacity=".55""#);
            }
        }
        one(&HATS, bird.get(Part::Hat)).1.iter().for_each(|piece| page.flat(*piece));
        if self.whole {
            self.wings(pose.covered, photo, page);
        }
    }

    fn wings(&self, covered: f32, photo: bool, page: &mut Page) {
        let (kind, coat) = (self.kind(), self.coat());
        // A photo has wings only to hide behind them.
        let there = if photo { (covered * 4.).clamp(0., 1.) } else { 1. };
        let (up, turned, wider, longer) = if photo { (2., 66., 2., 1.35) } else { (-9., 95., 1.8, 1.06) };
        let grown = |to: f32| 1. + (to - 1.) * covered;
        for (side, x, wing, bar, quill) in [(-1., 9.5, LEFT_WING, LEFT_BAR, LEFT_QUILL), (1., 54.5, WING, BAR, QUILL)] {
            let moved = format!(
                "translate({} {}) rotate({}) scale({} {}) translate({} -34)",
                x + side * covered,
                34. + up * covered,
                side * turned * covered,
                grown(wider),
                grown(longer),
                -x
            );
            page.group(&moved, there, |page| {
                page.fill(wing, coat.wing);
                if kind.bar.is_some() {
                    page.group("", 1. - covered.clamp(0., 1.), |page| page.fill(bar, coat.bar));
                }
                page.line(quill, &format!("#{:06x}", darker(coat.wing, 0.28)), 0.9, "");
            });
        }
    }
}

/// A little too far, and back.
fn settling(done: f32) -> f32 {
    let left = done.clamp(0., 1.) - 1.;
    1. + 2.2 * left.powi(3) + 1.2 * left.powi(2)
}

/// Where the letters over a sleeping bird are, in the units of the shapes: left, top, wide and high.
pub const SLEEP: [f32; 4] = [44., -10., 24., 30.];
/// Over how long they rise, and in how many pictures.
const RISE_STEPS: u32 = 36;
const RISE: Duration = Duration::from_millis(3000);

/// The letters that rise from someone who sleeps.
pub fn sleeping(colour: u32) -> Vec<(String, Duration)> {
    let letters = [("M50 10H55L50 16H55", 0.), ("M57 -1H63.5L57 6.5H63.5", 0.23)];
    let step = |step: u32| {
        sheet(SLEEP, |page| {
            for (letter, late) in letters {
                let done = (step as f32 / RISE_STEPS as f32 - late).rem_euclid(1.);
                let seen = if done < 0.35 { done / 0.35 } else { ((1. - done) / 0.3).min(1.) };
                let (x, y) = (6. * done - 3., 5. - 11. * done);
                page.group(&format!("translate({x} {y})"), seen, |page| {
                    page.line(letter, &format!("#{colour:06x}"), 1.8, "");
                });
            }
        })
    };
    // The first is what those see who want nothing to move, so there both can be read.
    (0..RISE_STEPS).map(|n| (step((n + RISE_STEPS / 2) % RISE_STEPS), RISE / RISE_STEPS)).collect()
}

#[cfg(test)]
mod tests {
    use earlybird_core::{Bird, Part};
    use earlybird_net::Mood;

    use super::{Drawing, Layer, darker, paler, photo_at, settling, sleeping};

    fn drawing(bird: Bird) -> Drawing {
        Drawing { bird, whole: true, layer: Layer::All, from: Mood::Here, mood: Mood::Here }
    }

    #[test]
    fn choices_that_this_version_does_not_know_are_drawn_as_the_first() {
        let plain = drawing(Bird::default()).steps();
        for part in [Part::Kind, Part::Hat, Part::Eyes, Part::Colour, Part::BeakColour, Part::Feet] {
            assert!(drawing(Bird::default().with(part, 200)).steps() == plain, "{part:?}");
            assert!(drawing(Bird::default().with(part, 1)).steps() != plain, "{part:?}");
        }
    }

    #[test]
    fn a_bird_that_changes_ends_as_it_will_sit() {
        for (from, mood) in [(Mood::Here, Mood::Busy), (Mood::Busy, Mood::Away), (Mood::Away, Mood::Here)] {
            let moving = Drawing { from, mood, ..drawing(Bird::default()) };
            let steps = moving.steps();
            let still = Drawing { from: mood, ..moving }.steps();
            assert!(steps.len() > 10 && still.len() == 1);
            assert!(steps.last().unwrap().0 == still[0].0);
            assert!(steps.windows(2).all(|pair| pair[0].0 != pair[1].0), "each step shows something else");
        }
        assert!(settling(0.).abs() < 1e-3 && (settling(1.) - 1.).abs() < 1e-3);
        assert!(sleeping(0xFFFFFF).len() > 20);
    }

    #[test]
    fn colours_mix_and_a_photo_stays_in_its_place() {
        assert_eq!((darker(0x5544BB, 0.), darker(0x5544BB, 1.)), (0x5544BB, 0x140818));
        assert_eq!(paler(0x000000, 1.), 0xFFF6E2);
        assert_eq!(photo_at(Mood::Here, true), [10., 10.5, 44., 44.]);
        assert_eq!(photo_at(Mood::Away, false), photo_at(Mood::Here, true));
        let [x, y, w, h] = photo_at(Mood::Away, true);
        assert!((x + w / 2. - 32.).abs() < 1e-3 && y > 18. && w > h);
    }
}
