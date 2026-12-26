//! Getting around without looking for the way: back to where one was, from one part of the window to the next, and from
//! message to message with the arrow keys.

use earlybird_core::{EventId, ServerId};
use gpui_kit::component::WindowExt;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::model::Row;
use crate::pages::Place;

/// How many places we can go back to.
const MOST: usize = 50;

/// Somewhere one can be.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spot {
    server: Option<ServerId>,
    channel: Option<EventId>,
    /// The list of friends, which Skies has beside its home.
    friends: bool,
    page: Option<Place>,
}

/// Where we were, and which of those is where we are now.
#[derive(Default)]
pub struct Trail {
    spots: Vec<Spot>,
    at: usize,
}

impl Trail {
    /// Notes down where we are. Settings are one place, whichever of their pages is open.
    fn note(&mut self, spot: Spot) {
        match self.spots.get_mut(self.at) {
            Some(here) if *here == spot => return,
            Some(here) if here.page.zip(spot.page).is_some_and(|(one, other)| one.is_beside(other)) => {
                *here = spot;
                return;
            }
            // It has only just turned out which channel opens there.
            Some(here)
                if here.channel.is_none() && here.server.is_some() && Spot { channel: None, ..spot } == *here =>
            {
                *here = spot;
                return;
            }
            _ => {}
        }
        self.spots.truncate(self.at + 1);
        self.spots.push(spot);
        if self.spots.len() > MOST {
            self.spots.remove(0);
        }
        self.at = self.spots.len() - 1;
    }

    /// Goes one back or forward, past what is no longer there.
    fn step(&mut self, back: bool, there: impl Fn(&Spot) -> bool) -> Option<Spot> {
        let mut at = self.at;
        loop {
            at = if back { at.checked_sub(1)? } else { at + 1 };
            let spot = *self.spots.get(at)?;
            if there(&spot) {
                self.at = at;
                return Some(spot);
            }
        }
    }
}

/// What has the keyboard, by the part of the window it is in.
pub struct Regions {
    pub rail: FocusHandle,
    pub left: FocusHandle,
    /// A page, or what there is at home.
    pub page: FocusHandle,
    pub messages: FocusHandle,
    /// The buttons over the message that was picked.
    pub tools: FocusHandle,
    pub members: FocusHandle,
    /// Private messages at the right edge.
    pub aside: FocusHandle,
}

impl Regions {
    pub fn new(cx: &mut App) -> Self {
        let region = || cx.focus_handle();
        Self {
            rail: region(),
            left: region(),
            page: region(),
            messages: region(),
            tools: region(),
            members: region(),
            aside: region(),
        }
    }
}

impl Earlybird {
    /// Notes down where we are, once all that belongs to getting there is done.
    pub fn note_spot(&mut self) {
        let page = self.pages.as_ref().map(|open| open.place);
        let spot = Spot { server: self.server, channel: self.channel, friends: self.friends.open, page };
        self.trail.note(spot);
    }

    pub fn step_back(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let spot = {
            let node = self.client.node();
            let ours = |id: &ServerId| node.my_servers().contains(id) || node.talks().contains(id);
            let there = |spot: &Spot| {
                let page = spot.page.is_none_or(|place| match place {
                    Place::Server(server, _) => ours(&server),
                    Place::App(_) => true,
                });
                let channel = |id: &EventId| {
                    spot.server.and_then(|server| node.server(&server)).is_some_and(|state| state.channel(id).is_some())
                };
                page && spot.server.is_none_or(|id| ours(&id)) && spot.channel.is_none_or(|id| channel(&id))
            };
            self.trail.step(back, there)
        };
        let Some(Spot { server, channel, friends, page }) = spot else { return };
        match (server, channel) {
            (Some(server), Some(channel)) => self.open_channel(server, channel, window, cx),
            (Some(server), None) => self.select_server(server, window, cx),
            (None, _) => {
                self.go_home(window, cx);
                self.friends.open = friends;
            }
        }
        if let Some(place) = page {
            self.open_page(place, window, cx);
        }
        cx.notify();
    }

    /// Takes the keyboard to the next part of the window that has anything in it, or the one before.
    pub fn next_part(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let writes = self.composer.read(cx).focus_handle(cx).contains_focused(window, cx);
        let reads = self.regions.messages.contains_focused(window, cx);
        if self.is_aside() {
            // On to what is around it.
            if back && writes && self.pick(self.newest(), window, cx) {
                return;
            }
            if !back && !writes {
                return self.focus_composer(window, cx);
            }
            self.tell_main(cx, move |app, window, cx| app.next_part(back, window, cx));
            return;
        }
        if self.is_column() {
            // On to the next column, or back to the one before.
            if back && writes && self.pick(self.newest(), window, cx) {
                return;
            }
            if !back && !writes {
                return self.focus_composer(window, cx);
            }
            let place = self.server.zip(self.channel);
            self.tell_main(cx, move |app, window, cx| {
                app.leave_column(place, back, window, cx);
            });
            return;
        }
        if !back && writes && !reads && self.leave_column(None, false, window, cx) {
            return;
        }
        let regions = &self.regions;
        // Where one writes is none of these.
        let parts = [
            Some(regions.rail.clone()),
            Some(regions.left.clone()),
            Some(regions.page.clone()),
            Some(regions.messages.clone()),
            None,
            Some(regions.members.clone()),
            Some(regions.aside.clone()),
        ];
        let messages = regions.messages.clone();
        let writing = self.composer.read(cx).focus_handle(cx);
        let has = |part: &Option<FocusHandle>| part.as_ref().unwrap_or(&writing).contains_focused(window, cx);
        let here = parts.iter().position(has).unwrap_or(4);
        for step in 1..parts.len() {
            let next = if back { here + parts.len() - step } else { here + step } % parts.len();
            match &parts[next] {
                None if self.reading().is_some() => return self.focus_composer(window, cx),
                Some(part) if *part == messages => {
                    if self.reading().is_some() && self.pick(self.newest(), window, cx) {
                        return;
                    }
                }
                Some(part) if part.is_rendered(window) => {
                    window.focus(part, cx);
                    window.focus_next(cx);
                    if part.contains_focused(window, cx) {
                        return;
                    }
                }
                _ => {}
            }
        }
        self.focus_composer(window, cx);
    }

    /// Has whoever just starts typing write a message, wherever the keyboard is, unless something else is written in.
    pub fn type_anywhere(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(letter) = written(&event.keystroke) else { return };
        if self.reading().is_none()
            || window.has_focused_input(cx)
            || window.has_active_dialog(cx)
            || window.has_active_sheet(cx)
        {
            return;
        }
        self.write_in(&letter, window, cx);
        cx.stop_propagation();
    }

    /// The messages on screen, by where they are in the list.
    fn said_here(&self) -> impl DoubleEndedIterator<Item = (usize, EventId)> {
        self.rows.iter().enumerate().filter_map(|(at, row)| match row {
            Row::Message(message) => Some((at, message.id)),
            _ => None,
        })
    }

    fn newest(&self) -> Option<EventId> {
        self.said_here().next_back().map(|(_, id)| id)
    }

    /// Takes the keyboard to a message. False if there is none.
    fn pick(&mut self, id: Option<EventId>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((at, id)) = self.said_here().find(|(_, one)| Some(*one) == id) else { return false };
        self.picked = Some(id);
        window.focus(&self.regions.messages, cx);
        self.list.scroll_to_reveal_item(at);
        cx.notify();
        true
    }

    /// The message above or below. Below the last one is where one writes.
    pub fn step_pick(&mut self, up: bool, window: &mut Window, cx: &mut Context<Self>) {
        let find = |app: &Self| {
            let ids: Vec<EventId> = app.said_here().map(|(_, id)| id).collect();
            let at = ids.iter().position(|id| Some(*id) == app.picked)?;
            ids.get(if up { at.checked_sub(1)? } else { at + 1 }).copied()
        };
        let mut next = find(self);
        if next.is_none() && up && matches!(self.rows.first(), Some(Row::Earlier(_))) {
            self.load_earlier(window, cx);
            next = find(self);
        }
        if !self.pick(next, window, cx) && !up {
            self.focus_composer(window, cx);
        }
    }

    /// The first message there is on screen, or the last.
    pub fn pick_end(&mut self, first: bool, window: &mut Window, cx: &mut Context<Self>) {
        let id = if first { self.said_here().next().map(|(_, id)| id) } else { self.newest() };
        self.pick(id, window, cx);
    }

    /// Answers the one that was picked. Leaves the key to whatever button has the keyboard instead.
    pub fn answer_picked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.picked.filter(|_| self.regions.messages.is_focused(window)) {
            Some(id) => self.start_reply(id, window, cx),
            None => cx.propagate(),
        }
    }

    /// From the message that was picked to its buttons.
    pub fn reach_buttons(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.picked.is_none() || !self.regions.messages.is_focused(window) {
            return cx.propagate();
        }
        window.focus(&self.regions.tools, cx);
        window.focus_next(cx);
    }

    /// The keyboard went elsewhere.
    pub fn forget_picked(&mut self, cx: &mut Context<Self>) {
        if self.picked.take().is_some() {
            cx.notify();
        }
    }

    /// Whether a message shows what can be done with it.
    pub fn is_out(&self, id: EventId) -> bool {
        use crate::profile::Pointed;
        let pointed = matches!(self.pointed, Some(Pointed::Message(one) | Pointed::Tools(one)) if one == id);
        pointed || self.picked == Some(id) || self.held == Some(id)
    }
}

/// What a key writes. A space writes nothing here, as it clicks what has the keyboard. AltGr is Ctrl and Alt at once.
fn written(key: &Keystroke) -> Option<String> {
    let held = key.modifiers;
    let writes = held.control == held.alt && !held.platform;
    key.key_char.clone().filter(|letter| writes && !letter.chars().all(|c| c.is_control() || c.is_whitespace()))
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Keystroke, Modifiers};

    use super::{MOST, Spot, Trail, written};

    #[test]
    fn only_letters_start_a_message() {
        let key = |held: Modifiers, writes: Option<&str>| Keystroke {
            modifiers: held,
            key: "e".into(),
            key_char: writes.map(str::to_owned),
        };
        let (plain, ctrl) = (Modifiers::default(), Modifiers { control: true, ..Default::default() });
        let alt_gr = Modifiers { control: true, alt: true, ..Default::default() };
        assert_eq!(written(&key(plain, Some("e"))).as_deref(), Some("e"));
        assert_eq!(written(&key(alt_gr, Some("€"))).as_deref(), Some("€"));
        for (held, writes) in [(plain, None), (plain, Some(" ")), (plain, Some("\n")), (ctrl, Some("e"))] {
            assert_eq!(written(&key(held, writes)), None);
        }
    }

    fn spot(server: u8, channel: Option<u8>) -> Spot {
        Spot { server: Some([server; 32]), channel: channel.map(|id| [id; 32]), ..Spot::default() }
    }

    #[test]
    fn one_can_go_back_and_forward_again() {
        let mut trail = Trail::default();
        let anywhere = |_: &Spot| true;
        let [one, two, three] = [spot(1, Some(1)), spot(1, Some(2)), spot(2, Some(1))];
        for spot in [Spot::default(), one, one, two, three] {
            trail.note(spot);
        }
        assert_eq!(trail.step(false, anywhere), None);
        assert_eq!(trail.step(true, anywhere), Some(two));
        trail.note(two);
        assert_eq!(trail.step(true, anywhere), Some(one), "being there again is no new step");
        assert_eq!(trail.step(false, anywhere), Some(two));
        assert_eq!(trail.step(false, anywhere), Some(three));
        // One that was deleted meanwhile is passed over.
        assert_eq!(trail.step(true, |spot| *spot != two), Some(one));
        // From here on it goes another way.
        trail.note(three);
        assert_eq!(trail.step(false, anywhere), None);
        assert_eq!(trail.step(true, anywhere), Some(one));
    }

    #[test]
    fn a_server_that_opens_is_one_step() {
        let mut trail = Trail::default();
        for spot in [Spot::default(), spot(1, None), spot(1, Some(3))] {
            trail.note(spot);
        }
        assert_eq!(trail.step(true, |_| true), Some(Spot::default()));
        for channel in 0..100 {
            trail.note(spot(1, Some(channel)));
        }
        assert_eq!(trail.spots.len(), MOST);
    }
}
