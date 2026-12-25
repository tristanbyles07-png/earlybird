//! People on a wire: whoever is in a voice channel, in the call at the bottom, or here at all.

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
use crate::model::Who;
use crate::profile;
use crate::voice::Person;

/// How much room there is beside a bird.
const BESIDE: f32 = 3.;
/// How much room the names below a wire take.
const NAMES: f32 = 22.;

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
}

/// One place on a wire.
pub struct Seat {
    pub who: Who,
    pub label: String,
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
            talking: person.speaking,
            signs: signs.into_iter().filter(|(on, _)| *on).map(|(_, sign)| sign).collect(),
            landed: person.landed,
            who: person.who,
        }
    }

    pub fn here(who: Who) -> Self {
        Self { label: format!("{} is here", who.name), talking: false, signs: Vec::new(), landed: None, who }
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
        self.ends() + self.sag + 4. + if self.names { NAMES } else { 0. }
    }

    /// Where the middle of each seat is, for this many people. If they do not all fit, there are fewer seats, and the
    /// last one is for the number of those left.
    pub fn seats(&self, people: usize) -> Vec<f32> {
        let start = self.start.unwrap_or(0.);
        let room = (self.wide - start - self.seat()).max(0.);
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
        let (key, name) = (one.who.key, one.who.name.clone());
        let tip = name.clone();
        let mut signs = div().absolute().bottom(px(size * 0.1)).right(px(-3.)).flex().gap(px(1.));
        let speaks = one.talking.then_some((IconName::AudioLines, gold));
        for (sign, ink) in speaks.into_iter().chain(one.signs.into_iter().map(|sign| (sign, white()))) {
            let mark = (size * 0.4).clamp(16., 20.);
            signs = signs.child(
                div()
                    .size(px(mark))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgb(0x17172F))
                    .child(Icon::new(sign).size(px(mark * 0.62)).text_color(ink)),
            );
        }
        let landed = one.landed;
        let shown = Shown { size, whole: true, moving: one.talking, ink: hang.ink, sun: Some(hang.sun) };
        let outer = outer.child(
            div()
                .size_full()
                .relative()
                .id(("voice-person", from + n))
                .aria_label(one.label)
                .test_support()
                .cursor_pointer()
                .hover(|s| s.opacity(0.9))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .on_click(cx.listener(move |app, _, window, cx| {
                    // What it hangs in may be something to click as well.
                    cx.stop_propagation();
                    let server = app.client.voice().map(|spot| spot.server).or(app.server);
                    profile::show(app, key, server, window, cx);
                }))
                // A photo that moves does so while they speak.
                .child(app.bird(&one.who, shown, cx))
                .child(signs),
        );
        wire = wire.child(match landed {
            Some(number) => moves::landing(outer, number, top),
            None => outer.into_any_element(),
        });
        if named {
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
            let wire = Wire {
                size: 42.,
                step: 52.,
                sag: 7.,
                wide,
                start,
                names: true,
                ink: white(),
                sun: 0xFFFFFF,
                gold: white(),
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
