//! Draws the views: a sky of three colours that run into each other the way the eye sees them, a sun, and the land.

use gpui_kit::prelude::*;
use gpui_kit::*;

use super::view::{HIGH, Scene, Stroke, View, WIDE};

/// How many pieces a sky is put together from. Each runs from one colour to the next, so no edge shows.
const PIECES: usize = 12;
const LAMP: u32 = 0xFFD27A;
/// How high the land behind a conversation is.
const BEHIND: f32 = 200.;

/// A colour as the eye sees it: how light, and two ways to lean.
type Seen = [f32; 3];

fn seen(colour: u32) -> Seen {
    let Rgba { r, g, b, .. } = rgb(colour);
    let [r, g, b] = [r, g, b].map(|c| if c <= 0.040_45 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) });
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

fn shown(at: Seen) -> Rgba {
    let l = (at[0] + 0.396_337_78 * at[1] + 0.215_803_76 * at[2]).powi(3);
    let m = (at[0] - 0.105_561_346 * at[1] - 0.063_854_17 * at[2]).powi(3);
    let s = (at[0] - 0.089_484_18 * at[1] - 1.291_485_5 * at[2]).powi(3);
    let [r, g, b] = [
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
        -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    ]
    .map(|c| if c <= 0.003_130_8 { 12.92 * c } else { 1.055 * c.powf(1. / 2.4) - 0.055 }.clamp(0., 1.));
    Rgba { r, g, b, a: 1. }
}

/// Colours that run into each other along one smooth curve. Each stop is where, and which.
pub struct Blend {
    stops: Vec<(f32, Seen)>,
    /// How steeply each part of the colour changes at each stop.
    lean: Vec<Seen>,
}

impl Blend {
    pub fn new(stops: &[(f32, u32)]) -> Self {
        let stops: Vec<(f32, Seen)> = stops.iter().map(|(at, colour)| (*at, seen(*colour))).collect();
        let last = stops.len() - 1;
        let steep = |n: usize, part: usize| (stops[n + 1].1[part] - stops[n].1[part]) / (stops[n + 1].0 - stops[n].0);
        let lean = |n: usize| {
            [0, 1, 2].map(|part| match n {
                0 => steep(0, part),
                n if n == last => steep(last - 1, part),
                n => {
                    let (before, after) = (steep(n - 1, part), steep(n, part));
                    // Never beyond the stops themselves.
                    if before * after <= 0. { 0. } else { 2. * before * after / (before + after) }
                }
            })
        };
        let lean = (0..stops.len()).map(lean).collect();
        Self { stops, lean }
    }

    pub fn at(&self, at: f32) -> Rgba {
        let last = self.stops.len() - 2;
        let n = (0..last).find(|n| at <= self.stops[n + 1].0).unwrap_or(last);
        let ((from, one), (to, other)) = (self.stops[n], self.stops[n + 1]);
        let wide = to - from;
        let u = ((at - from) / wide).clamp(0., 1.);
        let left = 1. - u;
        shown([0, 1, 2].map(|part| {
            (1. + 2. * u) * left * left * one[part]
                + u * left * left * wide * self.lean[n][part]
                + u * u * (3. - 2. * u) * other[part]
                + u * u * (u - 1.) * wide * self.lean[n + 1][part]
        }))
    }
}

/// Some pixels, but never more than a part of how high the whole is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Most(pub f32, pub f32);

impl Most {
    fn of(self, high: f32) -> f32 {
        self.0.min(self.1 * high)
    }
}

/// How much of a view is shown, and what of it is where.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crop {
    /// How high the land begins. The sky gets to its lowest colour there.
    pub land: Most,
    /// How far down the sky its first colours are.
    pub sky: [f32; 2],
    /// How high the landscape is at least, and how much plain ground is below it.
    pub tall: Most,
    pub ground: f32,
    /// The sun: how far from the left, how high, and how wide.
    pub sun: (f32, Most, f32),
}

const ALL: f32 = 1.;

/// A server on the home screen.
pub const PANEL: Crop = Crop {
    land: Most(226., 0.325),
    sky: [0.34, 0.74],
    tall: Most(240., 0.345),
    ground: 128.,
    sun: (0.6, Most(262., 0.376), 92.),
};
/// Such a one with much written on it, and little room.
pub const LOW: Crop = Crop {
    land: Most(90., 0.2),
    sky: [0.4, 0.8],
    tall: Most(110., 0.25),
    ground: 60.,
    sun: (0.68, Most(120., 0.26), 52.),
};
/// On top of the drop-down.
pub const TOP: Crop =
    Crop { land: Most(50., ALL), sky: [0.46, 0.8], tall: Most(104., ALL), ground: 0., sun: (0.7, Most(62., ALL), 58.) };
/// One of several, to choose from.
pub const CARD: Crop =
    Crop { land: Most(88., ALL), sky: [0.3, 0.7], tall: Most(92., ALL), ground: 38., sun: (0.64, Most(82., ALL), 40.) };
/// Where one can go from the drop-down.
pub const TILE: Crop = Crop {
    land: Most(26., ALL),
    sky: [0.64, 0.87],
    tall: Most(50., ALL),
    ground: 0.,
    sun: (0.58, Most(30., ALL), 26.),
};
/// An event, or a server that is about to be made or joined.
pub const LARGE: Crop = Crop {
    land: Most(172., 0.5),
    sky: [0.44, 0.78],
    tall: Most(150., 0.5),
    ground: 66.,
    sun: (0.7, Most(150., 0.45), 72.),
};
/// One of several to choose from, in little.
pub const THUMB: Crop =
    Crop { land: Most(22., ALL), sky: [0.4, 0.78], tall: Most(32., ALL), ground: 6., sun: (0.62, Most(22., ALL), 18.) };
/// On top of a server that is only looked at.
pub const LOOK: Crop = Crop {
    land: Most(64., ALL),
    sky: [0.4, 0.72],
    tall: Most(70., ALL),
    ground: 14.,
    sun: (0.74, Most(70., ALL), 50.),
};
/// Behind the bird that somebody makes.
pub const STAND: Crop = Crop {
    land: Most(190., 0.42),
    sky: [0.4, 0.76],
    tall: Most(170., 0.42),
    ground: 84.,
    sun: (0.74, Most(180., 0.45), 64.),
};
/// Behind everybody in a voice channel.
pub const WIRE: Crop = Crop {
    land: Most(210., 0.36),
    sky: [0.36, 0.74],
    tall: Most(210., 0.38),
    ground: 96.,
    sun: (0.78, Most(230., 0.42), 88.),
};
/// The whole window, before there is anything else in it.
pub const FIRST: Crop = Crop {
    land: Most(f32::MAX, 0.24),
    sky: [0.34, 0.74],
    tall: Most(240., 0.34),
    ground: 0.,
    sun: (0.76, Most(f32::MAX, 0.17), 120.),
};

/// Where a piece ends, on a whole pixel: between two that end in the middle of one, a line would show.
fn whole(at: Pixels, window: &Window) -> Pixels {
    let scale = window.scale_factor();
    px((at.as_f32() * scale).round() / scale)
}

/// Paints colours from top to bottom, or from left to right. Each is given with where it is.
fn paint_run(bounds: Bounds<Pixels>, colours: &[(f32, Rgba)], across: bool, window: &mut Window) {
    for pair in colours.windows(2) {
        let [(from, one), (to, other)] = [pair[0], pair[1]];
        let origin = bounds.origin;
        let place = if across {
            let [left, right] = [from, to].map(|at| whole(origin.x + bounds.size.width * at, window));
            Bounds::from_corners(point(left, origin.y), point(right, bounds.bottom()))
        } else {
            let [top, bottom] = [from, to].map(|at| whole(origin.y + bounds.size.height * at, window));
            Bounds::from_corners(point(origin.x, top), point(bounds.right(), bottom))
        };
        if place.size.width <= px(0.) || place.size.height <= px(0.) {
            continue;
        }
        let run =
            linear_gradient(if across { 90. } else { 180. }, linear_color_stop(one, 0.), linear_color_stop(other, 1.));
        window.paint_quad(fill(place, run));
    }
}

fn pieces(blend: &Blend, to: f32) -> Vec<(f32, Rgba)> {
    (0..=PIECES).map(|n| n as f32 / PIECES as f32).map(|at| (at * to, blend.at(at))).collect()
}

/// Paints one part of the land, as wide as `bounds`, standing on `floor`.
fn paint_land(strokes: &[Stroke], colour: Rgba, bounds: Bounds<Pixels>, tall: f32, floor: Pixels, window: &mut Window) {
    if strokes.is_empty() || colour.a <= 0. {
        return;
    }
    let wide = bounds.size.width.as_f32();
    let scale = (wide / WIDE).max(tall / HIGH);
    let middle = bounds.origin.x + px(wide / 2.);
    let to = |x: f32, y: f32| point(middle + px((x - WIDE / 2.) * scale), floor - px((HIGH - y) * scale));
    // Where two of its shapes lie over each other, both are filled.
    let filled = FillOptions { fill_rule: FillRule::NonZero };
    let mut path = PathBuilder::fill().with_style(PathStyle::Fill(filled));
    for stroke in strokes {
        match *stroke {
            Stroke::Move(x, y) => path.move_to(to(x, y)),
            Stroke::Line(x, y) => path.line_to(to(x, y)),
            Stroke::Curve([a, b, c, d, x, y]) => path.cubic_bezier_to(to(x, y), to(a, b), to(c, d)),
            Stroke::Close => path.close(),
        }
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, colour);
    }
}

/// The colours of a view from top to bottom, `high` pixels of it.
fn colours_down(view: View, crop: &Crop, high: f32) -> Vec<(f32, Rgba)> {
    let Scene { sky: [top, middle, low], near, .. } = view.colours().open;
    let ground = crop.land.of(high);
    let soft = shown_number(Blend::new(&[(0., top), (1., middle)]).at(0.2));
    let blend = Blend::new(&[(0., top), (crop.sky[0], soft), (crop.sky[1], middle), (1., low)]);
    let mut run = pieces(&blend, (high - ground) / high);
    run.push((1. - ground * 0.62 / high, rgb(low)));
    run.push((1. - ground * 0.5 / high, rgb(near)));
    run.push((1., rgb(near)));
    run
}

/// How far a view has become the quiet one behind a conversation, by night or by day.
#[derive(Clone, Copy)]
struct Settled {
    part: f32,
    night: bool,
}

fn mix(one: Rgba, other: Rgba, part: f32) -> Rgba {
    let of = |one: f32, other: f32| one + (other - one) * part;
    Rgba { r: of(one.r, other.r), g: of(one.g, other.g), b: of(one.b, other.b), a: of(one.a, other.a) }
}

fn paint_view(view: View, crop: &Crop, up: f32, settled: Settled, bounds: Bounds<Pixels>, window: &mut Window) {
    let (colours, land, behind) = (view.colours(), view.land(), view.behind(settled.night));
    let part = settled.part;
    let high = bounds.size.height.as_f32();
    if high < 1. {
        return;
    }
    let mut run = colours_down(view, crop, high);
    if part > 0. {
        let quiet = quiet(behind);
        run.iter_mut().for_each(|(at, colour)| *colour = mix(*colour, quiet.at(*at), part));
    }
    paint_run(bounds, &run, false, window);
    // What the quiet one does not have fades.
    let fading = |colour: u32| Rgba { a: 1. - part, ..rgb(colour) };
    let [far, near] = [(colours.open.far, behind.far), (colours.open.near, behind.near)]
        .map(|(one, other)| mix(rgb(one), rgb(other), part));

    let (left, lift, wide) = crop.sun;
    // It rises from behind the land.
    let bottom = bounds.bottom() - px(lift.of(high) - (1. - up) * 90.);
    let sun =
        Bounds::new(point(bounds.origin.x + bounds.size.width * left, bottom - px(wide)), size(px(wide), px(wide)));
    window.paint_quad(fill(sun, fading(colours.sun)).corner_radii(px(wide / 2.)));

    let ground = crop.ground * (1. - part);
    let tall = crop.tall.of(high) * (1. - part) + BEHIND * part;
    let floor = bounds.bottom() - px(ground);
    paint_land(&land.far, far, bounds, tall, floor, window);
    paint_land(&land.lit, fading(colours.lit), bounds, tall, floor, window);
    paint_land(&land.near, near, bounds, tall, floor, window);
    paint_land(&land.lamps, fading(LAMP), bounds, tall, floor, window);
    if ground > 0. {
        let below = Bounds::from_corners(point(bounds.origin.x, whole(floor, window) - px(1.)), bounds.bottom_right());
        window.paint_quad(fill(below, near));
    }
}

/// A view as a drawing in a file (SVG), for what is not on this screen: others get it as a picture.
pub fn written(view: View, crop: Crop, wide: f32, high: f32) -> String {
    let (colours, land) = (view.colours(), view.land());
    let Scene { far, near, .. } = colours.open;
    let stop = |(at, colour): (f32, Rgba)| format!("<stop offset='{at}' stop-color='#{:06x}'/>", shown_number(colour));
    let stops: String = colours_down(view, &crop, high).into_iter().map(stop).collect();
    let (left, lift, size) = crop.sun;
    let (x, y) = (wide * left + size / 2., high - lift.of(high) - size / 2.);
    let floor = high - crop.ground;
    let scale = (wide / WIDE).max(crop.tall.of(high) / HIGH);
    let part = |strokes: &[Stroke], colour: u32| {
        let line = |stroke: &Stroke| match *stroke {
            Stroke::Move(x, y) => format!("M{x} {y}"),
            Stroke::Line(x, y) => format!("L{x} {y}"),
            Stroke::Curve([a, b, c, d, x, y]) => format!("C{a} {b} {c} {d} {x} {y}"),
            Stroke::Close => "Z".to_owned(),
        };
        let line: String = strokes.iter().map(line).collect();
        format!("<path fill='#{colour:06x}' d='{line}'/>")
    };
    let parts = [(&land.far, far), (&land.lit, colours.lit), (&land.near, near), (&land.lamps, LAMP)];
    let parts: String = parts.map(|(strokes, colour)| part(strokes, colour)).concat();
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 {wide} {high}'>\
         <linearGradient id='sky' x1='0' y1='0' x2='0' y2='1'>{stops}</linearGradient>\
         <rect width='{wide}' height='{high}' fill='url(#sky)'/>\
         <circle cx='{x}' cy='{y}' r='{}' fill='#{:06x}'/>\
         <g transform='translate({} {floor}) scale({scale}) translate({} -{HIGH})'>{parts}</g>\
         <rect y='{floor}' width='{wide}' height='{}' fill='#{near:06x}'/></svg>",
        size / 2.,
        colours.sun,
        wide / 2.,
        -WIDE / 2.,
        crop.ground,
    )
}

fn shown_number(colour: Rgba) -> u32 {
    let [r, g, b] = [colour.r, colour.g, colour.b].map(|part| (part * 255.).round() as u32);
    r << 16 | g << 8 | b
}

/// A view as it is, filling what it is in. `up`: how far the sun has risen, from 0 to 1.
pub fn open(view: View, crop: Crop, up: f32) -> impl IntoElement {
    at_large(view, crop, up, Settled { part: 0., night: true })
}

/// A view on its way to being the quiet one behind a conversation: `part` of it, from 0 to 1.
pub fn settling(view: View, crop: Crop, part: f32, night: bool) -> impl IntoElement {
    at_large(view, crop, 1., Settled { part, night })
}

fn at_large(view: View, crop: Crop, up: f32, settled: Settled) -> impl IntoElement {
    let paint = move |bounds: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        let mask = Some(ContentMask { bounds });
        window.with_content_mask(mask, |window| paint_view(view, &crop, up, settled, bounds, window));
    };
    canvas(|_, _, _| (), paint).absolute().inset_0()
}

/// The colours behind a conversation, from top to bottom.
pub fn quiet(scene: &Scene) -> Blend {
    Blend::new(&[(0., scene.sky[0]), (0.52, scene.sky[1]), (1., scene.sky[2])])
}

/// A view behind a conversation, filling what it is in.
pub fn behind(view: View, night: bool) -> impl IntoElement {
    let paint = move |bounds: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        let (scene, land) = (view.behind(night), view.land());
        paint_run(bounds, &pieces(&quiet(scene), 1.), false, window);
        for (part, colour) in [(&land.far, scene.far), (&land.near, scene.near)] {
            paint_land(part, rgb(colour), bounds, BEHIND, bounds.bottom(), window);
        }
    };
    canvas(|_, _, _| (), paint).absolute().inset_0()
}

/// The colours of a view from left to right, for the call at the bottom.
pub fn band(view: View) -> impl IntoElement {
    let paint = move |bounds: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        let [left, middle, right] = view.colours().night.sky;
        let blend = Blend::new(&[(0., left), (0.48, middle), (1., right)]);
        paint_run(bounds, &pieces(&blend, 1.), true, window);
    };
    canvas(|_, _, _| (), paint).absolute().inset_0()
}

/// What a sky on the screen shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scenery {
    /// The view itself.
    Open(View, Crop),
    /// Quieter, behind a conversation, by night or by day.
    Behind(View, bool),
    /// Its colours from left to right.
    Band(View),
}

/// A sky that is kept as it was drawn: see `Skies`.
pub struct Sky(pub Scenery);

impl Render for Sky {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        crate::part::drew("a view");
        let sky = div().size_full().relative();
        match self.0 {
            Scenery::Open(view, crop) => sky.child(open(view, crop, 1.)),
            Scenery::Behind(view, night) => sky.child(behind(view, night)),
            Scenery::Band(view) => sky.child(band(view)),
        }
    }
}

/// Behind what we said ourselves.
pub fn ours(view: View) -> Background {
    let [_, one, other] = view.colours().night.sky;
    linear_gradient(100., linear_color_stop(rgb(one), 0.), linear_color_stop(rgb(other), 1.))
        .color_space(ColorSpace::Oklab)
}

#[cfg(test)]
mod tests {
    use super::{Blend, LOOK, shown_number, written};
    use crate::skies::view::View;

    #[test]
    fn a_view_can_be_written_down() {
        for view in View::ALL {
            let drawing = written(view, LOOK, 340., 120.);
            assert!(drawing.starts_with("<svg") && drawing.ends_with("</svg>"), "{}", view.name());
            assert!(drawing.contains(&format!("#{:06x}", view.colours().sun)), "{} has no sun", view.name());
            assert!(!drawing.contains("NaN") && !drawing.contains("inf"), "{}", view.name());
        }
    }

    #[test]
    fn colours_run_through_their_stops() {
        let stops = [(0., 0x1F346C), (0.52, 0x7D6DAE), (1., 0xFFAA7A)];
        let blend = Blend::new(&stops);
        for (at, colour) in stops {
            let shown = shown_number(blend.at(at));
            for part in [16, 8, 0] {
                let [one, other] = [shown, colour].map(|c| (c >> part & 0xFF) as i32);
                assert!((one - other).abs() <= 1, "{shown:06X} instead of {colour:06X}");
            }
        }
    }
}
