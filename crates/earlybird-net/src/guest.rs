//! Guests in a voice channel, from both sides: those we let in or were shown a pass by, and the channel we are a guest
//! in ourselves. None of it is stored: when the app closes, every invitation to a call and every visit is over.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use anyhow::Result;
use earlybird_core::{EventId, GuestPass, Key, Node, PutOut, ServerId, TicketProof};
use serde::{Deserialize, Serialize};

use crate::lock;
use crate::voice::{VoiceSpot, both_members};

/// Most guests at once in one channel.
const MAX_GUESTS: usize = 10;
/// Most of those put out that are remembered.
const MOST_PUT_OUT: usize = 200;
/// Most people a guest is told about, and the longest any of their names is taken to be.
const MAX_PEOPLE: usize = 64;
const MAX_NAME_CHARS: usize = 64;
/// Far more than an address takes. Without a limit, a guest could have us send the others anything.
const MAX_ADDRESS_BYTES: usize = 4096;

#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum GuestSaid {
    /// To whoever made the invitation: "let me in".
    Knock {
        proof: TicketProof,
        name: String,
        address: Vec<u8>,
    },
    /// "Come in. This is where."
    Welcome {
        pass: GuestPass,
        server: String,
        channel: String,
    },
    Refused(Refusal),
    /// To each of those in the channel: "I may be here."
    Show {
        pass: GuestPass,
        name: String,
        address: Vec<u8>,
    },
    /// To a guest: who else is in the channel, and how to reach them.
    People(Vec<Person>),
    /// Someone has to leave. Passed on to those who come later.
    PutOut(PutOut),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Refusal {
    /// The invitation is no longer good, or they were put out.
    Ended,
    Full,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Person {
    pub key: Key,
    pub name: String,
    /// As others gave it to us. Not checked.
    pub address: Option<Vec<u8>>,
}

/// An invitation to a call that we gave out.
pub(crate) struct Door {
    pub proof: TicketProof,
    pub server: ServerId,
    pub channel: EventId,
    pub expires_ms: u64,
    /// They were put out, and need a new invitation.
    pub shut_to: BTreeSet<Key>,
}

/// Someone who showed us a good pass, for as long as they are connected.
pub(crate) struct Guest {
    pub name: String,
    pub pass: GuestPass,
    pub address: Vec<u8>,
    /// Whom we last told them of.
    pub told: Vec<Person>,
}

/// A channel of a server we are not on, where we are or want to be.
pub(crate) struct Visit {
    pub host: Person,
    pub proof: TicketProof,
    pub inside: Option<Inside>,
    /// What each person there says about who is there.
    lists: BTreeMap<Key, Vec<Person>>,
    /// Everyone we go by the word of: the host, whom they tell us of, and so on.
    pub people: BTreeMap<Key, Person>,
    pub answer: Option<async_channel::Sender<Result<Visiting>>>,
}

pub(crate) struct Inside {
    pub pass: GuestPass,
    pub place: Visiting,
}

/// The channel we are a guest in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Visiting {
    pub server: ServerId,
    pub channel: EventId,
    pub server_name: String,
    pub channel_name: String,
}

#[derive(Default)]
pub(crate) struct Board {
    pub doors: Vec<Door>,
    pub guests: BTreeMap<Key, Guest>,
    /// So that those who come later hear of it too. Only for passes that would still be good.
    pub put_out: Vec<PutOut>,
    pub visit: Option<Visit>,
}

/// Someone else's name, made fit to show.
fn tidy(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).take(MAX_NAME_CHARS).collect();
    match name.trim() {
        "" => "Someone".into(),
        name => name.to_owned(),
    }
}

impl Visit {
    pub fn new(host: Person, proof: TicketProof, answer: async_channel::Sender<Result<Visiting>>) -> Self {
        let host = Person { name: tidy(&host.name), ..host };
        let people = BTreeMap::from([(host.key, host.clone())]);
        Self { host, proof, inside: None, lists: BTreeMap::new(), people, answer: Some(answer) }
    }

    /// Takes the word of `from`, if we go by it.
    pub fn told(&mut self, from: Key, me: &Key, list: Vec<Person>) {
        if !self.people.contains_key(&from) {
            return;
        }
        let others = list.into_iter().take(MAX_PEOPLE).filter(|person| person.key != *me);
        self.lists.insert(from, others.map(|person| Person { name: tidy(&person.name), ..person }).collect());
        let mut people = BTreeMap::from([(self.host.key, self.host.clone())]);
        let mut ask = vec![self.host.key];
        while let Some(list) = ask.pop() {
            for person in self.lists.get(&list).into_iter().flatten() {
                // What people say of themselves goes over what others say of them.
                let own = self.lists.get(&person.key).and_then(|list| list.iter().find(|one| one.key == person.key));
                if !people.contains_key(&person.key) && people.len() < MAX_PEOPLE {
                    people.insert(person.key, own.unwrap_or(person).clone());
                    ask.push(person.key);
                }
            }
        }
        self.people = people;
    }
}

impl Board {
    /// Whether `key` may be in this channel with us, though we are not both on the server.
    pub fn lets(&self, server: &ServerId, channel: &EventId, key: &Key) -> bool {
        let there = |pass: &GuestPass| (&pass.server, &pass.channel) == (server, channel);
        self.guests.get(key).is_some_and(|guest| there(&guest.pass)) || self.visits(server, channel, key)
    }

    /// Whether we are a guest in this channel, and `key` is one of those there.
    fn visits(&self, server: &ServerId, channel: &EventId, key: &Key) -> bool {
        self.visit.as_ref().is_some_and(|visit| {
            let place = visit.inside.as_ref().map(|inside| &inside.place);
            place.is_some_and(|place| (&place.server, &place.channel) == (server, channel))
                && visit.people.contains_key(key)
        })
    }

    pub fn visiting(&self) -> Option<&Visiting> {
        Some(&self.visit.as_ref()?.inside.as_ref()?.place)
    }

    pub fn open(&mut self, door: Door, now_ms: u64) {
        self.doors.retain(|door| door.expires_ms > now_ms);
        self.doors.push(door);
    }

    /// Where an invitation leads, if `guest` may use it.
    pub fn knock(
        &self,
        node: &Node,
        proof: &TicketProof,
        guest: &Key,
        now_ms: u64,
    ) -> Result<(ServerId, EventId, u64), Refusal> {
        let door = self.doors.iter().find(|door| door.proof == *proof && door.expires_ms > now_ms);
        let door = door.filter(|door| !door.shut_to.contains(guest)).ok_or(Refusal::Ended)?;
        let state = node.server(&door.server).filter(|state| state.members.contains_key(&node.me()));
        let state = state.filter(|state| !state.banned.contains(guest)).ok_or(Refusal::Ended)?;
        let open = state.channel(&door.channel).is_some_and(|channel| state.is_open(channel, now_ms));
        if !open {
            return Err(Refusal::Ended);
        }
        let there = |(key, one): (&Key, &Guest)| key != guest && one.pass.channel == door.channel;
        if self.guests.iter().filter(|one| there(*one)).count() >= MAX_GUESTS {
            return Err(Refusal::Full);
        }
        Ok((door.server, door.channel, door.expires_ms))
    }

    /// Lets in whoever shows a pass, whose signature was checked, if it is theirs and still good.
    pub fn show(&mut self, node: &Node, from: Key, pass: GuestPass, name: &str, address: Vec<u8>, now_ms: u64) -> bool {
        let state = node.server(&pass.server).filter(|state| state.members.contains_key(&node.me()));
        let good = pass.guest == from && state.is_some_and(|state| state.lets_in(&pass, now_ms));
        if !good || self.put_out.iter().any(|out| out.pass == pass) {
            return false;
        }
        let address = if address.len() <= MAX_ADDRESS_BYTES { address } else { Vec::new() };
        self.guests.insert(from, Guest { name: tidy(name), pass, address, told: Vec::new() });
        true
    }

    /// Someone, whose signature was checked, puts a guest out. False if they may not, or we knew.
    pub fn take_put_out(&mut self, node: &Node, out: PutOut, now_ms: u64) -> bool {
        let pass = &out.pass;
        let known = pass.expires_ms <= now_ms || self.put_out.contains(&out) || self.put_out.len() >= MOST_PUT_OUT;
        if known || !node.server(&pass.server).is_some_and(|state| state.may_put_out(&out.by, pass, now_ms)) {
            return false;
        }
        for door in self.doors.iter_mut().filter(|door| door.channel == pass.channel) {
            door.shut_to.insert(pass.guest);
        }
        if self.guests.get(&pass.guest).is_some_and(|guest| guest.pass == *pass) {
            self.guests.remove(&pass.guest);
        }
        self.put_out.push(out);
        true
    }

    /// Drops guests whose pass is no longer good, and gives back who they were.
    pub fn expire(&mut self, node: &Node, now_ms: u64) -> Vec<Key> {
        let me = node.me();
        let good = |pass: &GuestPass| {
            let state = node.server(&pass.server).filter(|state| state.members.contains_key(&me));
            state.is_some_and(|state| state.lets_in(pass, now_ms))
        };
        // Whoever gives out passes and takes them back to fill this up is removed, and what they did goes with them.
        self.put_out.retain(|out| good(&out.pass));
        let over: Vec<Key> = self.guests.iter().filter(|(_, one)| !good(&one.pass)).map(|(key, _)| *key).collect();
        over.iter().for_each(|key| drop(self.guests.remove(key)));
        over
    }

    /// What a guest, or someone who is there with us as a guest, is called.
    pub fn name_of(&self, key: &Key) -> Option<String> {
        let guest = self.guests.get(key).map(|guest| guest.name.clone());
        guest.or_else(|| Some(self.visit.as_ref()?.people.get(key)?.name.clone()))
    }
}

/// Whether `key` and we may be in this channel together: as members, or one of us as a guest.
pub(crate) fn together(node: &Node, board: &Mutex<Board>, spot: &VoiceSpot, key: &Key) -> bool {
    both_members(node, &spot.server, key) || lock(board).lets(&spot.server, &spot.channel, key)
}

#[cfg(test)]
mod tests {
    use earlybird_core::{ChannelKind, GUEST_LIFETIME_MS, now_ms};
    use iroh::SecretKey;

    use super::*;

    fn person(n: u8, name: &str) -> Person {
        Person { key: [n; 32], name: name.into(), address: None }
    }

    #[test]
    fn passes_are_taken_only_from_members_and_not_for_long() {
        let dir = tempfile::TempDir::new().unwrap();
        let mut node = Node::open(dir.path()).unwrap();
        node.set_display_name("Ada").unwrap();
        let (server, _) = node.create_server("Friends").unwrap();
        let lounge = node.server(&server).unwrap().channels_of(ChannelKind::Voice).next().unwrap().id;
        let (now, guest, mut board) = (now_ms(), [9; 32], Board::default());
        let ours = |lasts: u64| GuestPass::new(server, lounge, guest, &node.secret_key(), now + lasts).unwrap();
        let mut shows = |pass: &GuestPass, from: Key, size: usize| {
            let let_in = board.show(&node, from, pass.clone(), "Cy", vec![1; size], now);
            (let_in, board.guests.remove(&from).map(|guest| guest.address.len()))
        };
        assert_eq!(shows(&ours(GUEST_LIFETIME_MS), guest, 40), (true, Some(40)));
        assert_eq!(shows(&ours(1000), guest, 1 << 20), (true, Some(0)), "that is no address");
        assert_eq!(shows(&ours(1000), [8; 32], 40), (false, None), "it is someone else's");
        assert_eq!(shows(&ours(0), guest, 40), (false, None), "it has run out");
        assert_eq!(shows(&ours(2 * GUEST_LIFETIME_MS), guest, 40), (false, None), "nobody may stay that long");
        let stranger = SecretKey::from_bytes(&[3; 32]);
        let theirs = GuestPass::new(server, lounge, guest, &stranger, now + 1000).unwrap();
        assert_eq!(shows(&theirs, guest, 40), (false, None), "whoever signed it is not on the server");

        // Being put out holds for that pass, and is forgotten with it.
        let pass = ours(1000);
        assert!(board.show(&node, guest, pass.clone(), "Cy", Vec::new(), now));
        assert!(!board.take_put_out(&node, PutOut::new(pass.clone(), &stranger), now));
        assert!(board.take_put_out(&node, PutOut::new(pass.clone(), &node.secret_key()), now));
        assert!(board.guests.is_empty() && !board.show(&node, guest, pass, "Cy", Vec::new(), now));
        assert!(board.show(&node, guest, ours(1000), "Cy", Vec::new(), now));
        assert_eq!(board.expire(&node, now + 1000), [guest]);
        assert!(board.put_out.is_empty());
    }

    #[test]
    fn a_guest_goes_by_the_word_of_those_the_host_vouches_for() {
        let (answer, _wait) = async_channel::bounded(1);
        let mut visit = Visit::new(person(1, "Ada"), [0; 16], answer);
        let me = [9; 32];
        let names = |visit: &Visit| visit.people.values().map(|one| one.name.clone()).collect::<Vec<_>>();
        visit.told([5; 32], &me, vec![person(6, "Eve")]);
        assert_eq!(names(&visit), ["Ada"], "a stranger vouches for nobody");
        visit.told([1; 32], &me, vec![person(1, "Ada"), person(2, " Bo\n"), person(9, "Me")]);
        assert_eq!(names(&visit), ["Ada", "Bo"]);
        visit.told([2; 32], &me, vec![person(2, "Bo"), person(3, "Cy")]);
        assert_eq!(names(&visit), ["Ada", "Bo", "Cy"]);
        // Ada no longer names Bo, and nobody else names Cy.
        visit.told([1; 32], &me, Vec::new());
        assert_eq!(names(&visit), ["Ada"]);
        visit.told([1; 32], &me, (10..200).map(|n| person(n, "\u{7}")).collect());
        assert_eq!(visit.people.len(), MAX_PEOPLE);
        assert_eq!(visit.people[&[11; 32]].name, "Someone");
    }
}
