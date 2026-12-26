//! What stays quiet: servers, channels and conversations that are muted, for a while or until one says otherwise, and
//! which of their messages are worth a notification. Only this copy knows, and nobody is told.

use anyhow::Result;
use earlybird_core::{EventId, Node, ServerId};
use gpui_kit::*;

use crate::app::{Earlybird, unread, unread_there};
use crate::format::hex;
use crate::{tags, talks};

const MINUTE: u64 = 60 * 1000;

/// For how long something can be muted, in minutes. Nothing: until one turns it back on.
pub const SPANS: [(Option<u64>, &str); 6] = [
    (Some(15), "For 15 minutes"),
    (Some(60), "For 1 hour"),
    (Some(3 * 60), "For 3 hours"),
    (Some(8 * 60), "For 8 hours"),
    (Some(24 * 60), "For 24 hours"),
    (None, "Until I turn it back on"),
];

/// What of a place is worth a notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tell {
    All,
    Tags,
    Nothing,
}

impl Tell {
    pub const ALL: [(Self, &str); 3] =
        [(Self::All, "All messages"), (Self::Tags, "Only when I am tagged"), (Self::Nothing, "Nothing")];

    fn name(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Tags => "tags",
            Self::Nothing => "nothing",
        }
    }
}

fn now() -> u64 {
    earlybird_core::now_ms()
}

/// Whether a mute that was kept as this still holds.
fn holds(kept: &str, now: u64) -> bool {
    kept == "always" || kept.parse::<u64>().is_ok_and(|until| until > now)
}

/// Whether this server, channel or conversation is muted itself.
pub fn is_hushed(node: &Node, place: &[u8; 32]) -> bool {
    node.setting(&format!("hush/{}", hex(place))).is_some_and(|kept| holds(&kept, now()))
}

/// Everything a channel belongs to, itself first: the channel its thread came from, and its server.
fn around(node: &Node, server: &ServerId, channel: &EventId) -> Vec<[u8; 32]> {
    let from = node.server(server).and_then(|state| state.channel(channel)?.from).map(|(from, _)| from);
    let home = node.talk(server).and_then(|_| talks::home_of(node, server));
    let server = (server != channel).then_some(*server);
    std::iter::once(*channel).chain(from).chain(server).chain(home).collect()
}

/// Whether nothing is to be said about a channel, because of itself or of what it belongs to.
pub fn is_quiet(node: &Node, server: &ServerId, channel: &EventId) -> bool {
    around(node, server, channel).iter().any(|place| is_hushed(node, place))
}

/// What was chosen for this server, channel or conversation itself.
pub fn told(node: &Node, place: &[u8; 32]) -> Option<Tell> {
    let kept = node.setting(&format!("tell/{}", hex(place)))?;
    Tell::ALL.into_iter().map(|(tell, _)| tell).find(|tell| tell.name() == kept)
}

/// What is worth a notification there, if that was chosen for it or for what it belongs to.
pub fn told_about(node: &Node, server: &ServerId, channel: &EventId) -> Option<Tell> {
    around(node, server, channel).iter().find_map(|place| told(node, place))
}

/// How much is new in a channel, as it is counted in lists. Of one that is muted, only what tags us counts.
pub fn news(node: &Node, server: &ServerId, channel: &EventId) -> usize {
    let new = unread(node, server, channel);
    if new == 0 || !is_quiet(node, server, channel) {
        return new;
    }
    let me = node.me();
    unread_there(node, server, channel).filter(|message| tags::is_for(&message.text, &me)).count()
}

impl Earlybird {
    /// Mutes a server, channel or conversation for this many minutes, or for good.
    pub fn hush(&mut self, place: [u8; 32], minutes: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
        let kept = minutes.map_or("always".to_owned(), |minutes| (now() + minutes * MINUTE).to_string());
        self.keep_quiet("hush", place, &kept, window, cx);
    }

    pub fn unhush(&mut self, place: [u8; 32], window: &mut Window, cx: &mut Context<Self>) {
        self.keep_quiet("hush", place, "", window, cx);
    }

    /// Chooses what is worth a notification there. Nothing chosen: whatever holds for what it belongs to.
    pub fn choose_tell(&mut self, place: [u8; 32], tell: Option<Tell>, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_quiet("tell", place, tell.map_or("", Tell::name), window, cx);
    }

    fn keep_quiet(&mut self, what: &str, place: [u8; 32], kept: &str, window: &mut Window, cx: &mut Context<Self>) {
        let kept: Result<()> = self.client.node().set_setting(&format!("{what}/{}", hex(&place)), kept);
        self.report(kept, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::holds;

    #[test]
    fn a_mute_ends_by_itself() {
        assert!(holds("always", 1000) && holds("1001", 1000));
        assert!(!holds("1000", 1000) && !holds("", 1000) && !holds("soon", 1000));
    }
}
