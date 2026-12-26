//! Private conversations in someone's copy, and the letters that carry them: each event of a talk is owed to each of its
//! people until they say they have it. Whoever meets them first hands it over: its author, someone else in the talk, or
//! a friend on a server they share, who holds a locked copy.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use super::Node;
use super::limits::weight;
use super::mail::Place;
use super::sync::MAX_CLOCK_SKEW_MS;
use crate::event::side_by_side;
use crate::store::Store;
use crate::talk::{About, CheckedTalk, Content, Inside, Talk, TalkBody, TalkId, TalkKind, pair_id};
use crate::{Action, EventId, Key, Power, Rank, ServerId, ServerState, SignedEvent, now_ms};

/// How much one friend may leave with us for others, and all of them together.
const MAX_HELD_EACH: usize = 8 * 1024 * 1024;
const MAX_HELD: usize = 64 * 1024 * 1024;
/// How long we hold something for someone who does not come.
pub(crate) const HOLD_MS: u64 = 30 * 24 * 60 * 60 * 1000;
/// Most events kept of a talk whose beginning has not arrived.
const MAX_WITHOUT_START: usize = 500;

/// An event of a talk on its way, and who it is for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Letter {
    pub event: SignedEvent,
    pub to: Vec<Key>,
}

/// Letters whose signatures have been checked, which takes a while and needs nothing of ours.
pub struct CheckedLetters(Vec<(CheckedTalk, Vec<Key>)>);

impl CheckedLetters {
    pub fn new(letters: Vec<Letter>) -> Self {
        Self(side_by_side(letters, |letter| Some((CheckedTalk::new(letter.event).ok()?, letter.to))))
    }
}

/// A locked copy held for someone else.
pub(crate) struct Held {
    pub from: Key,
    pub event: SignedEvent,
    pub since: u64,
}

#[derive(Default)]
pub(crate) struct Talks {
    all: BTreeMap<TalkId, Talk>,
    /// Which talk each event belongs to.
    filed: HashMap<EventId, TalkId>,
    /// What each person's events take, for the limits.
    pub(super) sizes: HashMap<Key, u64>,
    /// Who has yet to say they have an event.
    pub(super) owed: BTreeMap<EventId, BTreeSet<Key>>,
    pub(super) held: BTreeMap<EventId, Held>,
    /// Who holds a copy of ours for others, since we started.
    placed: BTreeMap<EventId, BTreeSet<Key>>,
}

/// Where something said in a talk has got to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Delivery {
    /// Who does not have all we said yet.
    pub waiting: Vec<Key>,
    /// Those of them for whom all of it waits in the mailbox.
    pub mailed: Vec<Key>,
    /// Friends who hold a locked copy for them.
    pub holders: usize,
}

impl Talks {
    pub(super) fn of_event(&self, id: &EventId) -> Option<&Talk> {
        self.all.get(self.filed.get(id)?)
    }

    pub fn open(store: &Store, me: &iroh_base::SecretKey) -> Result<Self> {
        let mut talks = Self::default();
        let mut found: BTreeMap<TalkId, Vec<CheckedTalk>> = BTreeMap::new();
        for event in store.talk_events()? {
            let Ok(event) = CheckedTalk::stored(event) else { continue };
            talks.filed.insert(event.id, event.body.talk);
            *talks.sizes.entry(event.body.author).or_default() += weight(&event.event);
            found.entry(event.body.talk).or_default().push(event);
        }
        for (id, events) in found {
            let mut talk = Talk::new(id);
            talk.add(events, me);
            talks.all.insert(id, talk);
        }
        store.forget_held(now_ms().saturating_sub(HOLD_MS))?;
        talks.held = store.held()?;
        for (event, person) in store.owed()? {
            talks.owed.entry(event).or_default().insert(person);
        }
        Ok(talks)
    }
}

impl Node {
    /// The conversations we are in, the one with the latest news first.
    pub fn talks(&self) -> Vec<TalkId> {
        let me = self.me();
        // The channels of a server that was deleted may still arrive from those who have not heard of it.
        let ended = |talk: &Talk| talk.is_channel() && talk.home().is_some_and(|home| self.is_deleted(&home));
        let open = |talk: &Talk| talk.people().contains(&me) && !talk.about().closed && !ended(talk);
        let mut mine: Vec<_> = self.talks.all.iter().filter(|(_, talk)| open(talk)).collect();
        mine.sort_by_key(|(id, talk)| (std::cmp::Reverse(talk.latest()), **id));
        mine.into_iter().map(|(id, _)| *id).collect()
    }

    /// Forgets the private channels of a server.
    pub(super) fn forget_channels_of(&mut self, server: &ServerId) -> Result<()> {
        let theirs = self.talks.all.iter().filter(|(_, talk)| talk.is_channel() && talk.home() == Some(*server));
        let theirs: BTreeSet<TalkId> = theirs.map(|(id, _)| *id).collect();
        if theirs.is_empty() {
            return Ok(());
        }
        let events: Vec<EventId> =
            self.talks.filed.iter().filter(|(_, talk)| theirs.contains(*talk)).map(|(id, _)| *id).collect();
        self.store.remove_talk_events(&events)?;
        for id in &events {
            self.talks.filed.remove(id);
            self.talks.owed.remove(id);
            self.talks.placed.remove(id);
        }
        self.talks.all.retain(|id, _| !theirs.contains(id));
        Ok(())
    }

    pub fn talk(&self, id: &TalkId) -> Option<&Talk> {
        self.talks.all.get(id)
    }

    /// Every server and conversation we belong to.
    pub(super) fn places(&self) -> impl Iterator<Item = &ServerState> {
        let ids = self.my_servers().into_iter().chain(self.talks());
        ids.filter_map(|id| self.server(&id))
    }

    pub(super) fn share_a_server(&self, people: &[&Key]) -> bool {
        let servers = self.my_servers();
        servers.iter().filter_map(|id| self.server(id)).any(|s| people.iter().all(|key| s.members.contains_key(*key)))
    }

    /// Everyone to stay in touch with: our friends, those we share a server with, and those we talk with.
    pub fn contacts(&self) -> BTreeSet<Key> {
        let mut contacts = self.people();
        contacts.extend(self.talks().iter().filter_map(|id| self.talk(id)).flat_map(|talk| talk.people()));
        contacts.remove(&self.me());
        contacts
    }

    /// The conversation with one person, or with ourselves, started if there is none yet.
    pub fn open_talk(&mut self, with: Key) -> Result<TalkId> {
        let me = self.me();
        let people = BTreeSet::from([me, with]);
        let id = pair_id(&people);
        if self.talk(&id).is_none_or(|talk| !talk.people().contains(&me)) {
            ensure!(
                with == me || self.people().contains(&with),
                "you are not friends, and do not share a server any more"
            );
            let start = Talk::start(&self.secret, &people, TalkKind::Pair)?;
            self.file(vec![start])?;
        }
        Ok(id)
    }

    /// Starts a group. With a `home`, it is shown with that server.
    pub fn start_group(&mut self, name: &str, with: &[Key], home: Option<ServerId>) -> Result<TalkId> {
        let mut people: BTreeSet<Key> = with.iter().copied().collect();
        ensure!(people.is_subset(&self.people()), "you can only add friends and people on your servers");
        ensure!(!people.is_empty(), "pick someone to add");
        people.insert(self.me());
        let start = Talk::start(&self.secret, &people, TalkKind::Group)?;
        let id = start.body.talk;
        self.file(vec![start])?;
        self.describe(id, About { name: name.trim().to_owned(), home, ..About::default() })?;
        Ok(id)
    }

    fn describe(&mut self, talk: TalkId, mut about: About) -> Result<()> {
        if !about.name.is_empty() {
            crate::state::valid_name(&about.name)?;
        }
        let names = self.server(&talk).map(|s| s.names.iter().map(|(key, name)| (*key, name.clone())).collect());
        about.names = names.unwrap_or_default();
        self.say(talk, &Inside::About(about))?;
        Ok(())
    }

    /// Adds a channel to a server that only the people with one of these roles, and the admins, can read.
    pub fn start_channel(&mut self, server: ServerId, name: &str, follows: Vec<EventId>) -> Result<TalkId> {
        crate::state::valid_name(name)?;
        let state = self.server(&server).context("no such server")?;
        ensure!(state.may(&self.me(), Power::Channels, now_ms()), "you may not add channels");
        ensure!(!follows.is_empty() && follows.iter().all(|id| state.role(id).is_some()), "pick a role");
        let people = self.with_roles(&server, &follows).context("no such server")?;
        ensure!(people.contains(&self.me()), "you do not have that role yourself");
        let start = Talk::start(&self.secret, &people, TalkKind::Channel)?;
        let id = start.body.talk;
        self.file(vec![start])?;
        self.describe(id, About { name: name.trim().to_owned(), home: Some(server), follows, ..About::default() })?;
        Ok(id)
    }

    /// Everyone with one of these roles now, and the admins. Nothing if we are not on that server.
    fn with_roles(&self, server: &ServerId, roles: &[EventId]) -> Option<BTreeSet<Key>> {
        let state = self.server(server).filter(|s| s.members.contains_key(&self.me()))?;
        let now = now_ms();
        let has = |who: &Key| state.roles_of(who, now).any(|role| roles.contains(&role.id));
        Some(state.members.values().filter(|m| m.rank >= Rank::Admin || has(&m.key)).map(|m| m.key).collect())
    }

    /// Who should be in a channel for some roles, if that is not who is in it.
    fn due_in(&self, id: &TalkId) -> Option<BTreeSet<Key>> {
        let talk = self.talk(id).filter(|talk| talk.is_channel() && !talk.follows().is_empty())?;
        self.with_roles(&talk.home()?, talk.follows()).filter(|people| people != talk.people())
    }

    /// Brings the people of our servers' private channels in line with their roles. That is for admins to do: they are
    /// in all of them. Returns whether anything changed.
    pub fn tend_channels(&mut self) -> Result<bool> {
        let me = self.me();
        let mut changed = false;
        for id in self.talks() {
            let Some(people) = self.due_in(&id) else { continue };
            let home = self.talk(&id).and_then(Talk::home);
            let admin = home.and_then(|home| self.server(&home)?.rank_of(&me)) >= Some(Rank::Admin);
            if admin && people.contains(&me) {
                self.set_people(id, &people)?;
                changed = true;
            }
        }
        Ok(changed)
    }

    /// Gives a talk a new key, for these people and nobody else.
    fn set_people(&mut self, id: TalkId, people: &BTreeSet<Key>) -> Result<()> {
        let old = self.talk(&id).context("no such conversation")?;
        let more: Vec<Key> = people.difference(old.people()).copied().collect();
        let about = old.about().clone();
        let key = old.new_key(&self.secret, people, [0; 16])?;
        self.file(vec![key])?;
        for person in &more {
            self.owe_all(&id, person)?;
        }
        // Those who came cannot read what it was called before.
        if more.is_empty() { Ok(()) } else { self.describe(id, about) }
    }

    /// Whether we may rename or remove a private channel.
    pub fn may_run(&self, channel: &Talk) -> bool {
        let home = channel.home().and_then(|home| self.server(&home));
        home.is_some_and(|state| state.may(&self.me(), Power::Channels, now_ms()))
    }

    /// Puts a private channel away for everyone in it.
    pub fn close_channel(&mut self, talk: TalkId) -> Result<()> {
        let old = self.talk(&talk).context("no such channel")?;
        ensure!(old.is_channel(), "only channels can be removed");
        ensure!(self.may_run(old), "you may not remove channels");
        let about = About { closed: true, ..old.about().clone() };
        self.describe(talk, about)
    }

    pub fn rename_group(&mut self, talk: TalkId, name: &str) -> Result<()> {
        let old = self.talk(&talk).context("no such conversation")?;
        ensure!(!old.is_pair(), "only groups have names");
        ensure!(!old.is_channel() || self.may_run(old), "you may not change channels");
        let about = About { name: name.trim().to_owned(), ..old.about().clone() };
        self.describe(talk, about)
    }

    /// Adds people to a group. They can read what is said from now on.
    pub fn add_to_group(&mut self, talk: TalkId, more: &[Key]) -> Result<()> {
        let old = self.talk(&talk).context("no such conversation")?;
        ensure!(!old.is_pair(), "start a group instead: nobody can be added to a conversation of two");
        ensure!(!old.is_channel(), "give them the role instead");
        let known = self.people();
        ensure!(more.iter().all(|key| known.contains(key)), "you can only add friends and people on your servers");
        let mut people = old.people().clone();
        ensure!(people.contains(&self.me()), "you are not in that group");
        people.extend(more);
        self.set_people(talk, &people)
    }

    pub fn leave_group(&mut self, talk: TalkId) -> Result<()> {
        let old = self.talk(&talk).context("no such conversation")?;
        ensure!(!old.is_channel(), "this channel goes with your role: ask an admin to take that away");
        let leave = old.leave(&self.secret)?;
        self.file(vec![leave])?;
        Ok(())
    }

    /// Says something in a talk, making a new key first if someone has left.
    pub(super) fn say(&mut self, talk: TalkId, inside: &Inside) -> Result<SignedEvent> {
        // Nobody whose role is over should be able to read this.
        if let Some(people) = self.due_in(&talk) {
            ensure!(people.contains(&self.me()), "you no longer have a role for this channel");
            self.set_people(talk, &people)?;
        }
        let one = self.talk(&talk).context("no such conversation")?;
        if one.needs_key() && one.people().contains(&self.me()) {
            let key = one.new_key(&self.secret, one.people(), [0; 16])?;
            self.file(vec![key])?;
        }
        let said = self.talk(&talk).context("no such conversation")?.say(&self.secret, inside)?;
        let event = said.event.clone();
        self.file(vec![said])?;
        Ok(event)
    }

    pub(super) fn act_in_talk(&mut self, talk: TalkId, action: Action) -> Result<SignedEvent> {
        self.say(talk, &Inside::Act(action))
    }

    /// Keeps events of talks, and owes them to the others there.
    fn file(&mut self, events: Vec<CheckedTalk>) -> Result<()> {
        let me = self.me();
        self.store.add_talk_events(events.iter().map(|e| (&e.id, &e.event)))?;
        let mut by_talk: BTreeMap<TalkId, Vec<CheckedTalk>> = BTreeMap::new();
        for event in events {
            self.talks.filed.insert(event.id, event.body.talk);
            *self.talks.sizes.entry(event.body.author).or_default() += weight(&event.event);
            by_talk.entry(event.body.talk).or_default().push(event);
        }
        let mut owed = Vec::new();
        for (id, events) in by_talk {
            let new: Vec<(EventId, Key)> = events.iter().map(|e| (e.id, e.body.author)).collect();
            let talk = self.talks.all.entry(id).or_insert_with(|| Talk::new(id));
            // Those who are put out are told so.
            let put_out: BTreeSet<Key> = talk.people().clone();
            let last = events.iter().rposition(|e| matches!(e.body.content, Content::Keys { .. }));
            talk.add(events, &self.secret);
            let put_out: Vec<Key> = put_out.difference(talk.people()).copied().collect();
            for (n, (event, author)) in new.into_iter().enumerate() {
                let told = put_out.iter().filter(|_| Some(n) == last);
                let others = talk.people().iter().chain(told).filter(|key| **key != me && **key != author);
                owed.extend(others.map(|key| (event, *key)));
            }
        }
        self.owe(&owed)?;
        self.dress_talks();
        Ok(())
    }

    fn owe(&mut self, owed: &[(EventId, Key)]) -> Result<()> {
        self.store.owe(owed, now_ms())?;
        for (event, person) in owed {
            self.talks.owed.entry(*event).or_default().insert(*person);
        }
        Ok(())
    }

    fn owe_all(&mut self, talk: &TalkId, person: &Key) -> Result<()> {
        let all = self.talk(talk).map_or_else(Vec::new, |t| t.due_to(*person).map(|(id, _)| (*id, *person)).collect());
        self.owe(&all)
    }

    /// Gives the people in talks the names, pictures and birds they go by on servers, or as our friends.
    pub(super) fn dress_talks(&mut self) {
        let mut looks = BTreeMap::new();
        let known: BTreeSet<Key> = self.talks.all.values().flat_map(|talk| talk.people()).copied().collect();
        let servers = self.my_servers();
        for key in known {
            let found = servers.iter().filter_map(|id| self.server(id)).find(|s| s.members.contains_key(&key));
            let friend =
                || self.friend(&key).map(|f| (f.look.name.clone(), f.look.pictures, self.bird_of_friend(&key)));
            looks.insert(key, found.map(|s| (s.name_of(&key), s.pictures_of(&key), s.bird_of(&key))).or_else(friend));
        }
        let mine = self.display_name().map(|name| (name, self.my_pictures(), self.my_bird()));
        looks.insert(self.me(), mine);
        for talk in self.talks.all.values_mut() {
            for key in talk.people().clone() {
                if let Some((name, pictures, bird)) = looks.get(&key).cloned().flatten() {
                    talk.state.names.insert(key, name);
                    talk.state.pictures.insert(key, pictures);
                    match bird {
                        Some(bird) => talk.state.birds.insert(key, bird),
                        None => talk.state.birds.remove(&key),
                    };
                } else if let Some(name) = talk.known_name(&key).map(str::to_owned) {
                    talk.state.names.insert(key, name);
                }
            }
        }
    }

    /// What to hand to `peer` now: what they are owed, and what they could hold for people who are not `online`.
    /// Nothing in `sent`, which they were handed already.
    pub fn letters_for(&self, peer: &Key, online: &BTreeSet<Key>, sent: &BTreeSet<EventId>) -> Vec<(EventId, Letter)> {
        let me = self.me();
        let mut letters = Vec::new();
        for (id, owed) in self.talks.owed.iter().filter(|(id, _)| !sent.contains(*id)) {
            let talk = self.talks.filed.get(id).and_then(|talk| self.talks.all.get(talk));
            let own = talk.and_then(|talk| Some((talk.events.place(id)?.0, talk.events.event(id)?)));
            let to = if owed.contains(peer) {
                vec![*peer]
            } else if own.is_some() && !self.talks.placed.get(id).is_some_and(|held| held.contains(peer)) {
                // What we hold for others goes to them only, or it would never stop travelling.
                let away = owed.iter().filter(|who| !online.contains(*who));
                away.filter(|who| self.share_a_server(&[&me, peer, who])).copied().collect()
            } else {
                Vec::new()
            };
            let event = own.or_else(|| Some((0, &self.talks.held.get(id)?.event)));
            if let Some((ts, event)) = event.filter(|_| !to.is_empty()) {
                letters.push((ts, *id, Letter { event: event.clone(), to }));
            }
        }
        letters.sort_by_key(|(ts, id, _)| (*ts, *id));
        letters.into_iter().map(|(_, id, letter)| (id, letter)).collect()
    }

    /// Takes letters from a peer. Returns those to thank them for, and whether any was new to us.
    pub fn take_letters(&mut self, from: Key, letters: CheckedLetters) -> Result<(Vec<EventId>, bool)> {
        let me = self.me();
        let (known, contacts) = (self.people(), self.contacts());
        if !contacts.contains(&from) || self.is_full() {
            return Ok((Vec::new(), false));
        }
        let latest_allowed = now_ms() + MAX_CLOCK_SKEW_MS;
        let (mut got, mut new) = (Vec::new(), Vec::new());
        for (event, to) in letters.0 {
            let CheckedTalk { id, body: TalkBody { talk, author, ts, .. }, .. } = &event;
            if to.contains(&me) {
                let filed = self.talks.filed.contains_key(id);
                if !filed && !self.takes_letter(*author, contacts.contains(author), *ts, &event.event) {
                    // Not thanked for, so that it comes again.
                    continue;
                }
                // Thanked for even if we do not want it, or it would keep coming.
                got.push(*id);
                let there = self.talks.all.get(talk);
                let expected = there.is_some_and(|talk| talk.people().contains(&me)) || known.contains(author);
                let started = there.is_none_or(|t| !t.people().is_empty() || t.events.len() < MAX_WITHOUT_START);
                let ours = author == &me;
                if *ts <= latest_allowed && (expected || ours) && started && !filed {
                    new.push(event);
                }
            } else if self.hold(from, event.id, event.event, &to)? {
                got.push(event.id);
            }
        }
        new.sort_by_key(|event| event.id);
        new.dedup_by_key(|event| event.id);
        let any = !new.is_empty();
        self.file(new)?;
        Ok((got, any))
    }

    /// Holds a locked copy for people on a server that we, they and whoever gave it to us are all on.
    fn hold(&mut self, from: Key, id: EventId, event: SignedEvent, to: &[Key]) -> Result<bool> {
        let me = self.me();
        let to: Vec<(EventId, Key)> = to
            .iter()
            .filter(|who| **who != from && self.share_a_server(&[&me, &from, who]))
            .map(|who| (id, *who))
            .collect();
        let size = event.bytes.len() + event.sig.len();
        let held = |whose: Option<Key>| -> usize {
            let theirs = self.talks.held.values().filter(|held| whose.is_none_or(|key| held.from == key));
            theirs.map(|held| held.event.bytes.len() + held.event.sig.len()).sum()
        };
        if to.is_empty() || self.talks.filed.contains_key(&id) {
            return Ok(false);
        }
        if !self.talks.held.contains_key(&id) {
            if held(Some(from)) + size > MAX_HELD_EACH || held(None) + size > MAX_HELD {
                return Ok(false);
            }
            let held = Held { from, event, since: now_ms() };
            self.store.hold(&id, &held)?;
            self.talks.held.insert(id, held);
        }
        self.owe(&to)?;
        Ok(true)
    }

    /// `peer` says they have these, for themselves or to hold.
    pub fn letters_arrived(&mut self, peer: &Key, ids: &[EventId]) -> Result<()> {
        let mut done = Vec::new();
        for id in ids {
            let Some(owed) = self.talks.owed.get_mut(id) else { continue };
            if !owed.remove(peer) {
                self.talks.placed.entry(*id).or_default().insert(*peer);
                continue;
            }
            done.push(*id);
            if owed.is_empty() {
                self.talks.owed.remove(id);
                self.talks.placed.remove(id);
                if self.talks.held.remove(id).is_some() {
                    self.store.let_go(id)?;
                }
            }
        }
        self.store.owe_no_more(peer, &done)
    }

    /// For each talk with `peer`, how many events of theirs we have. If that is fewer than they think, we have lost some:
    /// this copy may be new, and the person back from a backup.
    pub fn talk_counts(&self, peer: &Key) -> Vec<(TalkId, u64)> {
        let shared = self.talks().into_iter().filter_map(|id| Some((id, self.talk(&id)?)));
        let shared = shared.filter(|(_, talk)| talk.people().contains(peer));
        shared.map(|(id, talk)| (id, talk.count_of(peer))).collect()
    }

    /// Owes everything again to a peer who has lost some of it. Returns whether they had.
    pub fn check_counts(&mut self, peer: &Key, theirs: &[(TalkId, u64)]) -> Result<bool> {
        let me = self.me();
        let mut lost = Vec::new();
        for id in self.talks() {
            let Some(talk) = self.talk(&id).filter(|talk| talk.people().contains(peer)) else { continue };
            let have = theirs.iter().find(|(theirs, _)| *theirs == id).map_or(0, |(_, have)| *have);
            // Nearly always they have it all, and there is nothing to count.
            if have >= talk.count_of(&me) {
                continue;
            }
            let arrived = |event: &EventId| !self.talks.owed.get(event).is_some_and(|owed| owed.contains(peer));
            let expected = talk.due_to(*peer).filter(|(event, body)| body.author == me && arrived(event)).count();
            if have < expected as u64 {
                lost.push(id);
            }
        }
        lost.iter().try_for_each(|talk| self.owe_all(talk, peer))?;
        Ok(!lost.is_empty())
    }

    /// Who does not have what we said in a talk yet.
    pub fn delivery(&self, talk: &TalkId) -> Delivery {
        let (mut waiting, mut unmailed, mut holders) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
        let me = self.me();
        let Some(one) = self.talk(talk) else { return Delivery::default() };
        for (id, owed) in &self.talks.owed {
            let ours = one.events.body(id);
            if ours.is_some_and(|body| body.author == me && matches!(body.content, Content::Locked { .. })) {
                for who in owed {
                    match self.mail.place(id, who) {
                        Place::Collected => continue,
                        Place::Waiting => {}
                        Place::Nowhere => _ = unmailed.insert(*who),
                    }
                    waiting.insert(*who);
                }
                holders.extend(self.talks.placed.get(id).into_iter().flatten().copied());
            }
        }
        let mailed = waiting.difference(&unmailed).copied().collect();
        Delivery { waiting: waiting.into_iter().collect(), mailed, holders: holders.len() }
    }
}
