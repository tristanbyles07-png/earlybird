//! Letting guests into a voice channel, and being one.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, bail};
use earlybird_core::{FriendCard, GUEST_LIFETIME_MS, GuestPass, Key, PutOut, Ticket, TicketKind, now_ms};

use super::{Hub, parse_address};
use crate::guest::{Door, GuestSaid, Inside, Person, Refusal, Visit, Visiting};
use crate::wire::Frame;
use crate::{Update, lock};

/// How long to try to reach whoever made an invitation.
const PATIENCE: Duration = Duration::from_secs(40);

impl Hub {
    /// Makes an invitation to the channel we are in.
    pub(super) async fn invite_guest(self: Arc<Self>) -> Result<String> {
        let spot = lock(&self.shared.voice).mine.context("join a voice channel first")?;
        let name = {
            let node = lock(&self.shared.node);
            if !node.my_servers().contains(&spot.server) {
                bail!("only members can invite others");
            }
            node.display_name().context("choose your name first")?
        };
        let ticket = tokio::task::spawn_blocking(|| Ticket::new(TicketKind::Guest)).await??;
        self.leave_note(ticket.secret(), &ticket.seal_card(&FriendCard::new(self.me, &name))?).await?;
        let expires_ms = now_ms() + GUEST_LIFETIME_MS;
        let (server, channel) = (spot.server, spot.channel);
        let door = Door { proof: ticket.proof(), server, channel, expires_ms, shut_to: Default::default() };
        lock(&self.shared.guests).open(door, now_ms());
        Ok(ticket.text())
    }

    /// Uses someone's invitation to a call. Answers once we are let in.
    pub(super) async fn visit(self: Arc<Self>, text: String) -> Result<Visiting> {
        let ticket = tokio::task::spawn_blocking(move || Ticket::parse(TicketKind::Guest, &text)).await??;
        let missing = "no such invitation. Check each letter, or ask for a new one: they last 12 hours";
        let (note, address) = self.read_note(&ticket).await?.context(missing)?;
        let FriendCard { key, name } = ticket.open_card(&note)?;
        if key == self.me {
            bail!("that is your own invitation");
        }
        let address = address.and_then(|address| postcard::to_stdvec(&address).ok());
        let host = Person { key, name: name.clone(), address };
        let (answer, answered) = async_channel::bounded(1);
        let old = lock(&self.shared.guests).visit.replace(Visit::new(host, ticket.proof(), answer));
        self.part_from(old);
        if lock(&self.peers).contains_key(&key) {
            self.greet(&key);
        } else {
            if let Some(dial) = lock(&self.dials).get_mut(&key) {
                dial.not_before = None;
            }
            self.dial_missing();
        }
        let result = match tokio::time::timeout(PATIENCE, answered.recv()).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(anyhow!("you left before you were let in")),
            Err(_) => Err(anyhow!("{name} cannot be reached. They need to have Earlybird open")),
        };
        if result.is_err() {
            let mut board = lock(&self.shared.guests);
            if board.visit.as_ref().is_some_and(|visit| visit.proof == ticket.proof()) {
                board.visit = None;
            }
        }
        result
    }

    /// Says to someone we have just met what they need to let us in, if we are a guest or want to be one.
    pub(super) fn greet(&self, key: &Key) {
        let said = {
            let node = lock(&self.shared.node);
            let name = node.display_name().unwrap_or_default();
            let address = postcard::to_stdvec(&self.address()).unwrap_or_default();
            let board = lock(&self.shared.guests);
            let Some(visit) = &board.visit else { return };
            match &visit.inside {
                None if visit.host.key == *key => GuestSaid::Knock { proof: visit.proof, name, address },
                Some(inside) if visit.people.contains_key(key) => {
                    GuestSaid::Show { pass: inside.pass.clone(), name, address }
                }
                _ => return,
            }
        };
        self.say(key, said);
    }

    fn say(&self, key: &Key, said: GuestSaid) {
        if let Some(peer) = lock(&self.peers).get(key) {
            let _ = peer.frames.send(Frame::Guest(said));
        }
    }

    pub(super) fn on_guest(self: &Arc<Self>, from: Key, said: GuestSaid) -> Result<()> {
        match said {
            GuestSaid::Knock { proof, name, address } => {
                let answer = {
                    let node = lock(&self.shared.node);
                    let mut board = lock(&self.shared.guests);
                    match board.knock(&node, &proof, &from, now_ms()) {
                        Err(refusal) => GuestSaid::Refused(refusal),
                        Ok((server, channel, expires_ms)) => {
                            let pass = GuestPass::new(server, channel, from, &node.secret_key(), expires_ms)?;
                            let state = node.server(&server).context("no such server")?;
                            // Members need no pass, only to hear where it is.
                            if !state.members.contains_key(&from) {
                                board.show(&node, from, pass.clone(), &name, address, now_ms());
                            }
                            let place = state.channel(&channel).map_or_else(String::new, |c| c.name.clone());
                            GuestSaid::Welcome { pass, server: state.name.clone(), channel: place }
                        }
                    }
                };
                self.say(&from, answer);
                self.guests_changed();
            }
            GuestSaid::Show { pass, name, address } => {
                pass.verify()?;
                let node = lock(&self.shared.node);
                let let_in = lock(&self.shared.guests).show(&node, from, pass, &name, address, now_ms());
                drop(node);
                if let_in {
                    self.guests_changed();
                }
            }
            GuestSaid::Welcome { pass, server, channel } => {
                pass.verify()?;
                let node = lock(&self.shared.node);
                let member = node.my_servers().contains(&pass.server);
                let mut board = lock(&self.shared.guests);
                let Some(visit) = board.visit.as_mut().filter(|visit| visit.host.key == from) else { return Ok(()) };
                if pass.issuer != from || pass.guest != self.me {
                    bail!("that pass is not ours");
                }
                let short = |name: String| name.chars().filter(|c| !c.is_control()).take(100).collect();
                let place = Visiting {
                    server: pass.server,
                    channel: pass.channel,
                    server_name: short(server),
                    channel_name: short(channel),
                };
                visit.inside = Some(Inside { pass, place: place.clone() });
                if let Some(answer) = visit.answer.take() {
                    let _ = answer.try_send(Ok(place));
                }
                // On our own server we go in as ourselves.
                if member {
                    board.visit = None;
                }
                drop((board, node));
                self.changed();
            }
            GuestSaid::Refused(refusal) => {
                let mut board = lock(&self.shared.guests);
                let Some(visit) = board.visit.as_mut().filter(|visit| visit.host.key == from) else { return Ok(()) };
                if let Some(answer) = visit.answer.take() {
                    let _ = answer.try_send(Err(match refusal {
                        Refusal::Ended => anyhow!("that invitation is no longer good, ask for a new one"),
                        Refusal::Full => anyhow!("there are as many guests as fit already"),
                    }));
                }
            }
            GuestSaid::People(people) => {
                let before = {
                    let mut board = lock(&self.shared.guests);
                    let Some(visit) = board.visit.as_mut().filter(|visit| visit.inside.is_some()) else {
                        return Ok(());
                    };
                    let before = visit.people.clone();
                    visit.told(from, &self.me, people);
                    if visit.people == before {
                        return Ok(());
                    }
                    before
                };
                self.changed();
                // Those we were connected to already have not seen the pass.
                let connected: Vec<Key> = lock(&self.peers).keys().copied().collect();
                connected.iter().filter(|key| !before.contains_key(*key)).for_each(|key| self.greet(key));
                self.dial_missing();
                self.announce();
            }
            GuestSaid::PutOut(out) => {
                out.verify()?;
                if out.pass.guest == self.me {
                    let about = |visit: &mut Visit| {
                        let pass = visit.inside.as_ref().map(|inside| &inside.pass);
                        visit.people.contains_key(&from) && pass == Some(&out.pass)
                    };
                    let ours = lock(&self.shared.guests).visit.take_if(about);
                    if ours.is_some() {
                        let _ = self.updates.try_send(Update::VisitOver);
                    }
                    self.part_from(ours);
                } else {
                    self.put_out(out);
                }
            }
        }
        Ok(())
    }

    /// Puts a guest out, if whoever says so may, and lets the others know.
    pub(super) fn put_out(&self, out: PutOut) {
        let node = lock(&self.shared.node);
        let done = lock(&self.shared.guests).take_put_out(&node, out.clone(), now_ms());
        drop(node);
        if !done {
            return;
        }
        // They cannot be heard from here on. That they hear why is a kindness.
        let there = lock(&self.shared.guests).guests.contains_key(&out.pass.guest);
        if !there {
            lock(&self.shared.voice).others.remove(&out.pass.guest);
        }
        self.say(&out.pass.guest, GuestSaid::PutOut(out.clone()));
        let others: Vec<Key> = {
            let peers = lock(&self.peers);
            let node = lock(&self.shared.node);
            let state = node.server(&out.pass.server);
            let member = |key: &&Key| state.is_some_and(|state| state.members.contains_key(*key));
            peers.keys().filter(member).copied().collect()
        };
        others.iter().for_each(|key| self.say(key, GuestSaid::PutOut(out.clone())));
        self.guests_changed();
    }

    fn guests_changed(&self) {
        self.announce();
        self.tell_guests();
        self.changed();
    }

    /// Lets go of those we only knew from a call we were a guest in.
    pub(super) fn part_from(&self, visit: Option<Visit>) {
        let Some(visit) = visit else { return };
        lock(&self.shared.voice).mine.take_if(|mine| {
            let place = visit.inside.as_ref().map(|inside| &inside.place);
            place.is_some_and(|place| (place.server, place.channel) == (mine.server, mine.channel))
        });
        self.announce();
        let peers = lock(&self.peers);
        let known = lock(&self.shared.node).to_reach();
        for key in visit.people.keys().filter(|key| !known.contains(*key)) {
            if let Some(peer) = peers.get(key) {
                peer.connection.close(0u32.into(), b"left the call");
            }
        }
        drop(peers);
        self.changed();
    }

    /// Once a second: puts out guests whose time is up, ends our own visit when it is, and tells guests who is there.
    pub(super) fn check_guests(&self) {
        let over = {
            let node = lock(&self.shared.node);
            let mut board = lock(&self.shared.guests);
            let over = board.expire(&node, now_ms());
            let expired =
                |visit: &mut Visit| visit.inside.as_ref().is_some_and(|inside| inside.pass.expires_ms <= now_ms());
            (over, board.visit.take_if(expired))
        };
        if !over.0.is_empty() {
            lock(&self.shared.voice).others.retain(|key, _| !over.0.contains(key));
            self.changed();
        }
        if over.1.is_some() {
            let _ = self.updates.try_send(Update::VisitOver);
        }
        self.part_from(over.1);
        self.tell_guests();
    }

    /// Tells each guest who is in their channel, if that is ours to say and has changed.
    fn tell_guests(&self) {
        if lock(&self.shared.guests).guests.is_empty() {
            return;
        }
        let (mine, others) = {
            let voice = lock(&self.shared.voice);
            (voice.mine, voice.others.iter().map(|(key, one)| (*key, one.spot)).collect::<Vec<_>>())
        };
        let peers = lock(&self.peers);
        let node = lock(&self.shared.node);
        let mut board = lock(&self.shared.guests);
        let address = postcard::to_stdvec(&self.address()).ok();
        let mut news = Vec::new();
        for (key, guest) in &board.guests {
            let there = |server, channel| (guest.pass.server, guest.pass.channel) == (server, channel);
            let here = mine.is_some_and(|spot| there(spot.server, spot.channel));
            let mut people = Vec::new();
            if let Some(state) = node.server(&guest.pass.server).filter(|_| here || guest.pass.issuer == self.me) {
                if here {
                    people.push(Person { key: self.me, name: state.name_of(&self.me), address: address.clone() });
                }
                for (other, _) in others.iter().filter(|(who, spot)| who != key && there(spot.server, spot.channel)) {
                    people.push(match board.guests.get(other) {
                        Some(guest) => {
                            let address = Some(guest.address.clone());
                            Person { key: *other, name: guest.name.clone(), address }
                        }
                        None if state.members.contains_key(other) => {
                            Person { key: *other, name: state.name_of(other), address: node.peer_hint(other) }
                        }
                        None => continue,
                    });
                }
            }
            if people != guest.told {
                news.push((*key, people));
            }
        }
        for (key, people) in news {
            if let (Some(peer), Some(guest)) = (peers.get(&key), board.guests.get_mut(&key)) {
                let _ = peer.frames.send(Frame::Guest(GuestSaid::People(people.clone())));
                guest.told = people;
            }
        }
    }

    /// Tells a member who has just come to our channel who was put out of it.
    pub(super) fn pass_on_put_out(&self, key: &Key) {
        let outs = lock(&self.shared.guests).put_out.clone();
        outs.into_iter().for_each(|out| self.say(key, GuestSaid::PutOut(out)));
    }

    /// Whom to connect to as a guest.
    pub(super) fn to_visit(&self) -> Vec<Key> {
        let board = lock(&self.shared.guests);
        board.visit.iter().flat_map(|visit| visit.people.keys().copied()).collect()
    }

    /// Where someone we visit is, as we were told.
    pub(super) fn visited_address(&self, key: &Key) -> Option<iroh::EndpointAddr> {
        let board = lock(&self.shared.guests);
        let hint = board.visit.as_ref()?.people.get(key)?.address.clone()?;
        parse_address(&hint, key)
    }
}
