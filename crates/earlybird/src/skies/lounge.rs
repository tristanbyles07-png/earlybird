//! The page of the voice channel we are in, and the only one where a screen is shown: the screen we watch, or everybody
//! on a wire over the land, and below that all there is to do in a call.

use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::frame::{EDGE, ROUND, TOP};
use super::sky::{self, Scenery};
use super::wire::{PLATE, Seat, Wire, wire};
use super::{GOLD, Kind, button, call, view_of};
use crate::app::Earlybird;
use crate::voice::{Person, occupants};

pub const GAP: f32 = 12.;
/// The largest and the smallest a bird gets, and how much room is between two of them.
const LARGE: f32 = 138.;
const SMALL: f32 = 58.;
const BETWEEN: f32 = 44.;
/// More wires than this do not help.
const WIRES: usize = 4;
/// Those on these wires are numbered from here on.
const IN_LOUNGE: usize = 30_000;

/// How many go on each wire, and how large they are, so that all of them fit and are as large as can be.
fn hang(people: usize, wide: f32, high: f32) -> (usize, f32) {
    let fits = |wires: usize| {
        let on_one = people.div_ceil(wires).max(1);
        let across = (wide - 48.) / on_one as f32;
        // Half as much room between them as they are wide, up to the most.
        let by_width = (across / 1.32).max(across - BETWEEN);
        let by_height = (high / wires as f32 - PLATE - 26.) / 1.24;
        (on_one, by_width.min(by_height).clamp(SMALL, LARGE))
    };
    let best = (1..=WIRES.min(people.max(1))).map(fits);
    // The fewest wires, unless more of them have the birds larger.
    best.reduce(|one, more| if more.1 > one.1 + 4. { more } else { one }).unwrap_or((1, LARGE))
}

/// The page, `wide` pixels of it. `stage`: the screen we watch. `beside`: the conversation, if that is to stay.
pub fn page(
    app: &Earlybird,
    stage: Option<AnyElement>,
    beside: Option<AnyElement>,
    wide: f32,
    cx: &mut Context<Earlybird>,
) -> Div {
    let bar = call::high(app);
    let high = app.room.height.as_f32() - TOP - EDGE - GAP - bar;
    let land_wide = if beside.is_some() { wide - super::frame::BESIDE - GAP } else { wide };
    let bubble = || div().relative().h_full().flex().rounded(px(ROUND)).overflow_hidden();
    let above = bubble().flex_1().min_w_0().child(match stage {
        Some(stage) => stage,
        None => land(app, land_wide, high, cx),
    });
    let beside = beside.map(|chat| bubble().flex_none().w(px(super::frame::BESIDE)).child(chat));
    div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .gap(px(GAP))
        .child(div().flex_1().min_h_0().flex().gap(px(GAP)).child(above).children(beside))
        .child(div().flex_none().h(px(bar)).child(app.parts.call(cx)))
}

/// Everybody on a wire over the land of the server.
fn land(app: &Earlybird, wide: f32, high: f32, cx: &mut Context<Earlybird>) -> AnyElement {
    let Some(spot) = app.client.voice() else { return div().into_any_element() };
    let view = view_of(app, &spot.server);
    let sky = app.parts.skies.show(("lounge", 0), Scenery::Open(view, sky::WIRE), cx);
    let people: Vec<Person> =
        occupants(app, spot.server, &[(spot.channel, String::new())]).into_iter().flatten().collect();
    let me = app.client.node().me();
    let watching = app.watching().map(|watching| watching.from);
    let showing = people.iter().filter(|one| one.sharing && one.who.key != me && Some(one.who.key) != watching);
    let showing: Vec<_> = showing.take(3).map(|one| (one.who.key, one.who.name.clone())).collect();
    let alone = people.len() == 1 && app.client.visiting().is_none();

    let (on_one, size) = hang(people.len(), wide, high - if showing.is_empty() { 0. } else { 60. });
    let mut left: Vec<Seat> = people.into_iter().map(Seat::in_voice).collect();
    let mut wires = Vec::new();
    while !left.is_empty() {
        let rest = left.split_off(on_one.min(left.len()));
        let hang = Wire {
            size,
            step: size + BETWEEN.min(size * 0.4),
            sag: if left.len() > 1 { 14. } else { 8. },
            wide,
            start: None,
            names: true,
            ink: white(),
            sun: view.colours().sun,
            gold: rgb(GOLD).into(),
            plates: false,
        };
        let from = IN_LOUNGE + wires.len() * 1000;
        wires.push(wire(app, hang.with_plates(), std::mem::replace(&mut left, rest), from, cx));
    }
    let shown = showing.into_iter().enumerate().map(|(n, (key, name))| {
        div()
            .h(px(56.))
            .pl(px(20.))
            .pr(px(7.))
            .flex()
            .items_center()
            .gap(px(14.))
            .rounded(px(20.))
            .bg(rgba(0x120C26C7))
            .text_size(px(16.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(Icon::new(IconName::ScreenShare).size(px(20.)).text_color(rgb(GOLD)))
            .child(div().max_w(px(260.)).truncate().child(format!("{name} is showing their screen")))
            .child(
                button(("watch", n), Kind::Main, cx)
                    .h(px(42.))
                    .label("Watch")
                    .accessibility_label(format!("Watch {name}'s screen"))
                    .on_click(cx.listener(move |app, _, window, cx| app.watch_screen(key, window, cx))),
            )
    });
    // Below everybody: notices come in at the top, and would lie over what there is to click.
    let shows = shown.len() > 0;
    let shown =
        div().absolute().bottom(px(18.)).w_full().flex().flex_wrap().justify_center().gap(px(10.)).children(shown);
    let quiet = alone.then(|| {
        let line = div().absolute().bottom(px(26.)).w_full().text_center().text_size(px(15.));
        line.child("Nobody else is here yet. They see that you are.")
    });
    div()
        .id("lounge")
        .aria_label("Everybody in the call")
        .test_support()
        .relative()
        .size_full()
        .text_color(white())
        .child(sky)
        .child(
            div()
                .relative()
                .size_full()
                .flex()
                .flex_col()
                .justify_center()
                .pt(px(10.))
                .when(shows, |this| this.pb(px(66.)))
                .children(wires),
        )
        .children(quiet)
        .child(shown)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{LARGE, SMALL, hang};

    #[test]
    fn everybody_has_room_however_many_they_are() {
        assert_eq!(hang(3, 980., 600.), (3, LARGE));
        for (wide, high) in [(980., 600.), (600., 380.), (1620., 860.)] {
            let mut before = f32::MAX;
            for people in 1..=24 {
                let (on_one, size) = hang(people, wide, high);
                let wires = people.div_ceil(on_one) as f32;
                assert!((SMALL..=LARGE).contains(&size));
                assert!(size <= before + 24., "{people} on {wide} are larger than fewer were");
                assert!(size == SMALL || on_one as f32 * size <= wide, "{people} do not fit across {wide}");
                assert!(size == SMALL || wires * size * 1.24 <= high, "{people} do not fit into {high}");
                before = size;
            }
        }
    }
}
