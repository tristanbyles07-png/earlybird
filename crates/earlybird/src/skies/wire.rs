//! People on a wire: whoever is in a voice channel, in the call at the bottom, or here at all.

use earlybird_core::ServerId;
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::moves;
use crate::app::Earlybird;
use crate::birds::Shown;
use crate::birds::drawing::{BOX, WIRE};
use crate::design::style;
use crate::ease::Reachable;
use crate::model::Who;
use crate::voice::Person;
use crate::{menus, profile};

/// How much room there is beside a bird.
const BESIDE: f32 = 3.;
/// How far they stay away from the ends of the wire, so that nothing is cut off: a tail and a sign reach further.
const MARGIN: f32 = 8.;
/// How much room the names below a wire take, and that with what everybody does as well.
const NAMES: f32 = 22.;
/// How much room is between two faces.
const FACES: f32 = 8.;
pub const PLATE: f32 = 64.;

/// How a wire hangs. All of it in pixels.
#[derive(Clone, Copy)]
pub struct Wire {
    /// How wide a bird is, and how far it is from one to the next while there is room.
    pub size: f32,
    pub step: f32,
    /// How far the middle hangs down.
    pub sag: f32,
    pub wide: f32,
    /// Where the first one sits. Nothing: they sit around the middle.
    pub start: Option<f32>,
    pub names: bool,
    pub ink: Hsla,
    /// The sun that shines on whoever sits here.
    pub sun: u32,
    /// The sign of whoever is talking.
    pub gold: Hsla,
    /// Whether what everybody does is below their name, on something dark. See `with_plates`.
    pub plates: bool,
}

/// One place on a wire.
pub struct Seat {
    pub who: Who,
    /// The server that they sit here for.
    pub server: Option<ServerId>,
    pub label: String,
    /// What they do, in a word or two.
    pub doing: &'static str,
    pub talking: bool,
    pub signs: Vec<IconName>,
    /// If they have only just come: which arrival this is.
    pub landed: Option<usize>,
}

impl Seat {
    pub fn in_voice(person: Person) -> Self {
        let signs = [
            (person.sharing, IconName::ScreenShare),
            (person.deafened, IconName::HeadphoneOff),
            (person.muted && !person.deafened, IconName::MicOff),
        ];
        Self {
            label: person.label(),
            doing: person.doing(),
            talking: person.speaking,
            signs: signs.into_iter().filter(|(on, _)| *on).map(|(_, sign)| sign).collect(),
            landed: person.landed,
            who: person.who,
            server: Some(person.server),
        }
    }

    pub fn here(who: Who, server: Option<ServerId>) -> Self {
        let label = format!("{} is here", who.name);
        Self { label, doing: "Here", talking: false, signs: Vec::new(), landed: None, who, server }
    }
}

impl Wire {
    fn seat(&self) -> f32 {
        self.size + 2. * BESIDE
    }

    /// How high the ends of the wire are, from the top. A tall hat reaches above that.
    fn ends(&self) -> f32 {
        (self.size * 1.2).round() + 5.
    }

    fn hangs(&self, x: f32) -> f32 {
        let part = (x / self.wide).clamp(0., 1.);
        self.ends() + 4. * self.sag * part * (1. - part)
    }

    pub fn high(&self) -> f32 {
        let below = match (self.names, self.plates) {
            (false, _) => 0.,
            (true, false) => NAMES,
            (true, true) => PLATE + 8.,
        };
        self.ends() + self.sag + 4. + below
    }

    /// The same wire, with what everybody does below their name.
    pub fn with_plates(self) -> Self {
        Self { plates: true, ..self }
    }

    /// Where the middle of each seat is, for this many people. If they do not all fit, there are fewer seats, and the
    /// last one is for the number of those left.
    pub fn seats(&self, people: usize) -> Vec<f32> {
        let start = self.start.unwrap_or(0.);
        let margin = if self.start.is_some() { MARGIN } else { 2. * MARGIN };
        let room = (self.wide - start - self.seat() - margin).max(0.);
        let most = 1 + (room / (self.size * 0.5)) as usize;
        let count = people.min(most);
        let step = self.step.min(room / count.saturating_sub(1).max(1) as f32);
        let first = match self.start {
            Some(start) => start + self.seat() / 2.,
            None => self.wide / 2. - (count.saturating_sub(1)) as f32 / 2. * step,
        };
        (0..count).map(|n| first + n as f32 * step).collect()
    }
}

/// A wire with nobody on it, as wide and high as what it goes into. Its ends are `sag` above its middle.
pub fn strand(sag: f32, ink: Hsla) -> impl IntoElement {
    let line = move |bounds: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        let wide = bounds.size.width;
        let mut path = PathBuilder::stroke(px(2.5));
        path.move_to(bounds.origin);
        path.curve_to(bounds.origin + point(wide, px(0.)), bounds.origin + point(wide / 2., px(2. * sag)));
        if let Ok(path) = path.build() {
            window.paint_path(path, ink);
        }
    };
    canvas(|_, _, _| (), line).size_full()
}

/// The wire with everybody on it. `from`: what tells their ids apart from those on other wires.
pub fn wire(app: &Earlybird, hang: Wire, people: Vec<Seat>, from: usize, cx: &mut Context<Earlybird>) -> Div {
    let gold = hang.gold;
    let (size, seat) = (hang.size, hang.seat());
    let seats = hang.seats(people.len());
    let left_out = people.len() - seats.len();
    let step = if seats.len() > 1 { seats[1] - seats[0] } else { hang.step };
    let named = hang.names && step >= seat;
    let line = move |bounds: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        let at = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
        let mut path = PathBuilder::stroke(px(2.5));
        path.move_to(at(0., hang.ends()));
        path.curve_to(at(hang.wide, hang.ends()), at(hang.wide / 2., hang.ends() + 2. * hang.sag));
        if let Ok(path) = path.build() {
            window.paint_path(path, hang.ink);
        }
    };
    let wire = div().relative().flex_none().w(px(hang.wide)).h(px(hang.high()));
    let mut wire = wire.child(canvas(|_, _, _| (), line).absolute().inset_0());
    let last = seats.len();
    for (n, (x, one)) in seats.into_iter().zip(people).enumerate() {
        let y = hang.hangs(x);
        // Its toes go around the wire.
        let high = size * WIRE / BOX;
        let top = y - high;
        let outer = div().absolute().left(px(x - size / 2.)).top(px(top)).w(px(size)).h(px(high));
        // The last seat, if there are more people than fit.
        if left_out > 0 && n + 1 == last {
            let more = div().absolute().bottom_0().size(px(size)).rounded_full().flex().items_center().justify_center();
            let more = more.bg(rgb(0x2D2D48)).text_color(white()).text_size(px(size * 0.32));
            wire = wire.child(outer.child(more.font_weight(FontWeight::BOLD).child(format!("+{}", left_out + 1))));
            break;
        }
        let (name, doing) = (one.who.name.clone(), one.doing);
        let signs = signs(&one, gold, size).bottom(px(size * 0.1)).right(px(-3.));
        let landed = one.landed;
        let shown = Shown { size, whole: true, over: true, moving: one.talking, ink: hang.ink, sun: Some(hang.sun) };
        // A photo that moves does so while they speak.
        let bird = div().relative().size_full().child(app.bird(&one.who, shown, cx)).child(signs);
        let bird = match landed {
            Some(number) => moves::landing(bird, number),
            None => bird.into_any_element(),
        };
        let seat = someone(&one, from + n, cx).test_support().size_full().child(bird);
        wire = wire.child(outer.child(menus::on_person(seat, one.server, one.who.key, cx)));
        if hang.plates {
            // Below the feet, wherever the wire hangs there.
            let wide = (step - 8.).clamp(size, 170.);
            let line = |text: SharedString, size: f32| div().w_full().truncate().text_size(px(size)).child(text);
            let plate = div()
                .absolute()
                .left(px(x - wide / 2.))
                .top(px(y + size * 0.09 + 6.))
                .w(px(wide))
                .px(px(8.))
                .py(px(6.))
                .rounded(px(16.))
                .bg(rgba(0x120C269E))
                .text_center()
                .text_color(hang.ink)
                .child(line(name, 15.).line_height(px(20.)).font_weight(FontWeight::BOLD))
                .child(line(doing.into(), 13.).line_height(px(17.)));
            wire = wire.child(plate);
        } else if named {
            wire = wire.child(
                div()
                    .absolute()
                    .left(px(x - step / 2.))
                    .top(px(y + 7.))
                    .w(px(step))
                    .px(px(1.))
                    .text_center()
                    .truncate()
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(hang.ink)
                    .child(name),
            );
        }
    }
    wire
}

/// Somebody to click on, for all there is to know and to set about them.
fn someone(one: &Seat, number: usize, cx: &mut Context<Earlybird>) -> Stateful<Div> {
    let (key, server, tip) = (one.who.key, one.server, one.who.name.clone());
    div()
        .relative()
        .id(("voice-person", number))
        .aria_label(one.label.clone())
        .cursor_pointer()
        .reachable(cx)
        .hover(|s| s.opacity(0.9))
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .on_click(cx.listener(move |app, _, window, cx| {
            // What they are in may be something to click as well.
            cx.stop_propagation();
            profile::show(app, key, server, window, cx);
        }))
}

/// Small pictures of whether somebody talks and what they have on or off, for beside a bird this large.
fn signs(one: &Seat, gold: Hsla, size: f32) -> Div {
    let mark = (size * 0.4).clamp(16., 20.);
    let talks = one.talking.then_some((IconName::AudioLines, gold));
    let signs = talks.into_iter().chain(one.signs.iter().map(|sign| (*sign, white())));
    div().absolute().flex().gap(px(1.)).children(signs.map(|(sign, ink)| {
        div()
            .size(px(mark))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgb(0x17172F))
            .child(Icon::new(sign).size(px(mark * 0.62)).text_color(ink))
    }))
}

/// Only their faces, one after another, in `wide` pixels. The last one is for the number of those who do not fit.
pub fn faces(
    app: &Earlybird,
    size: f32,
    wide: f32,
    ink: Hsla,
    people: Vec<Seat>,
    from: usize,
    cx: &mut Context<Earlybird>,
) -> Div {
    let gold = style(cx).talking;
    let most = ((wide + FACES) / (size + FACES)).max(1.) as usize;
    let fit = if people.len() > most { most - 1 } else { people.len() };
    let left_out = people.len() - fit;
    let mut row = div().flex().items_center().gap(px(FACES));
    for (n, one) in people.into_iter().take(fit).enumerate() {
        row = row.child(menus::on_person(
            someone(&one, from + n, cx)
                .test_support()
                .flex_none()
                .size(px(size))
                .child(profile::face(app, &one.who, size, one.talking, cx))
                .child(signs(&one, gold, size).bottom(px(-3.)).right(px(-4.))),
            one.server,
            one.who.key,
            cx,
        ));
    }
    let more = (left_out > 0).then(|| {
        let more = div().flex_none().size(px(size)).rounded_full().flex().items_center().justify_center();
        more.bg(ink.opacity(0.16))
            .text_color(ink)
            .text_size(px(13.))
            .font_weight(FontWeight::BOLD)
            .child(format!("+{left_out}"))
    });
    row.children(more)
}

/// Names as one says them: "Bo and Cleo", "Bo, Cleo and 2 more".
pub fn named(names: &[SharedString]) -> String {
    match names {
        [] => String::new(),
        [one] => one.to_string(),
        [one, other] => format!("{one} and {other}"),
        [one, other, third] => format!("{one}, {other} and {third}"),
        [one, other, rest @ ..] => format!("{one}, {other} and {} more", rest.len()),
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::white;

    use super::Wire;

    #[test]
    fn everybody_fits_on_the_wire() {
        for (wide, start) in [(240., Some(0.)), (440., Some(14.)), (260., None), (408., None)] {
            let (ink, gold) = (white(), white());
            let wire = Wire {
                size: 42.,
                step: 52.,
                sag: 7.,
                wide,
                start,
                names: true,
                ink,
                sun: 0xFFFFFF,
                gold,
                plates: false,
            };
            for people in [0, 1, 2, 5, 30, 300] {
                let seats = wire.seats(people);
                assert!(seats.len() <= people && (people > 5 || seats.len() == people), "{people} on {wide}");
                assert!(seats.is_empty() == (people == 0));
                assert!(seats.windows(2).all(|pair| pair[1] - pair[0] >= 20.9), "{people} on {wide} sit on each other");
                for x in &seats {
                    assert!(*x >= 24. - 0.1 && *x <= wide - 24. + 0.1, "{people} on {wide}: one is at {x}");
                }
            }
        }
    }
}
