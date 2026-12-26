//! One member's copy of every server they belong to.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context, Result, ensure};
use data_encoding::HEXLOWER;
use iroh_base::SecretKey;

mod acts;
mod archive;
mod birds;
mod copy;
mod deleted;
mod friends;
mod joining;
mod kept;
mod limits;
mod mail;
mod pictures;
mod reads;
mod shares;
mod sync;
mod talks;

pub use archive::{Archive, MAX_ARCHIVE_BYTES};
pub use friends::{Friend, FriendCode, FriendNews, Friended, Friending, Look, Standing};
pub use joining::LeftInvite;
pub(crate) use kept::Handed;
pub use kept::{Card, FileParcel};
pub(crate) use mail::Left;
use mail::Mail;
pub use mail::{CheckedLoad, Lacks, Leaving, Taken};
pub use reads::{MAX_READS, Reads};
pub(crate) use shares::KeptShare;
pub use sync::{Ingested, VersionVector};
pub(crate) use talks::Held;
use talks::Talks;
pub use talks::{CheckedLetters, Delivery, Letter};

use copy::ServerData;
use joining::looking_key;
use limits::Gate;

use crate::event::side_by_side;
use crate::store::Store;
use crate::{
    Action, Backup, Bird, Body, EventId, Invite, Key, PictureId, ServerId, ServerState, SignedEvent, key_lock, now_ms,
    talk,
};

/// Where the identity key is stored. Versions before key locking kept it here in the clear, as 32 bytes. They refuse
/// to start on the longer, locked form, rather than making a new identity.
pub(crate) const SECRET_KEY: &str = "secret_key";
/// The setting for the order of our servers.
const ORDER: &str = "servers/order";
/// Set while traces of a key in the clear may be left in the file.
pub(crate) const TRACES: &str = "secret_key_traces";

fn half_key(channel: &EventId) -> String {
    format!("half/{}", HEXLOWER.encode(channel))
}

fn arriving_key(server: &ServerId) -> String {
    format!("arriving/{}", HEXLOWER.encode(server))
}

/// Reads the id of a server as it is written in a setting.
fn server_id(text: &str) -> Option<ServerId> {
    HEXLOWER.decode(text.as_bytes()).ok()?.try_into().ok()
}

pub struct Node {
    store: Store,
    secret: SecretKey,
    servers: BTreeMap<ServerId, ServerData>,
    pending: BTreeMap<ServerId, Invite>,
    /// Which pictures the store holds, and how large they are.
    held: BTreeMap<PictureId, u64>,
    talks: Talks,
    mail: Mail,
    friends: BTreeMap<Key, Friend>,
    /// What they told us of the birds they go by.
    friends_birds: BTreeMap<Key, Bird>,
    /// Servers we have an invite to and only look at so far.
    looking: BTreeSet<ServerId>,
    /// Servers brought back from a file, and how many of our events someone from there has, once we know: see
    /// `is_catching_up`.
    catching_up: BTreeMap<ServerId, Option<u64>>,
    /// The order we gave our servers. Those that are not in it go last.
    order: Vec<ServerId>,
    gate: Gate,
}

impl Node {
    /// Opens the copy kept in `dir`, creating an identity on first use.
    pub fn open(dir: &Path) -> Result<Self> {
        let store = Store::open(dir)?;
        let secret = open_secret(&store)?;
        let mut servers: BTreeMap<ServerId, ServerData> = BTreeMap::new();
        let read = |(server, event): (ServerId, SignedEvent)| Some((server, event.id(), event.decode().ok()?, event));
        for (server, id, body, event) in side_by_side(store.events()?, read) {
            servers.entry(server).or_default().add(id, body, event);
        }
        let pending: BTreeMap<_, _> = store.pending()?.into_iter().map(|i| (i.server, i)).collect();
        for server in pending.keys() {
            servers.entry(*server).or_default();
        }
        for (server, data) in &mut servers {
            data.state.id = *server;
            data.arriving = store.meta(&arriving_key(server))?.is_some();
            data.rebuild(*server);
        }
        let held = store.picture_sizes()?;
        let talks = Talks::open(&store, &secret)?;
        let mail = Mail::open(&store)?;
        let friends = store.friends()?.into_iter().map(|friend| (friend.key, friend)).collect();
        let friends_birds = birds::read(&store);
        let marked = |key: fn(&ServerId) -> String| {
            let found = servers.keys().filter(|id| store.meta(&key(id)).ok().flatten().is_some());
            found.copied().collect::<BTreeSet<_>>()
        };
        let looking = marked(looking_key);
        let catching_up = marked(archive::catching_up_key).into_iter().map(|server| (server, None)).collect();
        let mut node = Self {
            store,
            secret,
            servers,
            pending,
            held,
            talks,
            mail,
            friends,
            friends_birds,
            looking,
            catching_up,
            order: Vec::new(),
            gate: Gate::new(dir),
        };
        node.order = node.setting(ORDER).map_or_else(Vec::new, |kept| kept.split(' ').filter_map(server_id).collect());
        node.dress_talks();
        // One may have been deleted in a way that only this version understands.
        for server in node.servers.keys().copied().collect::<Vec<_>>() {
            node.clear_out(server)?;
        }
        node.tidy_shares()?;
        node.tidy_reads()?;
        node.forget_old_pictures()?;
        Ok(node)
    }

    pub fn secret_key(&self) -> SecretKey {
        self.secret.clone()
    }

    /// Our identity, to keep a copy of somewhere safe.
    pub fn backup(&self) -> Backup {
        Backup::new(&self.secret, self.display_name())
    }

    /// True until this identity has made or joined anything.
    pub fn is_unused(&self) -> bool {
        self.servers.is_empty() && self.pending.is_empty() && self.friends.is_empty()
    }

    /// Becomes the person in `backup`. Only on a fresh copy, where the identity it replaces has done nothing. Their
    /// friends come back as they meet, and their servers as friends invite them again.
    pub fn restore(&mut self, backup: &Backup) -> Result<()> {
        ensure!(self.is_unused(), "a backup can only be restored before you add a friend, or make or join a server");
        self.forget_friend_code()?;
        let secret = backup.secret();
        self.store.set_meta(SECRET_KEY, &key_lock::lock(&secret.to_bytes())?)?;
        self.secret = secret;
        if let Some(name) = backup.name() {
            self.set_display_name(name)?;
        }
        Ok(())
    }

    pub fn me(&self) -> Key {
        *self.secret.public().as_bytes()
    }

    pub fn display_name(&self) -> Option<String> {
        let bytes = self.store.meta_kept("display_name").ok()??;
        String::from_utf8(bytes).ok()
    }

    /// Returns the events that tell each server about the new name.
    pub fn set_display_name(&mut self, name: &str) -> Result<Vec<(ServerId, SignedEvent)>> {
        let name = name.trim();
        ensure!(!name.is_empty(), "a name is needed");
        ensure!(name.chars().count() <= crate::state::MAX_NAME_CHARS, "that name is too long");
        ensure!(!name.chars().any(char::is_control), "that name has characters that cannot be shown");
        self.store.set_meta("display_name", name.as_bytes())?;
        let mut events = Vec::new();
        for server in self.my_servers() {
            let action = Action::SetName { display_name: name.to_owned() };
            events.push((server, self.append(server, action)?));
        }
        self.dress_talks();
        Ok(events)
    }

    /// A server, or a conversation: that looks like a server with one channel, whose id is its own.
    pub fn server(&self, id: &ServerId) -> Option<&ServerState> {
        self.servers.get(id).map(|d| &d.state).or_else(|| self.talk(id).map(|talk| &talk.state))
    }

    /// Servers this member currently belongs to: in the order they gave them, then by name.
    pub fn my_servers(&self) -> Vec<ServerId> {
        let me = self.me();
        let place = |id: &ServerId| self.order.iter().position(|one| one == id).unwrap_or(usize::MAX);
        let mut mine: Vec<_> = self
            .servers
            .iter()
            .filter(|(_, d)| d.state.members.contains_key(&me) && !d.arriving)
            .map(|(id, d)| (place(id), d.state.name.to_lowercase(), *id))
            .collect();
        mine.sort();
        mine.into_iter().map(|(.., id)| id).collect()
    }

    /// Moves a server of ours before another, or to the end. Nobody else sees the order.
    pub fn place_server(&mut self, server: ServerId, before: Option<ServerId>) -> Result<()> {
        let mut order = self.my_servers();
        ensure!(order.contains(&server), "you are not on that server");
        if before == Some(server) {
            return Ok(());
        }
        order.retain(|id| *id != server);
        let at = before.and_then(|before| order.iter().position(|id| *id == before)).unwrap_or(order.len());
        order.insert(at, server);
        let written: Vec<String> = order.iter().map(|id| HEXLOWER.encode(id)).collect();
        self.set_setting(ORDER, &written.join(" "))?;
        self.order = order;
        Ok(())
    }

    pub fn create_server(&mut self, name: &str) -> Result<(ServerId, Vec<SignedEvent>)> {
        let display_name = self.display_name().context("choose your name first")?;
        let action = Action::CreateServer { name: name.to_owned(), display_name };
        let body = Body { server: None, author: self.me(), seq: 1, ts: now_ms(), action };
        let event = SignedEvent::sign(&body, &self.secret)?;
        let server = event.id();
        ServerState::new(server).check(&server, &body)?;
        self.insert(server, body, event.clone())?;
        let general = self.append(server, Action::CreateChannel { name: "general".into() })?;
        let lounge = self.append(server, Action::CreateVoiceChannel { name: "Lounge".into() })?;
        let mut events = vec![event, general, lounge];
        events.extend(self.settle_looks(server)?);
        Ok((server, events))
    }

    /// A preference kept on this computer only, such as the theme.
    pub fn setting(&self, key: &str) -> Option<String> {
        let bytes = self.store.meta_kept(&format!("setting/{key}")).ok()??;
        String::from_utf8(bytes).ok()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.store.set_meta_unhurried(&format!("setting/{key}"), value.as_bytes())
    }

    /// Locks what is half written: it may be meant for a private conversation, and those are not in the clear either.
    fn half_written_key(&self) -> [u8; 32] {
        blake3::derive_key("earlybird 2026-12 half written", &self.secret.to_bytes())
    }

    /// What was half written in a channel.
    pub fn half_written(&self, channel: &EventId) -> Option<String> {
        let locked = self.store.meta_kept(&half_key(channel)).ok()??;
        String::from_utf8(talk::unlock(&self.half_written_key(), &locked, channel).ok()?).ok()
    }

    pub fn keep_half_written(&self, channel: &EventId, text: &str) -> Result<()> {
        let before = self.half_written(channel).unwrap_or_default();
        if before == text {
            return Ok(());
        }
        if text.trim().is_empty() {
            return self.store.remove_meta_unhurried(&half_key(channel));
        }
        let locked = talk::lock(&self.half_written_key(), text.as_bytes(), channel)?;
        self.store.set_meta_unhurried(&half_key(channel), &locked)
    }

    fn insert(&mut self, server: ServerId, body: Body, event: SignedEvent) -> Result<()> {
        let id = event.id();
        self.store.add_event(&server, &id, &event)?;
        let data = self.servers.entry(server).or_default();
        data.state.id = server;
        data.add(id, body, event);
        data.update(server, &[id]);
        Ok(())
    }

    /// Signs one of our own events, if the rules allow it.
    fn draft(&self, server: ServerId, action: Action) -> Result<(Body, SignedEvent)> {
        let me = self.me();
        let data = self.servers.get(&server).context("unknown server")?;
        ensure!(!data.arriving, "this server's messages are still arriving");
        ensure!(!self.is_catching_up(&server), "wait until you meet someone from this server");
        let (seq, ts) = (data.last_number(&me) + 1, now_ms().max(data.latest.0 + 1));
        let body = Body { server: Some(server), author: me, seq, ts, action };
        let event = SignedEvent::sign(&body, &self.secret)?;
        data.state.check(&event.id(), &body)?;
        Ok((body, event))
    }

    fn append(&mut self, server: ServerId, action: Action) -> Result<SignedEvent> {
        if !self.servers.contains_key(&server) && self.talk(&server).is_some() {
            return self.act_in_talk(server, action);
        }
        let (body, event) = self.draft(server, action)?;
        self.insert(server, body, event.clone())?;
        Ok(event)
    }
}

/// The identity key, made on first use. One stored in the clear is locked, and its traces wiped.
fn open_secret(store: &Store) -> Result<SecretKey> {
    let stored = store.meta(SECRET_KEY)?;
    let secret = match stored.as_deref().map(<[u8; 32]>::try_from) {
        Some(Ok(clear)) => {
            let locked = key_lock::lock(&clear)?;
            store.set_meta(TRACES, &[])?;
            store.set_meta(SECRET_KEY, &locked)?;
            SecretKey::from_bytes(&clear)
        }
        Some(Err(_)) => SecretKey::from_bytes(&key_lock::unlock(&stored.unwrap_or_default())?),
        None => {
            let secret = SecretKey::generate();
            store.set_meta(SECRET_KEY, &key_lock::lock(&secret.to_bytes())?)?;
            secret
        }
    };
    if store.meta(TRACES)?.is_some() {
        store.scrub()?;
        store.remove_meta(TRACES)?;
    }
    Ok(secret)
}

#[cfg(test)]
mod tests;
