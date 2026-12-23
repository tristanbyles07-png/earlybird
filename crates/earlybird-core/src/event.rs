use anyhow::{Context, Result, bail, ensure};
use iroh_base::{PublicKey, SecretKey, Signature};
use serde::{Deserialize, Serialize};

use crate::{EventId, Invite, Key, ServerId};

/// Largest signed event accepted from anyone.
pub const MAX_BODY_BYTES: usize = 16 * 1024;

/// Separates event signatures from any other use of the same key.
const DOMAIN: &[u8] = b"earlybird/event/1";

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
}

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
        let (body, rest): (Body, &[u8]) = postcard::take_from_bytes(&self.bytes)?;
        if !rest.is_empty() {
            bail!("unexpected bytes after event");
        }
        Ok(body)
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
