//! One member's copy of every server they belong to.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context, Result, ensure};
use data_encoding::HEXLOWER;
use iroh_base::SecretKey;
use serde::{Deserialize, Serialize};

mod archive;
mod friends;
mod shares;
mod talks;

pub use archive::{Archive, MAX_ARCHIVE_BYTES};
pub use friends::{Friend, FriendCode, FriendNews, Friended, Friending, Look, Standing};
pub(crate) use shares::KeptShare;
pub(crate) use talks::Held;
use talks::Talks;
pub use talks::{CheckedLetters, Delivery, Letter};

use crate::state::replay;
use crate::store::Store;
use crate::{
    Action, AssetKind, AutoMod, Backup, Body, Checked, Custom, EventId, Gathering, Invite, Key, MAX_PICTURE_BYTES,
    PictureId, Pictures, RoleInfo, ServerId, ServerState, SignedEvent, key_lock, now_ms, picture_id,
};

/// For each author, the highest event number such that all earlier ones are here.
pub type VersionVector = BTreeMap<Key, u64>;

/// What a batch from a peer changed.
#[derive(Debug, Default)]
pub struct Ingested {
    /// Events that were new to this copy.
    pub new: Vec<SignedEvent>,
    /// What we had to say for ourselves, for the others: our join when this batch let us make one, and our pictures.
    pub ours: Vec<SignedEvent>,
    /// Whether we belong to the server now and did not before.
    pub joined: bool,
}

/// Where the identity key is stored. Versions before key locking kept it here in the clear, as 32 bytes. They refuse
/// to start on the longer, locked form, rather than making a new identity.
const SECRET_KEY: &str = "secret_key";
/// Set while traces of a key in the clear may be left in the file.
const TRACES: &str = "secret_key_traces";

/// Where our own choice of pictures is stored.
const PICTURES: &str = "pictures";
/// Where the short invites we have left are stored.
const LEFT_INVITES: &str = "left_invites";
/// How long asking for an invite again gives the same one.
const REUSE_MS: u64 = 24 * 60 * 60 * 1000;

/// Where the emoji and stickers we have equipped are stored.
const EQUIPPED: &str = "equipped";

/// Events dated further ahead than this are refused as a broken clock.
const MAX_CLOCK_SKEW_MS: u64 = 24 * 60 * 60 * 1000;

/// Which of someone's events are here, by number.
#[derive(Default)]
struct Numbers {
    /// All up to this one are.
    top: u64,
    /// And these, with others missing before them.
    beyond: BTreeSet<u64>,
}

impl Numbers {
    fn add(&mut self, number: u64) {
        if number > self.top {
            self.beyond.insert(number);
        }
        while self.beyond.remove(&(self.top + 1)) {
            self.top += 1;
        }
    }

    fn highest(&self) -> u64 {
        self.beyond.last().copied().unwrap_or(self.top)
    }
}

#[derive(Default)]
struct ServerData {
    /// Added to with `add` only.
    events: BTreeMap<EventId, (Body, SignedEvent)>,
    numbers: BTreeMap<Key, Numbers>,
    state: ServerState,
    /// Position of the last event the state has seen.
    latest: (u64, EventId),
    /// We joined with an invite and its history is still coming in. It may hold things we said ourselves, with an
    /// identity since restored from a backup, so we say nothing new until we know how far our own numbering got.
    arriving: bool,
}

fn arriving_key(server: &ServerId) -> String {
    format!("arriving/{}", HEXLOWER.encode(server))
}

/// Set once someone has joined a server knowing its rules.
fn agreed_key(server: &ServerId) -> String {
    format!("agreed/{}", HEXLOWER.encode(server))
}

fn looking_key(server: &ServerId) -> String {
    format!("looking/{}", HEXLOWER.encode(server))
}

impl ServerData {
    fn add(&mut self, id: EventId, body: Body, event: SignedEvent) {
        self.numbers.entry(body.author).or_default().add(body.seq);
        self.events.insert(id, (body, event));
    }

    /// The number of the last event we have of someone's.
    fn last_number(&self, author: &Key) -> u64 {
        self.numbers.get(author).map_or(0, Numbers::highest)
    }

    /// Whether a message that belongs before others we have can simply be put in its place. It can if nothing after it
    /// changed who may write or where, or was about the message itself: the rules then say the same now as they did
    /// at its time.
    fn slots_in(&self, id: &EventId) -> bool {
        let Some((post, _)) = self.events.get(id) else { return false };
        let place = match &post.action {
            Action::Post { channel, .. } | Action::PostTo { channel, .. } => *channel,
            _ => return false,
        };
        // How fast someone posts depends on the messages around it.
        !self.state.automod.no_flooding
            && self.events.iter().filter(|(other, (b, _))| (b.ts, **other) > (post.ts, *id)).all(|(other, (b, _))| {
                match &b.action {
                    Action::Post { .. }
                    | Action::PostTo { .. }
                    | Action::SetName { .. }
                    | Action::SetPictures(_)
                    | Action::Schedule { change: None, .. }
                    | Action::Attend { .. }
                    | Action::SetRole { .. }
                    | Action::GiveRole { .. }
                    | Action::OrderRoles(_)
                    | Action::SetAbout { .. } => true,
                    // It cannot have been written in a channel that did not exist yet.
                    Action::OpenThread { message, .. } => message != id && *other != place,
                    Action::OpenFor { .. } => *other != place,
                    Action::Edit { target, .. } | Action::Delete { target } | Action::React { target, .. } => {
                        target != id
                    }
                    _ => false,
                }
            })
    }

    fn ordered(&self) -> Vec<(EventId, &Body, &SignedEvent)> {
        let mut all: Vec<_> = self.events.iter().map(|(id, (b, e))| (*id, b, e)).collect();
        all.sort_by_key(|(id, body, _)| (body.ts, *id));
        all
    }

    fn rebuild(&mut self, server: ServerId) {
        let order: Vec<_> = self.ordered().into_iter().map(|(id, b, _)| (id, b)).collect();
        let latest = order.last().map_or_else(Default::default, |(id, b)| (b.ts, *id));
        let state = replay(server, &order);
        (self.latest, self.state) = (latest, state);
    }

    /// Brings the state up to date after `new` events were stored. Events that
    /// all come after what we have are applied on top, and so is a message that
    /// is a little late. Anything else out of order, and any removal (it
    /// reaches backwards), means replaying from the start.
    fn update(&mut self, server: ServerId, new: &[EventId]) {
        let mut added: Vec<_> = new.iter().filter_map(|id| Some((self.events.get(id)?.0.ts, *id))).collect();
        added.sort();
        if let [(ts, id)] = added[..]
            && (ts, id) < self.latest
            && self.slots_in(&id)
        {
            if let Some((body, _)) = self.events.get(&id)
                && self.state.check(&id, body).is_ok()
            {
                self.state.apply(id, body);
            }
            return;
        }
        let replay_needed = added.first().is_some_and(|first| *first < self.latest)
            || new.iter().any(|id| self.events.get(id).is_some_and(|(b, _)| b.action.removal().is_some()));
        if replay_needed {
            return self.rebuild(server);
        }
        for (ts, id) in added {
            if let Some((body, _)) = self.events.get(&id)
                && self.state.check(&id, body).is_ok()
            {
                self.state.apply(id, body);
            }
            self.latest = (ts, id);
        }
    }
}

pub struct Node {
    store: Store,
    secret: SecretKey,
    servers: BTreeMap<ServerId, ServerData>,
    pending: BTreeMap<ServerId, Invite>,
    /// Which pictures the store holds.
    held: BTreeSet<PictureId>,
    talks: Talks,
    friends: BTreeMap<Key, Friend>,
    /// Servers we have an invite to and only look at so far.
    looking: BTreeSet<ServerId>,
    /// Servers brought back from a file, and how many of our events someone from there has, once we know: see
    /// `is_catching_up`.
    catching_up: BTreeMap<ServerId, Option<u64>>,
}

/// A short invite we have left in the address book.
#[derive(Clone, Serialize, Deserialize)]
pub struct LeftInvite {
    pub text: String,
    pub server: ServerId,
    pub issued_ms: u64,
    pub expires_ms: u64,
    /// What it is left with, to leave it again.
    pub secret: [u8; 32],
    pub note: String,
}

impl Node {
    /// Opens the copy kept in `dir`, creating an identity on first use.
    pub fn open(dir: &Path) -> Result<Self> {
        let store = Store::open(dir)?;
        let secret = open_secret(&store)?;
        let mut servers: BTreeMap<ServerId, ServerData> = BTreeMap::new();
        for (server, event) in store.events()? {
            let Ok(body) = event.decode() else { continue };
            servers.entry(server).or_default().add(event.id(), body, event);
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
        let held = store.picture_ids()?;
        let talks = Talks::open(&store, &secret)?;
        let friends = store.friends()?.into_iter().map(|friend| (friend.key, friend)).collect();
        let marked = |key: fn(&ServerId) -> String| {
            let found = servers.keys().filter(|id| store.meta(&key(id)).ok().flatten().is_some());
            found.copied().collect::<BTreeSet<_>>()
        };
        let looking = marked(looking_key);
        let catching_up = marked(archive::catching_up_key).into_iter().map(|server| (server, None)).collect();
        let mut node = Self { store, secret, servers, pending, held, talks, friends, looking, catching_up };
        node.dress_talks();
        node.tidy_shares()?;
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

    /// The pictures we go by.
    pub fn my_pictures(&self) -> Pictures {
        let stored = self.store.meta_kept(PICTURES).ok().flatten();
        stored.and_then(|bytes| postcard::from_bytes(&bytes).ok()).unwrap_or_default()
    }

    /// Keeps a picture file, to go by or because a member goes by it. Returns its id.
    pub fn add_picture(&mut self, data: &[u8]) -> Result<PictureId> {
        ensure!(!data.is_empty() && data.len() <= MAX_PICTURE_BYTES, "that picture is too large");
        let id = picture_id(data);
        self.store.add_picture(&id, data)?;
        self.held.insert(id);
        Ok(id)
    }

    /// Returns the events that tell each server about our new pictures.
    pub fn set_my_pictures(&mut self, pictures: Pictures) -> Result<Vec<(ServerId, SignedEvent)>> {
        ensure!(pictures.ids().all(|id| self.held.contains(&id)), "that picture is missing");
        self.store.set_meta(PICTURES, &postcard::to_stdvec(&pictures)?)?;
        let mut events = Vec::new();
        for server in self.my_servers() {
            events.extend(self.settle_pictures(server)?.map(|event| (server, event)));
        }
        self.dress_talks();
        Ok(events)
    }

    /// Makes a server agree with us about our pictures. Returns the event, if it took one.
    fn settle_pictures(&mut self, server: ServerId) -> Result<Option<SignedEvent>> {
        let me = self.me();
        let mine = self.my_pictures();
        if self.server(&server).is_none_or(|s| s.pictures_of(&me) == mine) {
            return Ok(None);
        }
        self.append(server, Action::SetPictures(mine)).map(Some)
    }

    /// Adds an emoji, a sticker or a sound to a server, for everyone on it.
    pub fn add_asset(&mut self, server: ServerId, kind: AssetKind, name: &str, data: &[u8]) -> Result<SignedEvent> {
        let action = Action::AddAsset { kind, name: name.trim().to_owned(), file: picture_id(data) };
        // Asked first, so that a refusal leaves no file behind.
        self.draft(server, action.clone())?;
        self.add_picture(data)?;
        self.append(server, action)
    }

    pub fn remove_asset(&mut self, server: ServerId, asset: EventId) -> Result<SignedEvent> {
        self.append(server, Action::RemoveAsset { asset })
    }

    /// Plans something, or changes what `change` planned.
    pub fn schedule(&mut self, server: ServerId, change: Option<EventId>, gathering: Gathering) -> Result<SignedEvent> {
        self.append(server, Action::Schedule { change, gathering })
    }

    pub fn call_off(&mut self, server: ServerId, gathering: EventId) -> Result<SignedEvent> {
        self.append(server, Action::CallOff { gathering })
    }

    pub fn attend(&mut self, server: ServerId, gathering: EventId, going: bool) -> Result<SignedEvent> {
        self.append(server, Action::Attend { gathering, going })
    }

    pub fn set_automod(&mut self, server: ServerId, rules: AutoMod) -> Result<SignedEvent> {
        self.append(server, Action::SetAutoMod(rules))
    }

    /// The emoji and stickers we keep to use anywhere, whatever becomes of the server they are from.
    pub fn equipped(&self) -> Vec<Custom> {
        let stored = self.store.meta_kept(EQUIPPED).ok().flatten();
        stored.and_then(|bytes| postcard::from_bytes(&bytes).ok()).unwrap_or_default()
    }

    /// Equips something, or puts it away if it already is.
    pub fn toggle_equipped(&mut self, custom: &Custom) -> Result<()> {
        let mut equipped = self.equipped();
        let before = equipped.len();
        equipped.retain(|one| (one.kind, one.file) != (custom.kind, custom.file));
        if equipped.len() == before {
            ensure!(self.held.contains(&custom.file), "it has not arrived yet, try again in a moment");
            equipped.push(custom.clone());
        }
        self.store.set_meta(EQUIPPED, &postcard::to_stdvec(&equipped)?)
    }

    pub fn picture(&self, id: &PictureId) -> Option<Vec<u8>> {
        // The screen asks at every draw while one is on its way, so "no" has to be quick.
        if !self.held.contains(id) {
            return None;
        }
        self.store.picture(id).ok().flatten()
    }

    /// Pictures people on our servers go by that are not here yet, each with who may have it: whose it is first.
    pub fn missing_pictures(&self) -> Vec<(PictureId, Vec<Key>)> {
        let me = self.me();
        let mut missing: BTreeMap<PictureId, Vec<Key>> = BTreeMap::new();
        for state in self.places() {
            for id in state.files().filter(|id| !self.held.contains(id)) {
                let whose =
                    state.pictures.iter().filter(|(_, p)| p.ids().any(|theirs| theirs == id)).map(|(key, _)| key);
                let holders = missing.entry(id).or_default();
                for key in whose.chain(state.members.keys()) {
                    if *key != me && !holders.contains(key) {
                        holders.push(*key);
                    }
                }
            }
        }
        for friend in self.friends() {
            for id in Self::pictures_wanted(friend).filter(|id| !self.held.contains(id)) {
                let holders = missing.entry(id).or_default();
                holders.retain(|key| *key != friend.key);
                holders.insert(0, friend.key);
            }
        }
        missing.into_iter().collect()
    }

    /// The pictures to have of a friend, or of someone who asks to be one: only their photo then.
    fn pictures_wanted(friend: &Friend) -> impl Iterator<Item = PictureId> + use<> {
        let Pictures { photo, banner } = friend.look.pictures;
        let asks = friend.standing == Standing::Asking;
        photo.filter(|_| asks || friend.is_friend()).into_iter().chain(banner.filter(|_| friend.is_friend()))
    }

    /// May this peer be sent this picture? Only if a server or conversation we both belong to shows it, or if it is ours
    /// and they are a friend or were asked to be.
    pub fn may_have_picture(&self, peer: &Key, id: &PictureId) -> bool {
        let friend = self.friend(peer).is_some_and(|f| f.is_friend() || matches!(f.standing, Standing::Asked { .. }));
        if friend && self.my_pictures().ids().any(|mine| mine == *id) {
            return true;
        }
        self.places().any(|state| state.members.contains_key(peer) && state.files().any(|used| used == *id))
    }

    /// Drops pictures nothing shows any more.
    fn forget_old_pictures(&mut self) -> Result<()> {
        let mut used: BTreeSet<PictureId> = self.my_pictures().ids().collect();
        used.extend(self.servers.values().flat_map(|d| d.state.files()));
        used.extend(self.places().flat_map(ServerState::files));
        used.extend(self.equipped().iter().map(|custom| custom.file));
        used.extend(self.friends().flat_map(Self::pictures_wanted));
        let old: Vec<PictureId> = self.held.difference(&used).copied().collect();
        for id in old {
            self.store.remove_picture(&id)?;
            self.held.remove(&id);
        }
        Ok(())
    }

    /// A server, or a conversation: that looks like a server with one channel, whose id is its own.
    pub fn server(&self, id: &ServerId) -> Option<&ServerState> {
        self.servers.get(id).map(|d| &d.state).or_else(|| self.talk(id).map(|talk| &talk.state))
    }

    /// Servers this member currently belongs to, oldest name order.
    pub fn my_servers(&self) -> Vec<ServerId> {
        let me = self.me();
        let mut mine: Vec<_> = self
            .servers
            .iter()
            .filter(|(_, d)| d.state.members.contains_key(&me) && !d.arriving)
            .map(|(id, d)| (d.state.name.to_lowercase(), *id))
            .collect();
        mine.sort();
        mine.into_iter().map(|(_, id)| id).collect()
    }

    pub fn pending_invites(&self) -> Vec<Invite> {
        self.pending.values().cloned().collect()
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
        events.extend(self.settle_pictures(server)?);
        Ok((server, events))
    }

    pub fn create_channel(&mut self, server: ServerId, name: &str) -> Result<SignedEvent> {
        self.append(server, Action::CreateChannel { name: name.to_owned() })
    }

    pub fn create_voice_channel(&mut self, server: ServerId, name: &str) -> Result<SignedEvent> {
        self.append(server, Action::CreateVoiceChannel { name: name.to_owned() })
    }

    pub fn post(
        &mut self,
        server: ServerId,
        channel: EventId,
        text: &str,
        reply_to: Option<EventId>,
    ) -> Result<SignedEvent> {
        self.append(server, Action::Post { channel, text: text.to_owned(), reply_to })
    }

    /// Posts a message that answers any number of others.
    pub fn answer(
        &mut self,
        server: ServerId,
        channel: EventId,
        text: &str,
        replies: &[EventId],
    ) -> Result<SignedEvent> {
        match replies {
            [] => self.post(server, channel, text, None),
            [one] => self.post(server, channel, text, Some(*one)),
            many => self.append(server, Action::PostTo { channel, text: text.to_owned(), replies: many.to_vec() }),
        }
    }

    pub fn edit(&mut self, server: ServerId, target: EventId, text: &str) -> Result<SignedEvent> {
        self.append(server, Action::Edit { target, text: text.to_owned() })
    }

    pub fn delete(&mut self, server: ServerId, target: EventId) -> Result<SignedEvent> {
        self.append(server, Action::Delete { target })
    }

    /// Adds the reaction, or takes it back if it is already yours.
    pub fn toggle_reaction(&mut self, server: ServerId, target: EventId, emoji: &str) -> Result<SignedEvent> {
        let me = self.me();
        let on = !self
            .server(&server)
            .and_then(|s| s.message(&target))
            .is_some_and(|m| m.reactions.get(emoji).is_some_and(|who| who.contains(&me)));
        self.append(server, Action::React { target, emoji: emoji.to_owned(), on })
    }

    /// `why` is told to everyone, them included.
    pub fn remove_member(&mut self, server: ServerId, member: Key, ban: bool, why: &str) -> Result<SignedEvent> {
        let after_seq = self.servers.get(&server).map_or(0, |d| d.last_number(&member));
        let action = match why.trim() {
            "" => Action::Remove { member, after_seq, ban },
            why => Action::RemoveFor { member, after_seq, ban, why: why.to_owned() },
        };
        self.append(server, action)
    }

    pub fn set_owner(&mut self, server: ServerId, member: Key, owner: bool) -> Result<SignedEvent> {
        self.append(server, Action::SetOwner { member, owner })
    }

    /// Adds a role, or changes one.
    pub fn set_role(&mut self, server: ServerId, change: Option<EventId>, info: RoleInfo) -> Result<SignedEvent> {
        self.append(server, Action::SetRole { change, info })
    }

    pub fn remove_role(&mut self, server: ServerId, role: EventId) -> Result<SignedEvent> {
        self.append(server, Action::RemoveRole { role })
    }

    /// Gives someone a role for good, or until some time.
    pub fn give_role(
        &mut self,
        server: ServerId,
        role: EventId,
        member: Key,
        until: Option<u64>,
    ) -> Result<SignedEvent> {
        self.append(server, Action::GiveRole { role, member, on: true, until })
    }

    pub fn take_role(&mut self, server: ServerId, role: EventId, member: Key) -> Result<SignedEvent> {
        self.append(server, Action::GiveRole { role, member, on: false, until: None })
    }

    pub fn order_roles(&mut self, server: ServerId, order: Vec<EventId>) -> Result<SignedEvent> {
        self.append(server, Action::OrderRoles(order))
    }

    pub fn rename_channel(&mut self, server: ServerId, channel: EventId, name: &str) -> Result<SignedEvent> {
        self.append(server, Action::ChangeChannel { channel, name: Some(name.to_owned()) })
    }

    /// Removes a channel, and what was said in it.
    pub fn remove_channel(&mut self, server: ServerId, channel: EventId) -> Result<SignedEvent> {
        self.append(server, Action::ChangeChannel { channel, name: None })
    }

    /// Adds a channel that is open only while something planned goes on.
    pub fn open_for(&mut self, server: ServerId, gathering: EventId, name: &str, voice: bool) -> Result<SignedEvent> {
        self.append(server, Action::OpenFor { gathering, name: name.to_owned(), voice })
    }

    pub fn open_thread(&mut self, server: ServerId, message: EventId, name: &str) -> Result<SignedEvent> {
        self.append(server, Action::OpenThread { message, name: name.to_owned() })
    }

    pub fn set_about(&mut self, server: ServerId, about: &str, rules: &str) -> Result<SignedEvent> {
        self.append(server, Action::SetAbout { about: about.to_owned(), rules: rules.to_owned() })
    }

    pub fn unban(&mut self, server: ServerId, member: Key) -> Result<SignedEvent> {
        self.append(server, Action::Unban { member })
    }

    pub fn set_admin(&mut self, server: ServerId, member: Key, admin: bool) -> Result<SignedEvent> {
        self.append(server, Action::SetAdmin { member, admin })
    }

    pub fn leave(&mut self, server: ServerId) -> Result<SignedEvent> {
        let event = self.append(server, Action::Leave)?;
        // An invite still kept, from joining as someone who already belonged, must not bring us back.
        self.clear_pending(server)?;
        Ok(event)
    }

    pub fn invite(&self, server: ServerId, valid_for_ms: u64) -> Result<Invite> {
        ensure!(self.my_servers().contains(&server), "you are not a member");
        // Dated after everything we have seen, including any removal.
        let issued = self.servers.get(&server).map_or(0, |d| d.latest.0 + 1).max(now_ms());
        Invite::new(server, &self.secret, issued, issued.saturating_add(valid_for_ms))
    }

    /// The short invites we have left that still work.
    pub fn left_invites(&self) -> Vec<LeftInvite> {
        let stored = self.store.meta_kept(LEFT_INVITES).ok().flatten();
        let mut left: Vec<LeftInvite> = stored.and_then(|b| postcard::from_bytes(&b).ok()).unwrap_or_default();
        let mine = self.my_servers();
        left.retain(|one| one.expires_ms > now_ms() && mine.contains(&one.server));
        left
    }

    pub fn add_left_invite(&mut self, invite: LeftInvite) -> Result<()> {
        let mut left = self.left_invites();
        left.push(invite);
        self.store.set_meta(LEFT_INVITES, &postcard::to_stdvec(&left)?)
    }

    /// A short invite made not long ago that is as good as a new one: nobody was removed since, who could not use it.
    pub fn recent_invite(&self, server: &ServerId) -> Option<LeftInvite> {
        let state = self.servers.get(server).map(|d| &d.state)?;
        let last_removal = state.removed.values().max().copied().unwrap_or(0);
        self.left_invites().into_iter().rev().find(|one| {
            let young = one.issued_ms.saturating_add(REUSE_MS) > now_ms();
            one.server == *server && young && one.issued_ms > last_removal
        })
    }

    /// Remembers that we want to join. It completes once a member sends us the
    /// server's history.
    pub fn join(&mut self, invite: Invite) -> Result<()> {
        invite.verify()?;
        ensure!(invite.expires_ms > now_ms(), "that invite has expired");
        ensure!(self.display_name().is_some(), "choose your name first");
        let (server, me) = (invite.server, self.me());
        // Saved even if we think we are a member: we may have been removed
        // without hearing about it yet, and this invite gets us back.
        if self.server(&server).is_some_and(|s| s.banned.contains(&me)) {
            anyhow::bail!("you are banned from that server");
        }
        let known = self.servers.contains_key(&server);
        if !known {
            self.store.set_meta(&arriving_key(&server), &[])?;
        }
        self.store.set_pending(&server, Some(&invite))?;
        self.pending.insert(server, invite);
        let data = self.servers.entry(server).or_default();
        data.state.id = server;
        data.arriving |= !known;
        Ok(())
    }

    /// Takes events from a peer. Anything new should be passed on to others. `caught_up` says that whoever invited us
    /// has now sent all they have, which is when a waiting invite is used.
    pub fn ingest(&mut self, server: ServerId, events: Vec<Checked>, caught_up: bool) -> Result<Ingested> {
        ensure!(self.servers.contains_key(&server), "we are not in that server");
        let was_ours = self.my_servers().contains(&server);
        let latest_allowed = now_ms() + MAX_CLOCK_SKEW_MS;
        let mut ours = Vec::new();
        let mut seen = BTreeSet::new();
        let known = &self.servers[&server].events;
        let mut fresh = events;
        fresh.retain(|Checked { id, body, .. }| {
            let belongs = body.server.map_or(*id == server, |s| s == server);
            belongs && body.ts <= latest_allowed && !known.contains_key(id) && seen.insert(*id)
        });
        let new: Vec<SignedEvent> = fresh.iter().map(|e| e.event.clone()).collect();
        if !fresh.is_empty()
            && let Some(data) = self.servers.get_mut(&server)
        {
            self.store.add_events(&server, fresh.iter().map(|e| (&e.id, &e.event)))?;
            let ids: Vec<EventId> = fresh.iter().map(|e| e.id).collect();
            for Checked { id, body, event } in fresh {
                data.add(id, body, event);
            }
            data.update(server, &ids);
            self.dress_talks();
            self.catch_up(&server)?;
        }
        if caught_up
            && let Some(invite) = self.pending.get(&server).cloned()
            && self.servers[&server].state.is_founded()
        {
            self.store.remove_meta(&arriving_key(&server))?;
            if let Some(data) = self.servers.get_mut(&server) {
                data.arriving = false;
            }
            let me = self.me();
            let state = &self.servers[&server].state;
            let member = state.members.contains_key(&me);
            let dead =
                invite.expires_ms < now_ms() || state.banned.contains(&me) || !state.still_good_for(&invite, &me);
            // Nobody joins without having been shown the rules.
            let unread = !state.rules.is_empty() && self.store.meta(&agreed_key(&server))?.is_none();
            if member || dead {
                self.clear_pending(server)?;
            } else if unread || self.looking.contains(&server) {
                self.look(server)?;
            } else if let Some(display_name) = self.display_name()
                && let Ok(event) = self.append(server, Action::Join { invite, display_name })
            {
                ours.push(event);
                self.clear_pending(server)?;
            }
            if self.my_servers().contains(&server) {
                // Someone back from a backup finds their pictures here.
                let theirs = self.servers[&server].state.pictures_of(&me);
                if self.my_pictures() == Pictures::default() && theirs != Pictures::default() {
                    self.store.set_meta(PICTURES, &postcard::to_stdvec(&theirs)?)?;
                }
                ours.extend(self.settle_pictures(server)?);
            }
        }
        let joined = !was_ours && self.my_servers().contains(&server);
        Ok(Ingested { new, ours, joined })
    }

    /// The invite we are still waiting to use for `server`, if any.
    pub fn pending_invite(&self, server: &ServerId) -> Option<&Invite> {
        self.pending.get(server)
    }

    /// The invite we joined with, to show peers that have not seen our join.
    pub fn my_invite(&self, server: &ServerId) -> Option<Invite> {
        let me = self.me();
        let joins = self.servers.get(server)?.events.iter().filter_map(|(id, (body, _))| match &body.action {
            Action::Join { invite, .. } if body.author == me => Some((body.ts, id, invite)),
            _ => None,
        });
        joins.max_by_key(|(ts, id, _)| (*ts, *id)).map(|(_, _, invite)| invite.clone())
    }

    /// For someone who has been removed: the history up to their removal, so
    /// they learn of it and nothing said afterwards.
    pub fn removal_history(&self, server: &ServerId, peer: &Key, theirs: &VersionVector) -> Option<Vec<SignedEvent>> {
        let data = self.servers.get(server)?;
        if data.state.members.contains_key(peer) || !data.state.removed.contains_key(peer) {
            return None;
        }
        let all = data.ordered();
        let end =
            all.iter().rposition(|(_, b, _)| b.action.removal().is_some_and(|removal| removal.member == *peer))?;
        Some(
            all[..=end]
                .iter()
                .filter(|(_, b, _)| b.seq > theirs.get(&b.author).copied().unwrap_or(0))
                .map(|(_, _, e)| (*e).clone())
                .collect(),
        )
    }

    pub fn vector(&self, server: &ServerId) -> VersionVector {
        let numbers = self.servers.get(server).into_iter().flat_map(|d| &d.numbers);
        numbers.map(|(author, numbers)| (*author, numbers.top)).collect()
    }

    /// Events a peer with `theirs` does not have yet, oldest first.
    pub fn missing_for(&self, server: &ServerId, theirs: &VersionVector) -> Vec<SignedEvent> {
        let Some(data) = self.servers.get(server) else { return Vec::new() };
        let lacks = |body: &Body| body.seq > theirs.get(&body.author).copied().unwrap_or(0);
        let mut missing: Vec<_> = data.events.iter().filter(|(_, (body, _))| lacks(body)).collect();
        missing.sort_by_key(|(id, (body, _))| (body.ts, **id));
        missing.into_iter().map(|(_, (_, event))| event.clone()).collect()
    }

    /// May this peer be sent this server's history? Members may, and so may
    /// someone holding a valid invite.
    pub fn may_sync(&self, server: &ServerId, peer: &Key, invite: Option<&Invite>) -> bool {
        let Some(state) = self.servers.get(server).map(|d| &d.state) else { return false };
        if !state.is_founded() || state.banned.contains(peer) {
            return false;
        }
        state.members.contains_key(peer)
            || invite.is_some_and(|i| {
                i.server == *server
                    && i.verify().is_ok()
                    && i.expires_ms > now_ms()
                    && state.members.contains_key(&i.issuer)
                    && state.still_good_for(i, peer)
            })
    }

    /// Everyone who shares a server with us.
    pub fn known_members(&self) -> BTreeSet<Key> {
        let me = self.me();
        self.my_servers()
            .iter()
            .filter_map(|id| self.server(id))
            .flat_map(|s| s.members.keys().copied())
            .filter(|k| *k != me)
            .collect()
    }

    pub fn set_peer_hint(&self, peer: &Key, hint: &[u8]) -> Result<()> {
        self.store.set_peer(peer, hint)
    }

    pub fn peer_hint(&self, peer: &Key) -> Option<Vec<u8>> {
        self.store.peer(peer).ok().flatten()
    }

    /// A preference kept on this computer only, such as the theme.
    pub fn setting(&self, key: &str) -> Option<String> {
        let bytes = self.store.meta_kept(&format!("setting/{key}")).ok()??;
        String::from_utf8(bytes).ok()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.store.set_meta_unhurried(&format!("setting/{key}"), value.as_bytes())
    }

    /// Stops waiting to join, or looking. What we saw of a server we were never on is forgotten.
    pub fn cancel_join(&mut self, server: ServerId) -> Result<()> {
        self.clear_pending(server)?;
        let me = self.me();
        if self.servers.get(&server).is_some_and(|data| data.last_number(&me) == 0) {
            self.store.forget_events(&server)?;
            self.store.remove_meta(&arriving_key(&server))?;
            self.servers.remove(&server);
            self.forget_old_pictures()?;
        }
        Ok(())
    }

    /// Only looks at a server we have an invite to, until `enter`.
    pub fn look(&mut self, server: ServerId) -> Result<()> {
        self.store.set_meta(&looking_key(&server), &[])?;
        self.looking.insert(server);
        Ok(())
    }

    /// What there is to see of a server we are looking at, once it has arrived.
    pub fn looking_at(&self, server: &ServerId) -> Option<&ServerState> {
        let data =
            self.servers.get(server).filter(|_| self.looking.contains(server) && self.pending.contains_key(server))?;
        Some(&data.state).filter(|state| state.is_founded() && !data.arriving)
    }

    /// Joins a server we have looked at. Returns what to tell the others.
    pub fn enter(&mut self, server: ServerId) -> Result<Vec<SignedEvent>> {
        ensure!(self.looking_at(&server).is_some(), "that server has not arrived yet");
        self.store.set_meta(&agreed_key(&server), &[])?;
        self.stop_looking(&server)?;
        Ok(self.ingest(server, Vec::new(), true)?.ours)
    }

    fn stop_looking(&mut self, server: &ServerId) -> Result<()> {
        self.looking.remove(server);
        self.store.remove_meta(&looking_key(server))
    }

    fn clear_pending(&mut self, server: ServerId) -> Result<()> {
        self.pending.remove(&server);
        self.stop_looking(&server)?;
        self.store.set_pending(&server, None)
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
