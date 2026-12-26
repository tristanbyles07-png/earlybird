//! What is new and where: marking it as read without opening it, and going from one new thing to the next.

use earlybird_core::{ChannelKind, EventId, ServerId};
use gpui_kit::component::WindowExt;
use gpui_kit::component::notification::Notification;
use gpui_kit::*;

use crate::app::{Earlybird, unread};
use crate::format::hex;
use crate::hush;
use crate::{channels, talks};

/// Somewhere to write, and how much is new there.
pub struct Spot {
    pub server: ServerId,
    pub channel: EventId,
    pub new: usize,
}

/// Everywhere there is, in the order in which it is listed: server by server, then our own conversations.
pub fn places(app: &Earlybird) -> Vec<Spot> {
    let node = app.client.node();
    let spot = |server: ServerId, channel: EventId| Spot { server, channel, new: hush::news(&node, &server, &channel) };
    let talks = node.talks();
    let beside = |home: Option<ServerId>| {
        let ours = talks.iter().filter(|id| talks::home_of(&node, id) == home);
        ours.map(|id| spot(*id, *id)).collect::<Vec<_>>()
    };
    let mut all = Vec::new();
    for server in node.my_servers() {
        let Some(state) = node.server(&server) else { continue };
        all.extend(channels::listed(&node, state, app.channel).into_iter().map(|channel| spot(server, channel.id)));
        all.extend(beside(Some(server)));
    }
    all.extend(beside(None));
    all
}

/// Whether anything is new at all, in what is muted too.
pub fn anything(app: &Earlybird) -> bool {
    let places = places(app);
    let node = app.client.node();
    places.iter().any(|spot| unread(&node, &spot.server, &spot.channel) > 0)
}

/// Whether anything is new on a server, with what is private there, and with what is muted.
pub fn anything_on(app: &Earlybird, server: &ServerId) -> bool {
    let places = places(app);
    let node = app.client.node();
    let ours = |spot: &Spot| spot.server == *server || talks::home_of(&node, &spot.server) == Some(*server);
    places.iter().filter(|spot| ours(spot)).any(|spot| unread(&node, &spot.server, &spot.channel) > 0)
}

/// The next place with something new after `at`, going around. None if there is nothing new but here.
fn next(new: &[usize], at: Option<usize>, back: bool) -> Option<usize> {
    let count = new.len();
    let start = at.unwrap_or(if back { 0 } else { count.saturating_sub(1) });
    let order = (1..=count).map(|n| if back { (start + count - n) % count } else { (start + n) % count });
    order.filter(|n| Some(*n) != at).find(|n| new[*n] > 0)
}

impl Earlybird {
    /// Counts everything said in these places so far as read.
    pub fn read_places(&mut self, places: &[(ServerId, EventId)], window: &mut Window, cx: &mut Context<Self>) {
        self.left_unread = self.left_unread.filter(|left| !places.iter().any(|(_, channel)| channel == left));
        let result = {
            let node = self.client.node();
            let mut latest = places
                .iter()
                .filter_map(|(server, channel)| Some((channel, node.server(server)?.messages(channel).last()?.ts)));
            latest.try_for_each(|(channel, ts)| node.set_setting(&format!("read/{}", hex(channel)), &ts.to_string()))
        };
        self.report(result, window, cx);
    }

    /// Makes a message new again, with all that came after it. It stays so for as long as one does not leave and come
    /// back.
    pub fn mark_unread(&mut self, message: EventId, window: &mut Window, cx: &mut Context<Self>) {
        let Some((server, channel)) = self.server.zip(self.channel) else { return };
        let result = {
            let node = self.client.node();
            let Some(ts) = node.server(&server).and_then(|state| state.message(&message)).map(|m| m.ts) else { return };
            let before = ts.saturating_sub(1);
            (self.left_unread, self.new_after, self.saw_new) = (Some(channel), Some(before), true);
            let kept = node.set_setting(&format!("read/{}", hex(&channel)), &before.to_string());
            self.noticed.take_note(&node);
            kept
        };
        self.report(result, window, cx);
    }

    pub fn read_server(&mut self, server: ServerId, window: &mut Window, cx: &mut Context<Self>) {
        let places: Vec<(ServerId, EventId)> = {
            let node = self.client.node();
            let channels = node.server(&server).into_iter().flat_map(|state| &state.channels);
            let channels = channels.filter(|channel| channel.kind != ChannelKind::Voice).map(|c| (server, c.id));
            let beside = node.talks().into_iter().filter(|id| talks::home_of(&node, id) == Some(server));
            channels.chain(beside.map(|id| (id, id))).collect()
        };
        self.read_places(&places, window, cx);
    }

    pub fn read_everything(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let places: Vec<_> = places(self).iter().map(|spot| (spot.server, spot.channel)).collect();
        self.read_places(&places, window, cx);
    }

    /// Goes to the next place where something is new, or to the one before.
    pub fn next_new(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let places = places(self);
        let here = self.reading();
        let at = places.iter().position(|spot| Some(spot.server) == self.server && Some(spot.channel) == here);
        let new: Vec<usize> = places.iter().map(|spot| spot.new).collect();
        match next(&new, at, back) {
            Some(n) => self.open_channel(places[n].server, places[n].channel, window, cx),
            None => window.push_notification(Notification::info("You have read everything."), cx),
        }
    }

    /// Goes to one of our servers, counted from 1 in our own order, or home with 0.
    pub fn go_to(&mut self, number: usize, window: &mut Window, cx: &mut Context<Self>) {
        let server = number.checked_sub(1).and_then(|n| self.client.node().my_servers().get(n).copied());
        match server {
            Some(server) => self.select_server(server, window, cx),
            None if number == 0 => self.go_home(window, cx),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::next;

    #[test]
    fn one_goes_around_what_is_new_both_ways() {
        let new = [0, 2, 0, 1, 0];
        assert_eq!(next(&new, None, false), Some(1));
        assert_eq!(next(&new, None, true), Some(3));
        assert_eq!(next(&new, Some(1), false), Some(3));
        assert_eq!(next(&new, Some(3), false), Some(1));
        assert_eq!(next(&new, Some(1), true), Some(3));
        assert_eq!(next(&[0, 4], Some(1), false), None, "that is where we are");
        assert_eq!(next(&[0, 0], None, false), None);
        assert_eq!(next(&[], None, true), None);
    }
}
