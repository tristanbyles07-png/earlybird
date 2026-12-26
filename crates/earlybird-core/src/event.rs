use anyhow::{Context, Result, bail, ensure};
use iroh_base::{PublicKey, SecretKey, Signature};
use serde::{Deserialize, Serialize};

use crate::{AssetKind, AutoMod, Bird, EventId, Invite, Key, PictureId, Pictures, RoleInfo, ServerId};

/// Largest signed event accepted from anyone.
const MAX_BODY_BYTES: usize = 16 * 1024;

/// Separates event signatures from any other use of the same key.
const DOMAIN: &[u8] = b"earlybird/event/1";

/// Something planned, such as a film night.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gathering {
    pub name: String,
    pub about: String,
    /// In milliseconds since 1970, so it is the same moment in every time zone.
    pub starts: u64,
    pub ends: u64,
    /// The channel it is in, if it is in one.
    pub channel: Option<EventId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    CreateServer {
        name: String,
        display_name: String,
    },
    Join {
        invite: Invite,
        display_name: String,
    },
    CreateChannel {
        name: String,
    },
    Post {
        channel: EventId,
        text: String,
        reply_to: Option<EventId>,
    },
    Edit {
        target: EventId,
        text: String,
    },
    Delete {
        target: EventId,
    },
    React {
        target: EventId,
        emoji: String,
        on: bool,
    },
    SetName {
        display_name: String,
    },
    /// `after_seq` is the last event of theirs the moderator had seen. Anything
    /// numbered later is ignored, so a removed member cannot backdate messages.
    Remove {
        member: Key,
        after_seq: u64,
        ban: bool,
    },
    Unban {
        member: Key,
    },
    SetAdmin {
        member: Key,
        admin: bool,
    },
    Leave,
    // New kinds go at the end: an event is stored as its position in this list.
    CreateVoiceChannel {
        name: String,
    },
    /// Which pictures its author goes by now. The pictures themselves travel separately, to whoever lacks them.
    SetPictures(Pictures),
    /// Stands for anything a newer version made that this one cannot read. It is kept and passed on as it came.
    Later,
    AddAsset {
        kind: AssetKind,
        name: String,
        file: PictureId,
    },
    RemoveAsset {
        asset: EventId,
    },
    /// Plans something, or changes what `change` planned.
    Schedule {
        change: Option<EventId>,
        gathering: Gathering,
    },
    CallOff {
        gathering: EventId,
    },
    /// Whether its author means to come.
    Attend {
        gathering: EventId,
        going: bool,
    },
    SetAutoMod(AutoMod),
    /// Adds a role, or changes one.
    SetRole {
        change: Option<EventId>,
        info: RoleInfo,
    },
    RemoveRole {
        role: EventId,
    },
    /// Gives someone a role, until then if there is a time, or takes it away.
    GiveRole {
        role: EventId,
        member: Key,
        on: bool,
        until: Option<u64>,
    },
    /// All roles, the first one first. The first of someone's gives them its colour.
    OrderRoles(Vec<EventId>),
    /// Gives a channel another name, or removes it.
    ChangeChannel {
        channel: EventId,
        name: Option<String>,
    },
    /// Adds a channel that is open only while something planned goes on.
    OpenFor {
        gathering: EventId,
        name: String,
        voice: bool,
    },
    /// Starts a channel of its own for what follows from a message.
    OpenThread {
        message: EventId,
        name: String,
    },
    /// A message that answers several others.
    PostTo {
        channel: EventId,
        text: String,
        replies: Vec<EventId>,
    },
    /// Like `Remove`, and says why.
    RemoveFor {
        member: Key,
        after_seq: u64,
        ban: bool,
        why: String,
    },
    SetOwner {
        member: Key,
        owner: bool,
    },
    /// What the server is about, and what it asks of its people.
    SetAbout {
        about: String,
        rules: String,
    },
    /// Gives the server another name.
    RenameServer {
        name: String,
    },
    /// Chooses the view a server has, by its number. One that a copy does not know counts as not chosen there.
    SetView {
        view: u8,
    },
    /// Keeps a message at hand for everyone in its channel, or no longer.
    Pin {
        target: EventId,
        on: bool,
    },
    /// Which bird its author goes by now.
    SetBird(Bird),
    /// Ends the server for everyone: see `ServerState::deleted`.
    DeleteServer,
}

/// Someone being put out of a server: see `Action::Remove`.
#[derive(Clone, Copy, Debug)]
pub struct Removal<'a> {
    pub member: Key,
    pub after_seq: u64,
    pub ban: bool,
    pub why: &'a str,
}

impl Action {
    /// The message that this does something to.
    pub(crate) fn target(&self) -> Option<&EventId> {
        match self {
            Self::Edit { target, .. }
            | Self::Delete { target }
            | Self::React { target, .. }
            | Self::Pin { target, .. } => Some(target),
            Self::OpenThread { message, .. } => Some(message),
            _ => None,
        }
    }

    /// Whether it is part of what people say to each other. Nobody's rights hang on any of it.
    pub(crate) fn is_talk(&self) -> bool {
        matches!(
            self,
            Self::Post { .. }
                | Self::PostTo { .. }
                | Self::Edit { .. }
                | Self::Delete { .. }
                | Self::React { .. }
                | Self::OpenThread { .. }
                | Self::Pin { .. }
        )
    }

    pub fn removal(&self) -> Option<Removal<'_>> {
        match self {
            Self::Remove { member, after_seq, ban } => {
                Some(Removal { member: *member, after_seq: *after_seq, ban: *ban, why: "" })
            }
            Self::RemoveFor { member, after_seq, ban, why } => {
                Some(Removal { member: *member, after_seq: *after_seq, ban: *ban, why })
            }
            _ => None,
        }
    }
}

/// How many kinds of action this version knows.
const KNOWN_ACTIONS: u32 = 37;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Body {
    /// `None` only for `CreateServer`, whose own id becomes the server id.
    pub server: Option<ServerId>,
    pub author: Key,
    /// 1, 2, 3, ... for each author on each server. Used to sync.
    pub seq: u64,
    /// Never earlier than anything the author had seen, so replies sort after
    /// what they reply to even when clocks disagree.
    pub ts: u64,
    pub action: Action,
}

/// An event exactly as it travels and is stored: the signed bytes and signature.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedEvent {
    pub bytes: Vec<u8>,
    pub sig: Vec<u8>,
}

/// An event whose signature has been checked. That takes a while, and needs nothing of ours: do it before taking hold
/// of a `Node` that others wait for.
pub struct Checked {
    pub(crate) id: EventId,
    pub(crate) body: Body,
    pub(crate) event: SignedEvent,
}

impl Checked {
    /// Those of `events` that are what they claim to be.
    pub fn all(events: Vec<SignedEvent>) -> Vec<Self> {
        side_by_side(events, |event| Some(Self { id: event.id(), body: event.verify().ok()?, event }))
    }
}

/// Checks each of `all`, and keeps what comes of it in the same order. A long history goes over all of the processor.
pub(crate) fn side_by_side<T: Send, U: Send>(mut all: Vec<T>, check: impl Fn(T) -> Option<U> + Sync) -> Vec<U> {
    /// So many are worth another thread.
    const SHARE: usize = 200;
    let threads = std::thread::available_parallelism().map_or(1, usize::from).min(all.len() / SHARE).max(1);
    let share = all.len().div_ceil(threads);
    std::thread::scope(|scope| {
        let others: Vec<_> = (1..threads)
            .rev()
            .map(|n| {
                let (part, check) = (all.split_off(all.len().min(n * share)), &check);
                scope.spawn(move || part.into_iter().filter_map(check).collect::<Vec<_>>())
            })
            .collect();
        let mut checked: Vec<U> = all.into_iter().filter_map(&check).collect();
        for part in others.into_iter().rev() {
            match part.join() {
                Ok(part) => checked.extend(part),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        checked
    })
}

fn signing_input(bytes: &[u8]) -> Vec<u8> {
    [DOMAIN, bytes].concat()
}

impl SignedEvent {
    pub fn sign(body: &Body, secret: &SecretKey) -> Result<Self> {
        ensure!(body.author == *secret.public().as_bytes(), "author is not the signing key");
        let bytes = postcard::to_stdvec(body)?;
        ensure!(bytes.len() <= MAX_BODY_BYTES, "that is too long to send");
        let sig = secret.sign(&signing_input(&bytes)).to_bytes().to_vec();
        Ok(Self { bytes, sig })
    }

    pub fn id(&self) -> EventId {
        *blake3::hash(&self.bytes).as_bytes()
    }

    /// Reads the body without checking the signature. Only for events we
    /// verified before storing them.
    pub(crate) fn decode(&self) -> Result<Body> {
        ensure!(self.bytes.len() <= MAX_BODY_BYTES, "event too large");
        type Start = (Option<ServerId>, Key, u64, u64, u32);
        let ((server, author, seq, ts, action), _) = postcard::take_from_bytes::<Start>(&self.bytes)?;
        if action >= KNOWN_ACTIONS {
            return Ok(Body { server, author, seq, ts, action: Action::Later });
        }
        let (body, rest): (Body, &[u8]) = postcard::take_from_bytes(&self.bytes)?;
        if !rest.is_empty() {
            bail!("unexpected bytes after event");
        }
        Ok(body)
    }

    /// Whether it puts `member` out of its server. Only for events that were checked.
    pub fn puts_out(&self, member: &Key) -> bool {
        self.decode().is_ok_and(|body| body.action.removal().is_some_and(|removal| removal.member == *member))
    }

    /// Decodes the body and checks that its author really signed it.
    pub fn verify(&self) -> Result<Body> {
        let body = self.decode()?;
        let author = PublicKey::from_bytes(&body.author).context("bad author key")?;
        let sig: [u8; 64] = self.sig.as_slice().try_into().context("bad signature length")?;
        author.verify(&signing_input(&self.bytes), &Signature::from_bytes(&sig)).context("bad signature")?;
        ensure!(body.seq >= 1, "sequence starts at 1");
        ensure!(
            matches!(body.action, Action::CreateServer { .. }) == body.server.is_none(),
            "only the first event has no server id"
        );
        Ok(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_history_is_checked_in_order_and_without_what_was_forged() {
        let secret = SecretKey::generate();
        let author = *secret.public().as_bytes();
        let mut events: Vec<SignedEvent> = (1..=1500)
            .map(|seq| Body { server: Some([3; 32]), author, seq, ts: seq, action: Action::Leave })
            .map(|body| SignedEvent::sign(&body, &secret).unwrap())
            .collect();
        for forged in [0, 777, 1499] {
            events[forged].sig[5] ^= 1;
        }
        let checked: Vec<u64> = Checked::all(events).iter().map(|event| event.body.seq).collect();
        let expected: Vec<u64> = (1..=1500).filter(|seq| ![1, 778, 1500].contains(seq)).collect();
        assert_eq!(checked, expected);
        assert!(Checked::all(Vec::new()).is_empty());
    }

    #[test]
    fn what_a_newer_version_made_is_kept_unread() {
        let secret = SecretKey::generate();
        let author = *secret.public().as_bytes();
        let last = Action::DeleteServer;
        assert_eq!(postcard::to_stdvec(&last).unwrap()[0] as u32, KNOWN_ACTIONS - 1, "count the new kind");
        let mut bytes = postcard::to_stdvec(&(Some([3u8; 32]), author, 5u64, 9u64)).unwrap();
        bytes.extend([KNOWN_ACTIONS as u8, 1, 2, 3]);
        let sig = secret.sign(&signing_input(&bytes)).to_bytes().to_vec();
        let body = SignedEvent { bytes, sig }.verify().unwrap();
        assert_eq!(body, Body { server: Some([3; 32]), author, seq: 5, ts: 9, action: Action::Later });
    }
}
