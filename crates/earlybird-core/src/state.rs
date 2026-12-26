//! The rules. A server is whatever you get by replaying its events in
//! (time, id) order, so members holding the same events see the same server.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use anyhow::{Result, bail, ensure};

use crate::asset::{MAX_ASSETS, MAX_EMOJI_BYTES, files_in};
use crate::automod::{FLOOD_COUNT, FLOOD_MS};
use crate::event::Removal;
use crate::role::MAX_ROLES;
use crate::{
    Action, Asset, AssetKind, AutoMod, Bird, Body, EventId, Gathering, Invite, Key, PictureId, Pictures, Power, Role,
    RoleInfo, ServerId, Tag, valid_asset_name,
};

/// Longest name and description of something planned, how long it may last, and how many may be ahead.
const MAX_PLAN_CHARS: usize = 80;
const MAX_ABOUT_CHARS: usize = 1000;
const MAX_LASTS_MS: u64 = 14 * 24 * 60 * 60 * 1000;
const MAX_AHEAD: usize = 100;

/// Longest reason for removing someone, and longest rules.
pub const MAX_WHY_CHARS: usize = 200;
pub const MAX_RULES_CHARS: usize = 4000;
/// Most messages one can answer at once.
pub const MAX_REPLIES: usize = 5;
/// Pinned messages in one channel.
const MAX_PINS: usize = 50;
/// How long before the start of something its channel opens, for whoever is early.
pub const EARLY_MS: u64 = 15 * 60 * 1000;

pub const MAX_NAME_CHARS: usize = 32;
pub const MAX_TEXT_CHARS: usize = 4000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rank {
    Member,
    Admin,
    Owner,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub key: Key,
    pub rank: Rank,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelKind {
    /// Holds messages.
    Text,
    /// Holds whoever is talking right now. Nothing said there is kept.
    Voice,
    /// Holds what follows from one message.
    Thread,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Channel {
    pub id: EventId,
    pub name: String,
    pub kind: ChannelKind,
    /// What was planned, if it is open only then.
    pub gathering: Option<EventId>,
    /// Where a thread started: its channel and message.
    pub from: Option<(EventId, EventId)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub id: EventId,
    pub author: Key,
    pub ts: u64,
    pub text: String,
    pub edited: bool,
    /// The messages it answers.
    pub replies: Vec<EventId>,
    pub reactions: BTreeMap<String, BTreeSet<Key>>,
}

/// Something planned, and who is coming.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scheduled {
    pub id: EventId,
    pub by: Key,
    pub plan: Gathering,
    pub going: BTreeSet<Key>,
}

/// That an owner ended a server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deleted {
    pub by: Key,
    /// Who was on it then. They are the ones to tell.
    pub people: BTreeSet<Key>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerState {
    pub id: ServerId,
    pub name: String,
    /// Nobody is on it any more, and nothing is left of it but its name and who was told to go.
    pub deleted: Option<Deleted>,
    pub channels: Vec<Channel>,
    pub members: BTreeMap<Key, Member>,
    pub banned: BTreeSet<Key>,
    /// When each removed person was last removed.
    pub removed: BTreeMap<Key, u64>,
    /// Why, for those who were told.
    pub reasons: BTreeMap<Key, String>,
    /// Last chosen name of everyone who has ever been a member.
    pub names: BTreeMap<Key, String>,
    /// The pictures of everyone who has ever chosen any.
    pub pictures: BTreeMap<Key, Pictures>,
    /// The bird of everyone who has ever chosen one.
    pub birds: BTreeMap<Key, Bird>,
    /// Emoji, stickers and sounds, oldest first.
    pub assets: Vec<Asset>,
    /// What is planned, and what was.
    pub scheduled: Vec<Scheduled>,
    pub automod: AutoMod,
    /// The first ones first.
    pub roles: Vec<Role>,
    pub about: String,
    pub rules: String,
    /// The number of the view that was chosen for it, as it was sent.
    pub view: Option<u8>,
    /// The channel and id of each pinned message, the one pinned last at the end.
    pinned: Vec<(EventId, EventId)>,
    /// Files that messages and reactions show.
    shown: BTreeSet<PictureId>,
    messages: BTreeMap<EventId, Vec<Message>>,
    /// Where each message is: its channel and time, its place in that list.
    placed: HashMap<EventId, (EventId, u64)>,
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

    /// Messages in any channel since then.
    pub(crate) fn recent_messages(&self, since: u64) -> impl Iterator<Item = &Message> {
        self.messages.values().flat_map(move |all| all.iter().rev().take_while(move |message| message.ts > since))
    }

    pub fn message(&self, id: &EventId) -> Option<&Message> {
        let (channel, at) = self.find(id)?;
        self.messages(&channel).get(at)
    }

    /// What is pinned in a channel, the one pinned last first.
    pub fn pinned(&self, channel: &EventId) -> impl Iterator<Item = &Message> {
        let here = self.pinned.iter().rev().filter(move |(there, _)| there == channel);
        here.filter_map(|(_, id)| self.message(id))
    }

    pub fn is_pinned(&self, message: &EventId) -> bool {
        self.pinned.iter().any(|(_, id)| id == message)
    }

    /// In a private conversation everyone may pin, on a server those who look after messages.
    pub fn may_pin(&self, who: &Key, channel: &EventId, at_ms: u64) -> bool {
        *channel == self.id || self.may(who, Power::Messages, at_ms)
    }

    /// Which channel a message is in, and where in it.
    fn find(&self, id: &EventId) -> Option<(EventId, usize)> {
        let (channel, ts) = *self.placed.get(id)?;
        let at = self.messages(&channel).binary_search_by_key(&(ts, *id), |m| (m.ts, m.id)).ok()?;
        Some((channel, at))
    }

    pub fn name_of(&self, key: &Key) -> String {
        self.names.get(key).cloned().unwrap_or_else(|| crate::short(key))
    }

    /// What follows the `@`.
    pub fn name_tagged(&self, tag: &Tag) -> String {
        match tag {
            Tag::Person(key) => self.name_of(key),
            Tag::Everyone => "everyone".to_owned(),
        }
    }

    pub fn pictures_of(&self, key: &Key) -> Pictures {
        self.pictures.get(key).copied().unwrap_or_default()
    }

    /// None, if they never chose one.
    pub fn bird_of(&self, key: &Key) -> Option<Bird> {
        self.birds.get(key).copied()
    }

    pub fn assets_of(&self, kind: AssetKind) -> impl Iterator<Item = &Asset> {
        self.assets.iter().filter(move |asset| asset.kind == kind)
    }

    /// Every file it takes to show this server: people's pictures, what admins added, and what messages show.
    pub fn files(&self) -> impl Iterator<Item = PictureId> {
        let theirs = self.pictures.values().flat_map(Pictures::ids);
        theirs.chain(self.assets.iter().map(|asset| asset.file)).chain(self.shown.iter().copied())
    }

    pub fn rank_of(&self, key: &Key) -> Option<Rank> {
        self.members.get(key).map(|m| m.rank)
    }

    /// The roles someone has at that time, the first ones first.
    pub fn roles_of(&self, who: &Key, at_ms: u64) -> impl Iterator<Item = &Role> {
        self.roles.iter().filter(move |role| role.is_held_by(who, at_ms))
    }

    /// All that someone may do at that time, a bit for each power.
    fn powers_of(&self, who: &Key, at_ms: u64) -> u32 {
        if self.rank_of(who) >= Some(Rank::Admin) {
            return u32::MAX;
        }
        self.roles_of(who, at_ms).fold(0, |all, role| all | role.info.powers)
    }

    pub fn may(&self, who: &Key, power: Power, at_ms: u64) -> bool {
        self.powers_of(who, at_ms) & power.bit() != 0
    }

    /// Whether `who` may make, change, give or take away a role like this one: only if it allows nothing that they may
    /// not do themselves.
    pub fn may_handle(&self, who: &Key, role: &RoleInfo, at_ms: u64) -> bool {
        self.may(who, Power::Roles, at_ms) && role.powers & !self.powers_of(who, at_ms) == 0
    }

    fn check_role(&self, author: &Key, role: &EventId, ts: u64) -> Result<()> {
        let Some(role) = self.role(role) else { bail!("that role is gone") };
        ensure!(self.may_handle(author, &role.info, ts), "you may not change that role");
        Ok(())
    }

    /// Whether `who` may put `member` out, or let them back in.
    pub fn may_remove(&self, who: &Key, member: &Key, at_ms: u64) -> bool {
        let (rank, theirs) = (self.rank_of(who), self.rank_of(member));
        let outranked = theirs.is_none() || (theirs < rank && rank >= Some(Rank::Admin));
        let plain = theirs.is_none_or(|rank| rank == Rank::Member) && !self.may(member, Power::People, at_ms);
        who != member && self.may(who, Power::People, at_ms) && (outranked || plain)
    }

    /// When a channel is open, if that is not always.
    pub fn hours_of(&self, channel: &Channel) -> Option<(u64, u64)> {
        let planned = self.scheduled.iter().find(|one| Some(one.id) == channel.gathering);
        let hours = planned.map_or((0, 0), |one| (one.plan.starts.saturating_sub(EARLY_MS), one.plan.ends));
        channel.gathering.map(|_| hours)
    }

    pub fn is_open(&self, channel: &Channel, at_ms: u64) -> bool {
        self.hours_of(channel).is_none_or(|(from, to)| (from..to).contains(&at_ms))
    }

    /// The thread that started from a message.
    pub fn thread_of(&self, message: &EventId) -> Option<&Channel> {
        self.channels.iter().find(|c| c.from.is_some_and(|(_, from)| from == *message))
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
        ensure!(self.deleted.is_none(), "this server was deleted");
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
        let Some(rank) = self.rank_of(author) else { bail!("you are not a member") };
        match &body.action {
            Action::CreateServer { .. } | Action::Join { .. } => unreachable!("handled above"),
            Action::CreateChannel { name } => self.check_new_channel(author, body.ts, name, ChannelKind::Text)?,
            Action::CreateVoiceChannel { name } => self.check_new_channel(author, body.ts, name, ChannelKind::Voice)?,
            Action::Post { channel, text, .. } | Action::PostTo { channel, text, .. } => {
                let place = self.channel(channel).filter(|c| c.kind != ChannelKind::Voice);
                let Some(place) = place else { bail!("no such channel") };
                ensure!(self.is_open(place, body.ts), "that channel is only open while its event goes on");
                if let Action::PostTo { replies, .. } = &body.action {
                    ensure!(
                        (1..=MAX_REPLIES).contains(&replies.len()),
                        "at most {MAX_REPLIES} messages can be answered"
                    );
                }
                valid_text(text)?;
                self.check_automod(author, rank, body.ts, text, true)?;
            }
            Action::Edit { target, text } => {
                ensure!(self.message(target).is_some_and(|m| m.author == *author), "not your message");
                valid_text(text)?;
                self.check_automod(author, rank, body.ts, text, false)?;
            }
            Action::Delete { target } => {
                let Some(message) = self.message(target) else { bail!("no such message") };
                ensure!(message.author == *author || self.may(author, Power::Messages, body.ts), "not your message");
            }
            Action::React { target, emoji, .. } => {
                ensure!(self.message(target).is_some(), "no such message");
                ensure!(!emoji.is_empty() && emoji.len() <= MAX_EMOJI_BYTES, "not an emoji");
            }
            Action::SetName { display_name } => valid_name(display_name)?,
            Action::Remove { member, .. } | Action::RemoveFor { member, .. } => {
                ensure!(member != author, "you cannot remove yourself");
                ensure!(self.may(author, Power::People, body.ts), "you may not remove members");
                ensure!(self.may_remove(author, member, body.ts), "they outrank you");
                if let Action::RemoveFor { why, .. } = &body.action {
                    ensure!(why.chars().count() <= MAX_WHY_CHARS, "keep the reason under {MAX_WHY_CHARS} characters");
                }
            }
            Action::Unban { .. } => ensure!(self.may(author, Power::People, body.ts), "you may not unban"),
            Action::SetAdmin { member, .. } => {
                ensure!(rank == Rank::Owner, "only an owner can choose admins");
                ensure!(self.rank_of(member).is_some_and(|rank| rank < Rank::Owner), "no such member");
            }
            Action::SetOwner { member, owner } => {
                ensure!(rank == Rank::Owner, "only an owner can choose owners");
                ensure!(self.members.contains_key(member), "no such member");
                ensure!(*owner || self.owners() > 1, "someone has to be the owner");
            }
            Action::Leave => {
                ensure!(rank != Rank::Owner || self.owners() > 1, "make someone else an owner before you leave");
            }
            Action::DeleteServer => ensure!(rank == Rank::Owner, "only an owner can delete a server"),
            Action::SetPictures(_) | Action::SetBird(_) | Action::Later => {}
            Action::AddAsset { kind, name, .. } => {
                ensure!(self.may(author, Power::Extras, body.ts), "you may not add those");
                valid_asset_name(name)?;
                let mut same = self.assets_of(*kind);
                ensure!(!same.any(|a| a.name.eq_ignore_ascii_case(name)), "there is one with that name already");
                ensure!(self.assets_of(*kind).count() < MAX_ASSETS, "there are {MAX_ASSETS} already");
            }
            Action::RemoveAsset { asset } => {
                ensure!(self.may(author, Power::Extras, body.ts), "you may not remove those");
                ensure!(self.assets.iter().any(|a| a.id == *asset), "it is gone already");
            }
            Action::Schedule { change, gathering } => {
                if let Some(id) = change {
                    self.check_planned(id, author, body.ts)?;
                }
                valid_plan(gathering)?;
                ensure!(gathering.ends > body.ts, "that is in the past");
                ensure!(gathering.channel.is_none_or(|c| self.channel(&c).is_some()), "no such channel");
                let ahead = self.scheduled.iter().filter(|one| one.plan.ends > body.ts).count();
                ensure!(change.is_some() || ahead < MAX_AHEAD, "too much is planned already");
            }
            Action::CallOff { gathering } => self.check_planned(gathering, author, body.ts)?,
            Action::Attend { gathering, .. } => {
                ensure!(self.scheduled.iter().any(|one| one.id == *gathering), "that was called off");
            }
            Action::SetAutoMod(rules) => {
                ensure!(self.may(author, Power::Rules, body.ts), "you may not change the rules");
                rules.check_rules()?;
            }
            Action::SetRole { change, info } => {
                info.check()?;
                ensure!(self.may(author, Power::Roles, body.ts), "you may not change roles");
                ensure!(self.may_handle(author, info, body.ts), "a role cannot allow more than you may do yourself");
                match change {
                    Some(id) => self.check_role(author, id, body.ts)?,
                    None => ensure!(self.roles.len() < MAX_ROLES, "there are {MAX_ROLES} roles already"),
                }
            }
            Action::RemoveRole { role } => self.check_role(author, role, body.ts)?,
            Action::GiveRole { role, member, until, .. } => {
                self.check_role(author, role, body.ts)?;
                ensure!(self.members.contains_key(member), "no such member");
                ensure!(until.is_none_or(|until| until > body.ts), "that is in the past");
            }
            Action::OrderRoles(order) => {
                ensure!(self.may(author, Power::Roles, body.ts), "you may not change roles");
                let (now, new): (BTreeSet<_>, BTreeSet<_>) =
                    (self.roles.iter().map(|r| r.id).collect(), order.iter().copied().collect());
                ensure!(now == new && order.len() == new.len(), "the roles have changed, try again");
            }
            Action::ChangeChannel { channel, name } => {
                ensure!(self.may(author, Power::Channels, body.ts), "you may not change channels");
                let Some(channel) = self.channel(channel) else { bail!("no such channel") };
                match name {
                    Some(name) => self.check_channel_name(name, channel.kind)?,
                    None => {
                        let last =
                            channel.kind == ChannelKind::Text && self.channels_of(ChannelKind::Text).count() == 1;
                        ensure!(!last, "a server needs a text channel");
                    }
                }
            }
            Action::OpenFor { gathering, name, .. } => {
                self.check_planned(gathering, author, body.ts)?;
                valid_name(name)?;
                ensure!(!self.channels.iter().any(|c| c.gathering == Some(*gathering)), "it has a channel already");
            }
            Action::OpenThread { message, name } => {
                let Some((channel, _)) = self.placed.get(message) else { bail!("no such message") };
                let text = self.channel(channel).is_some_and(|c| c.kind == ChannelKind::Text);
                ensure!(text, "a thread starts from a message in a text channel");
                ensure!(self.thread_of(message).is_none(), "there is a thread already");
                valid_name(name)?;
                self.check_automod(author, rank, body.ts, name, false)?;
            }
            Action::SetAbout { about, rules } => {
                ensure!(self.may(author, Power::Rules, body.ts), "you may not change the rules");
                ensure!(about.chars().count() <= MAX_ABOUT_CHARS, "that description is too long");
                ensure!(rules.chars().count() <= MAX_RULES_CHARS, "those rules are too long");
            }
            Action::RenameServer { name } => {
                ensure!(self.may(author, Power::Rules, body.ts), "you may not rename this server");
                valid_name(name)?;
            }
            Action::SetView { .. } => {
                ensure!(self.may(author, Power::Rules, body.ts), "you may not change this server's view");
            }
            Action::Pin { target, on } => {
                let Some((channel, _)) = self.placed.get(target) else { bail!("no such message") };
                ensure!(self.may_pin(author, channel, body.ts), "you may not pin messages");
                let here = self.pinned.iter().filter(|(there, _)| there == channel).count();
                let room = here < MAX_PINS || self.is_pinned(target);
                ensure!(!on || room, "{MAX_PINS} messages are pinned here already");
            }
        }
        Ok(())
    }

    /// Applies an event that passed `check`.
    pub(crate) fn apply(&mut self, id: EventId, body: &Body) {
        let author = body.author;
        match &body.action {
            Action::CreateServer { name, display_name } => {
                self.name = name.trim().to_owned();
                self.members.insert(author, Member { key: author, rank: Rank::Owner });
                self.names.insert(author, display_name.trim().to_owned());
            }
            Action::Join { display_name, .. } => {
                self.members.entry(author).or_insert(Member { key: author, rank: Rank::Member });
                self.names.insert(author, display_name.trim().to_owned());
            }
            Action::CreateChannel { name } => self.add_channel(id, name, ChannelKind::Text),
            Action::CreateVoiceChannel { name } => self.add_channel(id, name, ChannelKind::Voice),
            Action::Post { channel, text, .. } | Action::PostTo { channel, text, .. } => {
                let replies = match &body.action {
                    Action::Post { reply_to, .. } => reply_to.iter().copied().collect(),
                    Action::PostTo { replies, .. } => replies.clone(),
                    _ => Vec::new(),
                };
                self.shown.extend(files_in(text));
                self.placed.insert(id, (*channel, body.ts));
                let message = Message {
                    id,
                    author,
                    ts: body.ts,
                    text: text.clone(),
                    edited: false,
                    replies,
                    reactions: BTreeMap::new(),
                };
                let list = self.messages.entry(*channel).or_default();
                // Nearly always the last.
                let after = list.iter().rev().take_while(|m| (m.ts, m.id) > (body.ts, id)).count();
                list.insert(list.len() - after, message);
            }
            Action::Edit { target, text } => {
                self.shown.extend(files_in(text));
                self.with_message(target, |m| {
                    m.text = text.clone();
                    m.edited = true;
                });
            }
            Action::Delete { target } => {
                if let Some((channel, at)) = self.find(target) {
                    self.messages.entry(channel).or_default().remove(at);
                    self.placed.remove(target);
                    self.pinned.retain(|(_, id)| id != target);
                }
            }
            Action::React { target, emoji, on } => {
                self.shown.extend(files_in(emoji));
                self.with_message(target, |m| {
                    let who = m.reactions.entry(emoji.clone()).or_default();
                    if *on {
                        who.insert(author)
                    } else {
                        who.remove(&author)
                    };
                    if who.is_empty() {
                        m.reactions.remove(emoji);
                    }
                });
            }
            Action::SetName { display_name } => {
                self.names.insert(author, display_name.trim().to_owned());
            }
            Action::Remove { .. } | Action::RemoveFor { .. } => {
                let Some(Removal { member, ban, why, .. }) = body.action.removal() else { return };
                self.part_with(&member);
                self.removed.insert(member, body.ts);
                self.reasons.remove(&member);
                if !why.trim().is_empty() {
                    self.reasons.insert(member, why.trim().to_owned());
                }
                if ban {
                    self.banned.insert(member);
                }
            }
            Action::Unban { member } => {
                self.banned.remove(member);
            }
            Action::SetAdmin { member, admin } => {
                if let Some(m) = self.members.get_mut(member) {
                    m.rank = if *admin { Rank::Admin } else { Rank::Member };
                }
            }
            Action::SetOwner { member, owner } => {
                if let Some(m) = self.members.get_mut(member) {
                    m.rank = if *owner { Rank::Owner } else { Rank::Admin };
                }
            }
            Action::Leave => self.part_with(&author),
            Action::DeleteServer => {
                let before = std::mem::replace(self, Self::new(self.id));
                self.deleted = Some(Deleted { by: author, people: before.members.into_keys().collect() });
                (self.name, self.names) = (before.name, before.names);
                (self.banned, self.removed, self.reasons) = (before.banned, before.removed, before.reasons);
            }
            Action::SetPictures(pictures) => {
                self.pictures.insert(author, *pictures);
            }
            Action::SetBird(bird) => {
                self.birds.insert(author, *bird);
            }
            Action::Later => {}
            Action::AddAsset { kind, name, file } => {
                self.assets.push(Asset { id, kind: *kind, name: name.clone(), file: *file, added_by: author });
            }
            Action::RemoveAsset { asset } => self.assets.retain(|a| a.id != *asset),
            Action::Schedule { change: None, gathering } => {
                // Whoever plans something means to be there.
                let going = BTreeSet::from([author]);
                self.scheduled.push(Scheduled { id, by: author, plan: gathering.clone(), going });
            }
            Action::Schedule { change: Some(change), gathering } => {
                if let Some(one) = self.scheduled.iter_mut().find(|one| one.id == *change) {
                    one.plan = gathering.clone();
                }
            }
            Action::CallOff { gathering } => self.scheduled.retain(|one| one.id != *gathering),
            Action::Attend { gathering, going } => {
                if let Some(one) = self.scheduled.iter_mut().find(|one| one.id == *gathering) {
                    if *going {
                        one.going.insert(author)
                    } else {
                        one.going.remove(&author)
                    };
                }
            }
            Action::SetAutoMod(rules) => self.automod = rules.clone(),
            Action::SetRole { change: None, info } => {
                self.roles.push(Role { id, info: info.clone(), given: BTreeMap::new() });
            }
            Action::SetRole { change: Some(change), info } => {
                if let Some(role) = self.roles.iter_mut().find(|role| role.id == *change) {
                    role.info = info.clone();
                }
            }
            Action::RemoveRole { role } => self.roles.retain(|one| one.id != *role),
            Action::GiveRole { role, member, on, until } => {
                if let Some(role) = self.roles.iter_mut().find(|one| one.id == *role) {
                    if *on {
                        role.given.insert(*member, *until);
                    } else {
                        role.given.remove(member);
                    }
                }
            }
            Action::OrderRoles(order) => {
                self.roles.sort_by_key(|role| order.iter().position(|id| *id == role.id));
            }
            Action::ChangeChannel { channel, name: Some(name) } => {
                if let Some(channel) = self.channels.iter_mut().find(|c| c.id == *channel) {
                    channel.name = name.trim().to_owned();
                }
            }
            Action::ChangeChannel { channel, name: None } => {
                // Its threads go with it.
                let gone = |c: &Channel| c.id == *channel || c.from.is_some_and(|(from, _)| from == *channel);
                let ids: Vec<EventId> = self.channels.iter().filter(|c| gone(c)).map(|c| c.id).collect();
                self.channels.retain(|c| !gone(c));
                for id in ids {
                    self.messages.remove(&id);
                    self.placed.retain(|_, (channel, _)| *channel != id);
                    self.pinned.retain(|(channel, _)| *channel != id);
                }
            }
            Action::OpenFor { gathering, name, voice } => {
                let kind = if *voice { ChannelKind::Voice } else { ChannelKind::Text };
                self.add_channel(id, name, kind);
                if let Some(channel) = self.channels.last_mut() {
                    channel.gathering = Some(*gathering);
                }
                if let Some(one) = self.scheduled.iter_mut().find(|one| one.id == *gathering) {
                    one.plan.channel = Some(id);
                }
            }
            Action::OpenThread { message, name } => {
                let from = self.placed.get(message).map(|(channel, _)| (*channel, *message));
                self.add_channel(id, name, ChannelKind::Thread);
                if let Some(channel) = self.channels.last_mut() {
                    channel.from = from;
                }
            }
            Action::SetAbout { about, rules } => {
                (self.about, self.rules) = (about.trim().to_owned(), rules.trim().to_owned());
            }
            Action::RenameServer { name } => name.trim().clone_into(&mut self.name),
            Action::SetView { view } => self.view = Some(*view),
            Action::Pin { target, on } => {
                self.pinned.retain(|(_, id)| id != target);
                let channel = self.placed.get(target).filter(|_| *on).map(|(channel, _)| *channel);
                self.pinned.extend(channel.map(|channel| (channel, *target)));
            }
        }
    }

    pub fn role(&self, id: &EventId) -> Option<&Role> {
        self.roles.iter().find(|role| role.id == *id)
    }

    pub fn owners(&self) -> usize {
        self.members.values().filter(|member| member.rank == Rank::Owner).count()
    }

    fn part_with(&mut self, member: &Key) {
        self.members.remove(member);
        for role in &mut self.roles {
            role.given.remove(member);
        }
    }

    /// Only whoever planned something, or someone with power over events, may change it.
    fn check_planned(&self, id: &EventId, author: &Key, ts: u64) -> Result<()> {
        let Some(one) = self.scheduled.iter().find(|one| one.id == *id) else { bail!("that was called off") };
        ensure!(
            one.by == *author || self.may(author, Power::Events, ts),
            "only whoever planned it, or an admin, can change it"
        );
        Ok(())
    }

    /// The server's own rules for messages. Admins make them, and are not held to them.
    fn check_automod(&self, author: &Key, rank: Rank, ts: u64, text: &str, new: bool) -> Result<()> {
        if rank >= Rank::Admin {
            return Ok(());
        }
        self.automod.check_text(text)?;
        if new && self.automod.no_flooding {
            let since = ts.saturating_sub(FLOOD_MS);
            let recent = self.messages.values().map(|list| {
                list.iter().rev().take_while(|m| m.ts > since).filter(|m| m.author == *author && m.ts <= ts).count()
            });
            ensure!(recent.sum::<usize>() < FLOOD_COUNT, "you are sending messages too fast, wait a moment");
        }
        Ok(())
    }

    fn check_new_channel(&self, author: &Key, ts: u64, name: &str, kind: ChannelKind) -> Result<()> {
        ensure!(self.may(author, Power::Channels, ts), "you may not add channels");
        self.check_channel_name(name, kind)
    }

    fn check_channel_name(&self, name: &str, kind: ChannelKind) -> Result<()> {
        valid_name(name)?;
        ensure!(
            !self.channels_of(kind).any(|c| c.name.eq_ignore_ascii_case(name.trim())),
            "that channel already exists"
        );
        Ok(())
    }

    fn add_channel(&mut self, id: EventId, name: &str, kind: ChannelKind) {
        self.channels.push(Channel { id, name: name.trim().to_owned(), kind, gathering: None, from: None });
    }

    fn with_message(&mut self, id: &EventId, change: impl FnOnce(&mut Message)) {
        if let Some((channel, at)) = self.find(id)
            && let Some(message) = self.messages.entry(channel).or_default().get_mut(at)
        {
            change(message);
        }
    }
}

pub(crate) fn valid_name(name: &str) -> Result<()> {
    let name = name.trim();
    ensure!(!name.is_empty(), "a name is needed");
    ensure!(name.chars().count() <= MAX_NAME_CHARS, "that name is too long");
    ensure!(!name.chars().any(char::is_control), "that name has characters that cannot be shown");
    Ok(())
}

fn valid_plan(plan: &Gathering) -> Result<()> {
    ensure!(!plan.name.trim().is_empty(), "it needs a name");
    ensure!(plan.name.chars().count() <= MAX_PLAN_CHARS, "that name is too long");
    ensure!(!plan.name.chars().any(char::is_control), "that name has characters that cannot be shown");
    ensure!(plan.about.chars().count() <= MAX_ABOUT_CHARS, "that description is too long");
    ensure!(plan.ends > plan.starts, "it has to end after it starts");
    ensure!(plan.ends - plan.starts <= MAX_LASTS_MS, "it can last two weeks at most");
    Ok(())
}

fn valid_text(text: &str) -> Result<()> {
    ensure!(!text.trim().is_empty(), "the message is empty");
    ensure!(text.chars().count() <= MAX_TEXT_CHARS, "the message is too long");
    Ok(())
}

/// A removal event's position, its target and the last event number it honours.
type Effect = ((u64, EventId), Key, u64);

/// Whether a server comes to the same if `late` is taken in after `other`, though it belongs before it. That is only so
/// for what people say, do with what was said, and tell about themselves.
pub(crate) fn either_way((id, late): (&EventId, &Body), (other_id, other): (&EventId, &Body)) -> bool {
    let (target, others) = (late.action.target(), other.action.target());
    if target == Some(other_id) || others == Some(id) {
        return false; // One is about the other.
    }
    let same_person = late.author == other.author;
    let same_message = target.is_some() && target == others;
    match (&late.action, &other.action) {
        // It cannot have been said in a channel that did not exist yet.
        (
            Action::Post { channel, .. } | Action::PostTo { channel, .. },
            Action::CreateChannel { .. }
            | Action::CreateVoiceChannel { .. }
            | Action::OpenThread { .. }
            | Action::OpenFor { .. },
        ) => channel != other_id,
        (Action::React { emoji, .. }, Action::React { emoji: theirs, .. }) => {
            !(same_message && same_person && emoji == theirs)
        }
        (Action::React { .. }, Action::Edit { .. } | Action::OpenThread { .. })
        | (Action::Edit { .. }, Action::React { .. } | Action::OpenThread { .. }) => true,
        // A role may be what lets someone delete, and what is deleted makes room for another pin.
        (Action::Delete { .. }, Action::SetRole { .. } | Action::GiveRole { .. } | Action::Pin { .. }) => false,
        (Action::SetName { .. }, Action::SetName { .. })
        | (Action::SetPictures(_), Action::SetPictures(_))
        | (Action::SetBird(_), Action::SetBird(_)) => !same_person,
        (Action::Attend { gathering, .. }, Action::Attend { gathering: theirs, .. }) => {
            !same_person || gathering != theirs
        }
        (Action::Attend { gathering, .. }, Action::Schedule { change: None, .. }) => gathering != other_id,
        (
            Action::Post { .. }
            | Action::PostTo { .. }
            | Action::Edit { .. }
            | Action::Delete { .. }
            | Action::React { .. }
            | Action::SetName { .. }
            | Action::SetPictures(_)
            | Action::SetBird(_)
            | Action::Attend { .. },
            Action::Post { .. }
            | Action::PostTo { .. }
            | Action::Edit { .. }
            | Action::Delete { .. }
            | Action::React { .. }
            | Action::SetName { .. }
            | Action::SetPictures(_)
            | Action::SetBird(_)
            | Action::Attend { .. }
            | Action::Schedule { change: None, .. }
            | Action::CreateChannel { .. }
            | Action::CreateVoiceChannel { .. }
            | Action::OpenThread { .. }
            | Action::OpenFor { .. }
            | Action::SetRole { .. }
            | Action::GiveRole { .. }
            | Action::OrderRoles(_)
            | Action::SetAbout { .. }
            | Action::RenameServer { .. }
            | Action::SetView { .. }
            | Action::Pin { .. },
        ) => !same_message,
        _ => false,
    }
}

/// Replays `events`, which must be in order.
pub(crate) fn replay<'a>(
    server: ServerId,
    events: impl Iterator<Item = (&'a EventId, &'a Body)> + Clone,
) -> ServerState {
    let mut removals: Vec<Effect> = Vec::new();
    // A removal changes which earlier events count, so repeat until the set of
    // accepted removals stops changing.
    for _ in 0..8 {
        let mut state = ServerState::new(server);
        let mut found = Vec::new();
        for (id, body) in events.clone() {
            let at = (body.ts, *id);
            let backdated = removals
                .iter()
                .any(|(removed_at, who, after)| *who == body.author && body.seq > *after && at < *removed_at);
            if backdated || state.check(id, body).is_err() {
                continue;
            }
            if let Some(removal) = body.action.removal() {
                found.push((at, removal.member, removal.after_seq));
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
