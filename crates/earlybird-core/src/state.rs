//! The rules. A server is whatever you get by replaying its events in
//! (time, id) order, so members holding the same events see the same server.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, bail, ensure};

use crate::{Action, Body, EventId, Invite, Key, ServerId};

pub const MAX_NAME_CHARS: usize = 32;
pub const MAX_TEXT_CHARS: usize = 4000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Member,
    Admin,
    Owner,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub key: Key,
    pub role: Role,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelKind {
    /// Holds messages.
    Text,
    /// Holds whoever is talking right now. Nothing said there is kept.
    Voice,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Channel {
    pub id: EventId,
    pub name: String,
    pub kind: ChannelKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub id: EventId,
    pub author: Key,
    pub ts: u64,
    pub text: String,
    pub edited: bool,
    pub reply_to: Option<EventId>,
    pub reactions: BTreeMap<String, BTreeSet<Key>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerState {
    pub id: ServerId,
    pub name: String,
    pub channels: Vec<Channel>,
    pub members: BTreeMap<Key, Member>,
    pub banned: BTreeSet<Key>,
    /// When each removed person was last removed.
    pub removed: BTreeMap<Key, u64>,
    /// Last chosen name of everyone who has ever been a member.
    pub names: BTreeMap<Key, String>,
    messages: BTreeMap<EventId, Vec<Message>>,
    /// Where each message is: its channel and time, its place in that list.
    placed: BTreeMap<EventId, (EventId, u64)>,
}

impl ServerState {
    pub(crate) fn new(id: ServerId) -> Self {
        Self { id, ..Default::default() }
    }

    pub fn channel(&self, id: &EventId) -> Option<&Channel> {
        self.channels.iter().find(|c| c.id == *id)
    }

    pub fn channels_of(&self, kind: ChannelKind) -> impl Iterator<Item = &Channel> {
        self.channels.iter().filter(move |c| c.kind == kind)
    }

    pub fn messages(&self, channel: &EventId) -> &[Message] {
        self.messages.get(channel).map_or(&[], Vec::as_slice)
    }

    pub fn message(&self, id: &EventId) -> Option<&Message> {
        let (channel, ts) = *self.placed.get(id)?;
        let list = self.messages(&channel);
        let at = list.binary_search_by_key(&(ts, *id), |m| (m.ts, m.id)).ok()?;
        list.get(at)
    }

    pub fn name_of(&self, key: &Key) -> String {
        self.names.get(key).cloned().unwrap_or_else(|| crate::short(key))
    }

    pub fn role_of(&self, key: &Key) -> Option<Role> {
        self.members.get(key).map(|m| m.role)
    }

    /// False if `who` was removed since `invite` was made.
    pub fn still_good_for(&self, invite: &Invite, who: &Key) -> bool {
        self.removed.get(who).is_none_or(|at| invite.issued_ms > *at)
    }

    /// True once the first event has been applied.
    pub fn is_founded(&self) -> bool {
        !self.members.is_empty() || !self.name.is_empty()
    }

    /// May `body` be applied now? Used both when replaying and before signing.
    pub fn check(&self, id: &EventId, body: &Body) -> Result<()> {
        if let Action::CreateServer { name, display_name } = &body.action {
            ensure!(*id == self.id && !self.is_founded(), "not this server's first event");
            valid_name(name)?;
            return valid_name(display_name);
        }
        ensure!(self.is_founded(), "the server's first event is missing");
        ensure!(body.server == Some(self.id), "event belongs to another server");
        let author = &body.author;
        if let Action::Join { invite, display_name } = &body.action {
            ensure!(!self.banned.contains(author), "you are banned from this server");
            ensure!(invite.server == self.id, "invite is for another server");
            invite.verify()?;
            ensure!(self.members.contains_key(&invite.issuer), "whoever invited you has left");
            ensure!(body.ts <= invite.expires_ms, "the invite has expired");
            ensure!(self.still_good_for(invite, author), "you were removed after that invite was made");
            return valid_name(display_name);
        }
        let Some(role) = self.role_of(author) else { bail!("you are not a member") };
        match &body.action {
            Action::CreateServer { .. } | Action::Join { .. } => unreachable!("handled above"),
            Action::CreateChannel { name } => self.check_new_channel(role, name, ChannelKind::Text)?,
            Action::CreateVoiceChannel { name } => self.check_new_channel(role, name, ChannelKind::Voice)?,
            Action::Post { channel, text, .. } => {
                ensure!(self.channel(channel).is_some_and(|c| c.kind == ChannelKind::Text), "no such channel");
                valid_text(text)?;
            }
            Action::Edit { target, text } => {
                ensure!(self.message(target).is_some_and(|m| m.author == *author), "not your message");
                valid_text(text)?;
            }
            Action::Delete { target } => {
                let Some(message) = self.message(target) else { bail!("no such message") };
                ensure!(message.author == *author || role >= Role::Admin, "not your message");
            }
            Action::React { target, emoji, .. } => {
                ensure!(self.message(target).is_some(), "no such message");
                ensure!(!emoji.is_empty() && emoji.len() <= 32, "not an emoji");
            }
            Action::SetName { display_name } => valid_name(display_name)?,
            Action::Remove { member, .. } => {
                ensure!(role >= Role::Admin, "only admins can remove members");
                ensure!(member != author, "you cannot remove yourself");
                ensure!(self.role_of(member).is_none_or(|r| r < role), "they outrank you");
            }
            Action::Unban { .. } => ensure!(role >= Role::Admin, "only admins can unban"),
            Action::SetAdmin { member, .. } => {
                ensure!(role == Role::Owner, "only the owner can choose admins");
                ensure!(member != author && self.members.contains_key(member), "no such member");
            }
            Action::Leave => ensure!(role != Role::Owner, "the owner cannot leave"),
        }
        Ok(())
    }

    /// Applies an event that passed `check`.
    pub(crate) fn apply(&mut self, id: EventId, body: &Body) {
        let author = body.author;
        match &body.action {
            Action::CreateServer { name, display_name } => {
                self.name = name.trim().to_owned();
                self.members.insert(author, Member { key: author, role: Role::Owner });
                self.names.insert(author, display_name.trim().to_owned());
            }
            Action::Join { display_name, .. } => {
                self.members.entry(author).or_insert(Member { key: author, role: Role::Member });
                self.names.insert(author, display_name.trim().to_owned());
            }
            Action::CreateChannel { name } => self.add_channel(id, name, ChannelKind::Text),
            Action::CreateVoiceChannel { name } => self.add_channel(id, name, ChannelKind::Voice),
            Action::Post { channel, text, reply_to } => {
                self.placed.insert(id, (*channel, body.ts));
                self.messages.entry(*channel).or_default().push(Message {
                    id,
                    author,
                    ts: body.ts,
                    text: text.clone(),
                    edited: false,
                    reply_to: *reply_to,
                    reactions: BTreeMap::new(),
                });
            }
            Action::Edit { target, text } => self.with_message(target, |m| {
                m.text = text.clone();
                m.edited = true;
            }),
            Action::Delete { target } => {
                if let Some((channel, _)) = self.placed.remove(target) {
                    self.messages.entry(channel).or_default().retain(|m| m.id != *target);
                }
            }
            Action::React { target, emoji, on } => self.with_message(target, |m| {
                let who = m.reactions.entry(emoji.clone()).or_default();
                if *on {
                    who.insert(author)
                } else {
                    who.remove(&author)
                };
                if who.is_empty() {
                    m.reactions.remove(emoji);
                }
            }),
            Action::SetName { display_name } => {
                self.names.insert(author, display_name.trim().to_owned());
            }
            Action::Remove { member, ban, .. } => {
                self.members.remove(member);
                self.removed.insert(*member, body.ts);
                if *ban {
                    self.banned.insert(*member);
                }
            }
            Action::Unban { member } => {
                self.banned.remove(member);
            }
            Action::SetAdmin { member, admin } => {
                if let Some(m) = self.members.get_mut(member) {
                    m.role = if *admin { Role::Admin } else { Role::Member };
                }
            }
            Action::Leave => {
                self.members.remove(&author);
            }
        }
    }

    fn check_new_channel(&self, role: Role, name: &str, kind: ChannelKind) -> Result<()> {
        ensure!(role >= Role::Admin, "only admins can add channels");
        valid_name(name)?;
        ensure!(
            !self.channels_of(kind).any(|c| c.name.eq_ignore_ascii_case(name.trim())),
            "that channel already exists"
        );
        Ok(())
    }

    fn add_channel(&mut self, id: EventId, name: &str, kind: ChannelKind) {
        self.channels.push(Channel { id, name: name.trim().to_owned(), kind });
    }

    fn with_message(&mut self, id: &EventId, change: impl FnOnce(&mut Message)) {
        let Some(&(channel, ts)) = self.placed.get(id) else { return };
        let list = self.messages.entry(channel).or_default();
        if let Ok(at) = list.binary_search_by_key(&(ts, *id), |m| (m.ts, m.id))
            && let Some(m) = list.get_mut(at)
        {
            change(m);
        }
    }
}

fn valid_name(name: &str) -> Result<()> {
    let name = name.trim();
    ensure!(!name.is_empty(), "a name is needed");
    ensure!(name.chars().count() <= MAX_NAME_CHARS, "that name is too long");
    ensure!(!name.chars().any(char::is_control), "that name has characters that cannot be shown");
    Ok(())
}

fn valid_text(text: &str) -> Result<()> {
    ensure!(!text.trim().is_empty(), "the message is empty");
    ensure!(text.chars().count() <= MAX_TEXT_CHARS, "the message is too long");
    Ok(())
}

/// A removal event's position, its target and the last event number it honours.
type Removal = ((u64, EventId), Key, u64);

/// Replays `events`, which must be sorted by (ts, id).
pub(crate) fn replay(server: ServerId, events: &[(EventId, &Body)]) -> ServerState {
    let mut removals: Vec<Removal> = Vec::new();
    // A removal changes which earlier events count, so repeat until the set of
    // accepted removals stops changing.
    for _ in 0..8 {
        let mut state = ServerState::new(server);
        let mut found = Vec::new();
        for (id, body) in events {
            let at = (body.ts, *id);
            let backdated = removals
                .iter()
                .any(|(removed_at, who, after)| *who == body.author && body.seq > *after && at < *removed_at);
            if backdated || state.check(id, body).is_err() {
                continue;
            }
            if let Action::Remove { member, after_seq, .. } = body.action {
                found.push((at, member, after_seq));
            }
            state.apply(*id, body);
        }
        if found == removals {
            return state;
        }
        removals = found;
    }
    let mut state = ServerState::new(server);
    for (id, body) in events {
        if state.check(id, body).is_ok() {
            state.apply(*id, body);
        }
    }
    state
}
