//! Private conversations: between two people, in a group, or notes to oneself. What is said in one is locked with a key
//! that only its people have, so that friends can pass it on without being able to read it.
//!
//! The people of a talk, who wrote when, and roughly how much, are not locked. There is no forward secrecy: whoever
//! gets hold of someone's identity key can read the talks of theirs that they also have a copy of.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, anyhow, ensure};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use iroh_base::{PublicKey, SecretKey, Signature};
use serde::{Deserialize, Serialize};

use crate::history::{History, Place};
use crate::state::{Channel, ChannelKind, Member, Rank, either_way};
use crate::{Action, Body, EventId, Key, ServerId, ServerState, SignedEvent};

/// Which conversation: made from its two people, or from who started a group and a random number.
pub type TalkId = [u8; 32];

/// Most people in a group, and in a channel.
pub const MAX_PEOPLE: usize = 25;
const MAX_IN_CHANNEL: usize = 200;
const MAX_BYTES: usize = 32 * 1024;
const DOMAIN: &[u8] = b"earlybird/talk/1";
/// Lengths are rounded up to this, so that they say little.
const ROUND: usize = 64;
const NONCE: usize = 24;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum Content {
    /// A new key, locked for each of `people` in turn. The first starts the talk. Later ones bring in more people, or
    /// follow someone's leaving, so that they cannot read on.
    Keys {
        salt: [u8; 16],
        people: Vec<Key>,
        locked: Vec<Vec<u8>>,
    },
    /// An `Inside`, locked with the key from the event `with`.
    Locked {
        with: EventId,
        locked: Vec<u8>,
    },
    Leave,
    /// Anything a newer version made that this one cannot read. Kept and passed on.
    Later,
}

const KNOWN_CONTENTS: u32 = 3;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct TalkBody {
    pub talk: TalkId,
    pub author: Key,
    pub ts: u64,
    pub content: Content,
}

/// What only the people of a talk can read.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum Inside {
    /// Something said, or done to something said.
    Act(Action),
    About(About),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct About {
    pub name: String,
    /// The server it belongs with, if it does.
    pub home: Option<ServerId>,
    /// What its people go by, for those who share no server with them.
    pub names: Vec<(Key, String)>,
    /// The roles it is a channel for. Its people then come and go with those roles.
    pub follows: Vec<EventId>,
    /// Put away for good.
    pub closed: bool,
}

/// A talk's event whose signature has been checked. Like `Checked`, best made before taking hold of a `Node`.
pub(crate) struct CheckedTalk {
    pub id: EventId,
    pub body: TalkBody,
    pub event: SignedEvent,
}

impl CheckedTalk {
    pub fn new(event: SignedEvent) -> Result<Self> {
        let body = decode(&event)?;
        let input = [DOMAIN, &event.bytes].concat();
        PublicKey::from_bytes(&body.author)?.verify(&input, &Signature::from_bytes(event.sig[..].try_into()?))?;
        Ok(Self { id: event.id(), body, event })
    }

    /// One that was checked before it was stored.
    pub fn stored(event: SignedEvent) -> Result<Self> {
        Ok(Self { id: event.id(), body: decode(&event)?, event })
    }
}

fn decode(event: &SignedEvent) -> Result<TalkBody> {
    ensure!(event.bytes.len() <= MAX_BYTES, "event too large");
    type Start = (TalkId, Key, u64, u32);
    let ((talk, author, ts, content), _) = postcard::take_from_bytes::<Start>(&event.bytes)?;
    if content >= KNOWN_CONTENTS {
        return Ok(TalkBody { talk, author, ts, content: Content::Later });
    }
    let (body, rest) = postcard::take_from_bytes(&event.bytes)?;
    ensure!(rest.is_empty(), "unexpected bytes after event");
    Ok(body)
}

fn sign(body: &TalkBody, secret: &SecretKey) -> Result<SignedEvent> {
    let bytes = postcard::to_stdvec(body)?;
    ensure!(bytes.len() <= MAX_BYTES, "that is too long to send");
    let sig = secret.sign(&[DOMAIN, &bytes].concat()).to_bytes().to_vec();
    Ok(SignedEvent { bytes, sig })
}

/// The talk between these people: two, or one alone with their notes.
pub(crate) fn pair_id(people: &BTreeSet<Key>) -> TalkId {
    let all: Vec<u8> = people.iter().flatten().copied().collect();
    blake3::derive_key("earlybird 2026-12 talk of a pair", &all)
}

fn group_id(founder: &Key, salt: &[u8; 16]) -> TalkId {
    blake3::derive_key("earlybird 2026-12 talk of a group", &[&founder[..], salt].concat())
}

/// A channel for some roles is told from a group by its id, so that also those who cannot read what is in it know that
/// people can be put out of it.
fn channel_id(founder: &Key, salt: &[u8; 16]) -> TalkId {
    blake3::derive_key("earlybird 2026-12 talk of a channel", &[&founder[..], salt].concat())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TalkKind {
    /// Two people, or one with their notes.
    Pair,
    #[default]
    Group,
    /// For the people with some roles on a server.
    Channel,
}

pub(crate) fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|e| anyhow!("no random numbers: {e}"))?;
    Ok(bytes)
}

pub(crate) fn lock(key: &[u8; 32], text: &[u8], about: &[u8]) -> Result<Vec<u8>> {
    let nonce: [u8; NONCE] = random()?;
    let locked = XChaCha20Poly1305::new(&(*key).into())
        .encrypt(&XNonce::from(nonce), Payload { msg: text, aad: about })
        .map_err(|_| anyhow!("cannot encrypt that"))?;
    Ok([&nonce[..], &locked].concat())
}

pub(crate) fn unlock(key: &[u8; 32], locked: &[u8], about: &[u8]) -> Result<Vec<u8>> {
    let (nonce, locked) = locked.split_first_chunk::<NONCE>().context("too short")?;
    XChaCha20Poly1305::new(&(*key).into())
        .decrypt(&XNonce::from(*nonce), Payload { msg: locked, aad: about })
        .map_err(|_| anyhow!("it does not open"))
}

/// The label for locking a talk's key for one of its people.
const FOR_ONE: &str = "earlybird 2026-12 talk key for one person";

/// The key that `from` and `to` both can make, and nobody else, to lock something for the other: `label` says what kind of
/// thing, and `about` which one. Made with X25519 from their identity keys.
pub(crate) fn shared_key(
    label: &str,
    secret: &SecretKey,
    other: &Key,
    from: &Key,
    to: &Key,
    about: &[u8],
) -> Result<[u8; 32]> {
    let theirs = PublicKey::from_bytes(other)?.as_verifying_key().to_montgomery();
    let shared = theirs.mul_clamped(secret.as_signing_key().to_scalar_bytes()).to_bytes();
    // From a key made to give the same secret with everyone.
    ensure!(shared != [0; 32], "that is not a proper key");
    Ok(blake3::derive_key(label, &[&shared[..], from, to, about].concat()))
}

pub(crate) fn round_up(text: &[u8]) -> Vec<u8> {
    let mut out = (text.len() as u32).to_le_bytes().to_vec();
    out.extend(text);
    out.resize(out.len().next_multiple_of(ROUND), 0);
    out
}

pub(crate) fn round_down(text: &[u8]) -> Result<&[u8]> {
    let (length, rest) = text.split_first_chunk::<4>().context("too short")?;
    rest.get(..u32::from_le_bytes(*length) as usize).context("too short")
}

fn about(talk: &TalkId, author: &Key, with: &EventId) -> Vec<u8> {
    [talk, author, with].into_iter().flatten().copied().collect()
}

/// One conversation, as far as we have it.
#[derive(Default)]
pub struct Talk {
    id: TalkId,
    /// Added to with `add` only.
    pub(crate) events: History<TalkBody>,
    /// How many events there are of each person.
    counts: BTreeMap<Key, u64>,
    /// Shown like a server with one channel, whose id is the talk's.
    pub(crate) state: ServerState,
    people: BTreeSet<Key>,
    kind: TalkKind,
    about: About,
    /// The keys that were locked for us, by the event they came in.
    keys: BTreeMap<EventId, [u8; 32]>,
    /// The key to use now.
    newest: Option<EventId>,
    /// Someone has left who has the newest key.
    stale: bool,
    latest: Place,
}

impl Talk {
    pub(crate) fn new(id: TalkId) -> Self {
        Self { id, ..Default::default() }
    }

    /// Who is in it now, ourselves included.
    pub fn people(&self) -> &BTreeSet<Key> {
        &self.people
    }

    /// True for two people, or for notes to oneself. Nobody can be added to these.
    pub fn is_pair(&self) -> bool {
        self.kind == TalkKind::Pair
    }

    /// True for a channel that people come to and go from with their roles.
    pub fn is_channel(&self) -> bool {
        self.kind == TalkKind::Channel
    }

    /// The name of a group, if it was given one.
    pub fn name(&self) -> Option<&str> {
        Some(self.about.name.as_str()).filter(|name| !name.is_empty())
    }

    /// The server a group is shown with.
    pub fn home(&self) -> Option<ServerId> {
        self.about.home
    }

    /// The roles it is a channel for, if it is one.
    pub fn follows(&self) -> &[EventId] {
        &self.about.follows
    }

    pub(crate) fn about(&self) -> &About {
        &self.about
    }

    pub(crate) fn known_name(&self, key: &Key) -> Option<&str> {
        self.about.names.iter().find(|(who, _)| who == key).map(|(_, name)| name.as_str())
    }

    /// When something last happened in it.
    pub fn latest(&self) -> u64 {
        self.latest.0
    }

    /// Adds events that are new. The state is ours to bring up to date with `me`'s key.
    pub(crate) fn add(&mut self, new: Vec<CheckedTalk>, me: &SecretKey) {
        let mut added: Vec<Place> = Vec::new();
        for CheckedTalk { id, body, event } in new {
            added.push((body.ts, id));
            *self.counts.entry(body.author).or_default() += 1;
            self.events.add((body.ts, id), body, event);
        }
        added.sort();
        if added.iter().all(|place| *place > self.latest || self.fits_in(*place)) {
            added.into_iter().for_each(|place| self.take(place, me));
        } else {
            self.rebuild(me);
        }
    }

    fn rebuild(&mut self, me: &SecretKey) {
        let (events, counts) = (std::mem::take(&mut self.events), std::mem::take(&mut self.counts));
        let order: Vec<Place> = events.bodies().map(|(id, body)| (body.ts, *id)).collect();
        *self = Self { events, counts, ..Self::new(self.id) };
        order.into_iter().for_each(|place| self.take(place, me));
    }

    /// Whether something that came late comes to the same if it is taken in now.
    fn fits_in(&self, place: Place) -> bool {
        let deed = |id: &EventId, body: &TalkBody| match self.open(id, body)? {
            Inside::Act(action) => Some(Body { server: None, author: body.author, seq: 0, ts: body.ts, action }),
            Inside::About(_) => None,
        };
        let late = self.events.body(&place.1).and_then(|body| deed(&place.1, body));
        late.is_some_and(|late| {
            let either_way = |id: &EventId, other: Body| either_way((&place.1, &late), (id, &other));
            self.events.after(place, |id, body| deed(id, body).is_some_and(|other| either_way(id, other)))
        })
    }

    /// Reads what is locked, if we have the key.
    fn open(&self, id: &EventId, body: &TalkBody) -> Option<Inside> {
        let Content::Locked { with, locked } = &body.content else { return None };
        // A key works from when it was made.
        let key = self.keys.get(with).filter(|_| self.events.place(with) < Some((body.ts, *id)))?;
        let text = unlock(key, locked, &about(&self.id, &body.author, with)).ok()?;
        postcard::from_bytes(round_down(&text).ok()?).ok()
    }

    /// Takes in an event, if it follows the rules.
    fn take(&mut self, (ts, id): Place, me: &SecretKey) {
        self.latest = self.latest.max((ts, id));
        let Some(body) = self.events.body(&id) else { return };
        let author = body.author;
        match body.content.clone() {
            Content::Keys { salt, people, locked } => {
                let set: BTreeSet<Key> = people.iter().copied().collect();
                if set.len() != people.len() || people.len() != locked.len() {
                    return;
                }
                let started = self.newest.is_some();
                let kind = match self.id {
                    _ if started => self.kind,
                    id if id == pair_id(&set) => TalkKind::Pair,
                    id if id == group_id(&author, &salt) => TalkKind::Group,
                    id if id == channel_id(&author, &salt) => TalkKind::Channel,
                    _ => return,
                };
                // Nobody can be put out of a group: they leave.
                let kept = match kind {
                    TalkKind::Pair => set == self.people,
                    TalkKind::Group => set.is_superset(&self.people),
                    TalkKind::Channel => true,
                };
                let allowed = !started || (self.people.contains(&author) && kept);
                if !allowed || !set.contains(&author) || set.len() > most_people(kind) {
                    return;
                }
                let mine = *me.public().as_bytes();
                let place = people.iter().position(|who| *who == mine);
                if let Some(locked) = place.and_then(|place| locked.get(place))
                    && let Ok(wrap) = shared_key(FOR_ONE, me, &author, &author, &mine, &self.id)
                    && let Ok(key) = unlock(&wrap, locked, &self.id)
                    && let Ok(key) = <[u8; 32]>::try_from(key)
                {
                    self.keys.insert(id, key);
                }
                (self.kind, self.newest, self.stale) = (kind, Some(id), false);
                self.set_people(set);
            }
            Content::Locked { .. } if self.people.contains(&author) => match self.open(&id, body) {
                Some(Inside::Act(action)) => {
                    let body = Body { server: Some(self.id), author, seq: 0, ts, action };
                    if may_say(&body.action) && self.state.check(&id, &body).is_ok() {
                        self.state.apply(id, &body);
                    }
                }
                Some(Inside::About(about))
                    if about.name.is_empty() || crate::state::valid_name(&about.name).is_ok() =>
                {
                    // Which roles a channel is for is settled once.
                    let old = std::mem::replace(&mut self.about, about);
                    if !old.follows.is_empty() {
                        (self.about.home, self.about.follows) = (old.home, old.follows);
                    }
                }
                _ => {}
            },
            Content::Leave if !self.is_pair() && self.people.contains(&author) => {
                let mut people = self.people.clone();
                people.remove(&author);
                self.stale = true;
                self.set_people(people);
            }
            Content::Locked { .. } | Content::Leave | Content::Later => {}
        }
    }

    fn set_people(&mut self, people: BTreeSet<Key>) {
        self.state.id = self.id;
        if self.state.channels.is_empty() {
            let kind = ChannelKind::Text;
            self.state.channels.push(Channel { id: self.id, name: String::new(), kind, gathering: None, from: None });
        }
        self.state.members = people.iter().map(|key| (*key, Member { key: *key, rank: Rank::Member })).collect();
        self.people = people;
    }

    fn event(&self, me: &SecretKey, content: Content) -> Result<CheckedTalk> {
        let ts = crate::now_ms().max(self.latest.0 + 1);
        let body = TalkBody { talk: self.id, author: *me.public().as_bytes(), ts, content };
        let event = sign(&body, me)?;
        Ok(CheckedTalk { id: event.id(), body, event })
    }

    /// A new key for `people`.
    pub(crate) fn new_key(&self, me: &SecretKey, people: &BTreeSet<Key>, salt: [u8; 16]) -> Result<CheckedTalk> {
        let most = most_people(self.kind);
        ensure!(people.len() <= most, "at most {most} people can be in one");
        let key: [u8; 32] = random()?;
        let mine = *me.public().as_bytes();
        let locked =
            people.iter().map(|who| lock(&shared_key(FOR_ONE, me, who, &mine, who, &self.id)?, &key, &self.id));
        let locked = locked.collect::<Result<_>>()?;
        self.event(me, Content::Keys { salt, people: people.iter().copied().collect(), locked })
    }

    /// The first event of a talk.
    pub(crate) fn start(me: &SecretKey, people: &BTreeSet<Key>, kind: TalkKind) -> Result<CheckedTalk> {
        let salt = random()?;
        let id = match kind {
            TalkKind::Pair => pair_id(people),
            TalkKind::Group => group_id(me.public().as_bytes(), &salt),
            TalkKind::Channel => channel_id(me.public().as_bytes(), &salt),
        };
        Self { kind, ..Self::new(id) }.new_key(me, people, salt)
    }

    /// True if a new key is due before anything more is said.
    pub(crate) fn needs_key(&self) -> bool {
        self.stale || self.newest.is_none_or(|newest| !self.keys.contains_key(&newest))
    }

    /// Locks something to say.
    pub(crate) fn say(&self, me: &SecretKey, inside: &Inside) -> Result<CheckedTalk> {
        let mine = *me.public().as_bytes();
        ensure!(self.people.contains(&mine), "you are not in that conversation any more");
        let with = self.newest.context("that conversation has not arrived yet")?;
        let key = self.keys.get(&with).context("that conversation has not arrived yet")?;
        let locked = lock(key, &round_up(&postcard::to_stdvec(inside)?), &about(&self.id, &mine, &with))?;
        let said = self.event(me, Content::Locked { with, locked })?;
        if let Inside::Act(action) = inside {
            ensure!(may_say(action), "that cannot be done in a conversation");
            let body = Body { server: Some(self.id), author: mine, seq: 0, ts: said.body.ts, action: action.clone() };
            self.state.check(&said.id, &body)?;
        }
        Ok(said)
    }

    pub(crate) fn leave(&self, me: &SecretKey) -> Result<CheckedTalk> {
        ensure!(!self.is_pair(), "only groups can be left");
        ensure!(self.people.contains(me.public().as_bytes()), "you are not in that group");
        self.event(me, Content::Leave)
    }

    /// What `person` should have of this talk: who was in it when, and what was said since they came.
    pub(crate) fn due_to(&self, person: Key) -> impl Iterator<Item = (&EventId, &TalkBody)> {
        let mut came = false;
        self.events.bodies().filter(move |(_, body)| match &body.content {
            Content::Keys { people, .. } => {
                came |= people.contains(&person);
                true
            }
            Content::Leave => true,
            Content::Locked { .. } | Content::Later => came,
        })
    }

    /// How many events we have of someone's.
    pub(crate) fn count_of(&self, person: &Key) -> u64 {
        self.counts.get(person).copied().unwrap_or(0)
    }
}

fn most_people(kind: TalkKind) -> usize {
    if kind == TalkKind::Channel { MAX_IN_CHANNEL } else { MAX_PEOPLE }
}

/// What can be done in a conversation, of all that can be done on a server.
fn may_say(action: &Action) -> bool {
    matches!(
        action,
        Action::Post { .. }
            | Action::PostTo { .. }
            | Action::Edit { .. }
            | Action::Delete { .. }
            | Action::React { .. }
            | Action::Pin { .. }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(n: u8) -> (SecretKey, Key) {
        let secret = SecretKey::from_bytes(&[n; 32]);
        let key = *secret.public().as_bytes();
        (secret, key)
    }

    fn post(talk: &Talk, text: &str) -> Inside {
        Inside::Act(Action::Post { channel: talk.id, text: text.into(), reply_to: None })
    }

    fn again(event: &CheckedTalk) -> CheckedTalk {
        CheckedTalk::new(event.event.clone()).unwrap()
    }

    fn texts(talk: &Talk) -> Vec<String> {
        talk.state.messages(&talk.id).iter().map(|m| m.text.clone()).collect()
    }

    /// Whatever is quicker than starting over must come to the same.
    #[test]
    fn late_events_come_to_the_same_as_starting_over() {
        let people = [person(1), person(2), person(3)];
        let start = Talk::start(&people[0].0, &people.iter().map(|(_, key)| *key).collect(), TalkKind::Group).unwrap();
        let id = start.body.talk;
        let mut copies = [Talk::new(id), Talk::new(id), Talk::new(id)];
        let mut history = vec![start];
        let catch_up = |copies: &mut [Talk; 3], history: &[CheckedTalk]| {
            for (copy, (secret, _)) in copies.iter_mut().zip(&people) {
                let new = history.iter().filter(|event| !copy.events.contains(&event.id)).map(again).collect();
                copy.add(new, secret);
            }
        };
        catch_up(&mut copies, &history);
        let mut seed = 11u64;
        let mut random = |below: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % below
        };
        for n in 0..200 {
            let who = random(3);
            let (copy, (secret, key)) = (&mut copies[who], &people[who]);
            let said = copy.state.messages(&id);
            let about = said.get(random(said.len().max(1))).map(|message| (message.id, message.author == *key));
            let inside = match (random(8), about) {
                (0, Some((target, true))) => Inside::Act(Action::Edit { target, text: format!("changed {n}") }),
                (1, Some((target, true))) => Inside::Act(Action::Delete { target }),
                (2 | 3, Some((target, _))) => {
                    Inside::Act(Action::React { target, emoji: "👀".into(), on: random(3) > 0 })
                }
                (4, _) if n % 40 == 0 => Inside::About(About { name: format!("Birds {n}"), ..About::default() }),
                _ => post(copy, &format!("say {n}")),
            };
            let event = copy.say(secret, &inside).unwrap();
            copy.add(vec![again(&event)], secret);
            history.push(event);
            if random(4) == 0 {
                catch_up(&mut copies, &history);
            }
        }
        catch_up(&mut copies, &history);
        let mut quick = 0;
        for reach in [2, 6, history.len()] {
            let mut order: Vec<usize> = (0..history.len()).collect();
            for at in 1..order.len() {
                order.swap(at, at - random(reach.min(at + 1)));
            }
            let mut copy = Talk::new(id);
            for event in order {
                let (event, before) = (again(&history[event]), copy.latest);
                let place = (event.body.ts, event.id);
                copy.add(vec![event], &people[0].0);
                quick += usize::from(place < before && copy.fits_in(place));
                let kept = copy.state.clone();
                copy.rebuild(&people[0].0);
                assert_eq!(copy.state, kept);
            }
            assert_eq!(copy.state, copies[0].state);
        }
        assert!(quick > 50, "only {quick} took the quick way");
    }

    #[test]
    fn only_the_two_can_read_it() {
        let ((ada, ada_key), (bo, bo_key), (eve, _)) = (person(1), person(2), person(3));
        let both = BTreeSet::from([ada_key, bo_key]);
        let start = Talk::start(&ada, &both, TalkKind::Pair).unwrap();
        let id = start.body.talk;
        let (mut hers, mut his, mut spied) = (Talk::new(id), Talk::new(id), Talk::new(id));
        hers.add(vec![again(&start)], &ada);
        let said = hers.say(&ada, &post(&hers, "the secret word")).unwrap();
        assert!(!said.event.bytes.windows(6).any(|part| part == b"secret"));
        hers.add(vec![again(&said)], &ada);
        // It arrives the wrong way round.
        his.add(vec![again(&said)], &bo);
        assert!(texts(&his).is_empty());
        his.add(vec![again(&start)], &bo);
        spied.add(vec![again(&start), again(&said)], &eve);
        assert_eq!(
            (texts(&hers), texts(&his)),
            (vec!["the secret word".to_owned()], vec!["the secret word".to_owned()])
        );
        assert!(texts(&spied).is_empty() && spied.keys.is_empty());
        assert!(spied.say(&eve, &post(&spied, "hello")).is_err());
        // Bo answers with the same key, and both may start the talk at once.
        let answer = his.say(&bo, &post(&his, "yes")).unwrap();
        let other = Talk::start(&bo, &both, TalkKind::Pair).unwrap();
        for (talk, who) in [(&mut hers, &ada), (&mut his, &bo)] {
            talk.add(vec![again(&answer), again(&other)], who);
            assert_eq!(texts(talk), ["the secret word", "yes"]);
        }
        // Lengths are rounded.
        let length = |text: &str| hers.say(&ada, &post(&hers, text)).unwrap().event.bytes.len();
        assert_eq!(length("no"), length("maybe"));
    }

    #[test]
    fn what_was_locked_cannot_be_passed_off_as_someone_elses() {
        let ((ada, ada_key), (bo, bo_key)) = (person(1), person(2));
        let start = Talk::start(&ada, &BTreeSet::from([ada_key, bo_key]), TalkKind::Pair).unwrap();
        let mut talk = Talk::new(start.body.talk);
        talk.add(vec![start], &bo);
        let mut said = talk.say(&bo, &post(&talk, "mine")).unwrap();
        // Signed again by Ada, as if she had said it.
        said.body.author = ada_key;
        let event = sign(&said.body, &ada).unwrap();
        talk.add(vec![CheckedTalk::new(event.clone()).unwrap()], &bo);
        assert!(texts(&talk).is_empty());
        let mut altered = event;
        altered.bytes[40] ^= 1;
        assert!(CheckedTalk::new(altered).is_err());
    }

    #[test]
    fn who_leaves_a_group_cannot_read_on_and_who_comes_cannot_read_back() {
        let ((ada, a), (bo, b), (cy, c)) = (person(1), person(2), person(3));
        let start = Talk::start(&ada, &BTreeSet::from([a, b]), TalkKind::Group).unwrap();
        let mut log = vec![again(&start)];
        let mut hers = Talk::new(start.body.talk);
        hers.add(vec![start], &ada);
        let mut step = |talk: &mut Talk, event: CheckedTalk| {
            log.push(again(&event));
            talk.add(vec![event], &ada);
        };
        let before = hers.say(&ada, &post(&hers, "before")).unwrap();
        step(&mut hers, before);
        let more = hers.new_key(&ada, &BTreeSet::from([a, b, c]), [0; 16]).unwrap();
        step(&mut hers, more);
        let during = hers.say(&ada, &post(&hers, "during")).unwrap();
        step(&mut hers, during);
        let mut his = Talk::new(hers.id);
        his.add(log_copy(&hers), &bo);
        let leaves = his.leave(&bo).unwrap();
        step(&mut hers, leaves);
        assert!(hers.needs_key());
        let people = hers.people.clone();
        let fresh = hers.new_key(&ada, &people, [0; 16]).unwrap();
        step(&mut hers, fresh);
        let after = hers.say(&ada, &post(&hers, "after")).unwrap();
        step(&mut hers, after);
        let seen = |who: &SecretKey| {
            let mut talk = Talk::new(hers.id);
            talk.add(log.iter().map(again).collect(), who);
            texts(&talk)
        };
        assert_eq!(seen(&ada), ["before", "during", "after"]);
        assert_eq!(seen(&bo), ["before", "during"]);
        assert_eq!(seen(&cy), ["during", "after"]);
        // Cy is not sent what was said before.
        let due: Vec<_> = hers.due_to(c).filter(|(_, b)| matches!(b.content, Content::Locked { .. })).collect();
        assert_eq!(due.len(), 2);
        // Nobody outside can put themselves in.
        let (eve, e) = person(4);
        let forged = hers.new_key(&eve, &BTreeSet::from([a, c, e]), [0; 16]).unwrap();
        hers.add(vec![forged], &ada);
        assert!(!hers.people.contains(&e));
    }

    fn log_copy(talk: &Talk) -> Vec<CheckedTalk> {
        talk.events.iter().map(|(_, event)| CheckedTalk::new(event.clone()).unwrap()).collect()
    }
}
