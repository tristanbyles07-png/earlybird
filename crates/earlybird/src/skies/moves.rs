//! What moves in Skies. Only ever as the answer to something: the panel one clicks at home grows into the window, what a
//! server's name opens comes with its sun, and whoever joins a call lands on the wire. If Windows is set to show no
//! animations, all of it is where it belongs at once.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::time::{Duration, Instant};

use earlybird_core::{ChannelKind, EventId, Key, ServerId};
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::sky::{self, Crop};
use super::view::View;
use crate::app::Earlybird;
use crate::theme::palette;

/// From the click until a server is all there is to see.
const GROWS: Duration = Duration::from_millis(420);
/// By this part of it the panel fills the window. From there on it gives way to what is in it.
const GROWN: f32 = 0.45;
const OPENS: Duration = Duration::from_millis(200);
const SUNRISE: Duration = Duration::from_millis(600);
const LANDS: Duration = Duration::from_millis(420);
/// From how high up somebody comes.
const HEIGHT: f32 = 34.;
/// What happened longer ago than this is not shown any more.
const LATE: Duration = Duration::from_millis(1200);

/// A panel at home: where it is, and what is seen in it.
#[derive(Clone, Copy)]
struct Panel {
    at: Bounds<Pixels>,
    view: View,
    crop: Crop,
}

struct Growth {
    one: Panel,
    others: Vec<Panel>,
    number: usize,
    since: Instant,
}

/// The panels at home by their server, or none for our own.
type Panels = Rc<RefCell<HashMap<Option<ServerId>, Panel>>>;

#[derive(Default)]
pub struct Moves {
    panels: Panels,
    growth: Option<Growth>,
    /// Who is in each voice channel, and when they came if we were there to see it.
    rooms: HashMap<EventId, HashMap<Key, Option<(usize, Instant)>>>,
    /// So that no two movements are taken for the same one.
    count: usize,
}

impl Moves {
    pub fn forget_panels(&self) {
        self.panels.borrow_mut().clear();
    }

    /// Goes into a panel at home, to know where that is.
    pub fn panel(&self, which: Option<ServerId>, view: View, crop: Crop) -> impl IntoElement + use<> {
        let panels = self.panels.clone();
        let note = move |at: Bounds<Pixels>, _: &mut Window, _: &mut App| {
            panels.borrow_mut().insert(which, Panel { at, view, crop });
        };
        canvas(note, |_, (), _, _| ()).absolute().inset_0()
    }

    /// Lets a panel at home grow into the window.
    pub fn grow(&mut self, which: Option<ServerId>) {
        let mut panels = std::mem::take(&mut *self.panels.borrow_mut());
        self.growth = panels.remove(&which).map(|one| {
            self.count += 1;
            Growth { one, others: panels.into_values().collect(), number: self.count, since: Instant::now() }
        });
    }

    /// Something else was opened meanwhile.
    pub fn stop(&mut self) {
        self.growth = None;
    }

    /// The panel that grows, over what is in the window. A click goes through it.
    pub fn growing(&self, room: Size<Pixels>, night: bool, cx: &App) -> Option<AnyElement> {
        let growth = self.growth.as_ref().filter(|growth| growth.since.elapsed() < LATE)?;
        let (one, others, back) = (growth.one, growth.others.clone(), palette(cx).rail);
        let room = Bounds::new(Point::default(), room);
        let draw = move |over: Div, done: f32| {
            if done >= 1. {
                return over;
            }
            let grown = slowing(done / GROWN);
            let round = 28. * (1. - grown);
            // While it grows, the others are still there.
            let rest = others.iter().filter(|_| grown < 1.).map(|other| {
                let sky = sky::open(other.view, other.crop, 1.);
                card(other.at, 28.).opacity(1. - grown).child(sky)
            });
            let sky = sky::settling(one.view, one.crop, smooth(done / 0.6), night);
            over.opacity(1. - smooth((done - GROWN) / (1. - GROWN)))
                .when(grown < 1., |this| this.bg(back))
                .children(rest)
                .child(card(between(one.at, room, grown), round).child(sky))
        };
        let over = div().absolute().inset_0();
        Some(over.with_animation(("grows", growth.number), Animation::new(GROWS), draw).into_any_element())
    }

    /// Notes who is in which voice channel. In one that is new to us, everybody was there before.
    fn see(&mut self, rooms: Vec<(EventId, BTreeSet<Key>)>, now: Instant) {
        let before = std::mem::take(&mut self.rooms);
        for (room, people) in rooms {
            let known = before.get(&room);
            let mut came = |key: &Key| match known?.get(key) {
                Some(came) => *came,
                None => {
                    self.count += 1;
                    Some((self.count, now))
                }
            };
            let there = people.into_iter().map(|key| (key, came(&key))).collect();
            self.rooms.insert(room, there);
        }
    }

    /// Whether somebody has only just come to a voice channel. The number tells one arrival from another.
    pub fn landed(&self, room: &EventId, key: &Key, now: Instant) -> Option<usize> {
        let (number, at) = (*self.rooms.get(room)?.get(key)?)?;
        (now.duration_since(at) < LATE).then_some(number)
    }
}

impl Earlybird {
    /// Whether all there is to see is the panels.
    pub fn at_panels(&self) -> bool {
        let elsewhere = self.friends.open || self.on_stage() || self.at_lounge() || self.pages.is_some();
        self.design == crate::design::Design::Skies && self.server.is_none() && !elsewhere
    }

    /// Sees who came to a voice channel, or left, since this was last called.
    pub fn see_rooms(&mut self) {
        let ours = self.client.voice().map(|spot| spot.channel);
        let (me, rooms) = {
            let node = self.client.node();
            let mut rooms: Vec<(ServerId, EventId)> = Vec::new();
            for server in node.my_servers() {
                let state = node.server(&server).into_iter();
                rooms.extend(state.flat_map(|state| state.channels_of(ChannelKind::Voice)).map(|c| (server, c.id)));
            }
            (node.me(), rooms)
        };
        let people = |(server, room): (ServerId, EventId)| {
            let others = self.client.voice_members(server, room).into_iter().map(|member| member.key);
            (room, others.chain((ours == Some(room)).then_some(me)).collect())
        };
        let rooms = rooms.into_iter().map(people).collect();
        self.moves.see(rooms, Instant::now());
    }
}

fn card(at: Bounds<Pixels>, round: f32) -> Div {
    let card = div().absolute().left(at.origin.x).top(at.origin.y).w(at.size.width).h(at.size.height);
    card.rounded(px(round)).overflow_hidden()
}

/// What the server's name opens: it comes down a little, and out of nothing.
pub fn opening<E: Styled + IntoElement + 'static>(what: E, top: f32) -> AnyElement {
    let come = move |this: E, done: f32| this.opacity(slowing(done)).top(px(top - 14. * (1. - slowing(done))));
    what.with_animation("opening", Animation::new(OPENS), come).into_any_element()
}

/// A view in which the sun comes up.
pub fn sunrise(view: View, crop: Crop) -> AnyElement {
    let sky = div().absolute().inset_0();
    let rise = move |this: Div, done: f32| this.child(sky::open(view, crop, slowing(done)));
    sky.with_animation("sunrise", Animation::new(SUNRISE), rise).into_any_element()
}

/// Somebody who comes to sit on a wire: they drop onto their seat, and it gives a little. Only what is drawn of them
/// goes in here. What can be clicked stays around it, or a menu that is open would close once they have landed.
pub fn landing(bird: Div, number: usize) -> AnyElement {
    let drop = |this: Div, done: f32| this.top(px(-HEIGHT * (1. - overshooting(done)))).opacity(smooth(done / 0.4));
    bird.with_animation(("lands", number), Animation::new(LANDS), drop).into_any_element()
}

/// Fast at first, then slower and slower.
pub fn slowing(done: f32) -> f32 {
    1. - (1. - done.clamp(0., 1.)).powi(4)
}

fn smooth(done: f32) -> f32 {
    let done = done.clamp(0., 1.);
    done * done * (3. - 2. * done)
}

/// A little too far, and back.
fn overshooting(done: f32) -> f32 {
    let left = done.clamp(0., 1.) - 1.;
    1. + 2.70158 * left.powi(3) + 1.70158 * left.powi(2)
}

fn between(from: Bounds<Pixels>, to: Bounds<Pixels>, part: f32) -> Bounds<Pixels> {
    let mix = |one: Pixels, other: Pixels| one + (other - one) * part;
    let origin = point(mix(from.origin.x, to.origin.x), mix(from.origin.y, to.origin.y));
    Bounds::new(origin, size(mix(from.size.width, to.size.width), mix(from.size.height, to.size.height)))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::time::Instant;

    use earlybird_core::Key;

    use super::{LANDS, LATE, Moves, overshooting, slowing, smooth};

    #[test]
    fn only_who_comes_while_we_look_lands() {
        let (room, other, start) = ([7; 32], [8; 32], Instant::now());
        let people = |who: &[u8]| who.iter().map(|n| [*n; 32]).collect::<BTreeSet<Key>>();
        let mut moves = Moves::default();
        moves.see(vec![(room, people(&[1]))], start);
        assert_eq!(moves.landed(&room, &[1; 32], start), None, "was there before");
        moves.see(vec![(room, people(&[1, 2])), (other, people(&[3]))], start);
        let first = moves.landed(&room, &[2; 32], start);
        assert!(first.is_some());
        assert_eq!(moves.landed(&other, &[3; 32], start), None, "the channel is new to us");
        // Something else happens: it is still the same arrival.
        moves.see(vec![(room, people(&[1, 2]))], start + LANDS / 2);
        assert_eq!(moves.landed(&room, &[2; 32], start + LANDS / 2), first);
        assert_eq!(moves.landed(&room, &[2; 32], start + LATE), None);
        // Gone, and back.
        moves.see(vec![(room, people(&[1]))], start);
        moves.see(vec![(room, people(&[1, 2]))], start);
        assert!(moves.landed(&room, &[2; 32], start).is_some_and(|again| Some(again) != first));
    }

    #[test]
    fn movements_begin_and_end_where_they_should() {
        for ease in [slowing, smooth, overshooting] {
            assert!(ease(0.).abs() < 1e-3 && (ease(1.) - 1.).abs() < 1e-3);
            assert!((ease(-3.)).abs() < 1e-3 && (ease(4.) - 1.).abs() < 1e-3);
        }
    }
}
