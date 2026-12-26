//! What travels between two copies, and the invite text people pass around.

use anyhow::{Context, Result, ensure};
use data_encoding::BASE64URL_NOPAD;
use earlybird_core::{
    Bird, EventId, Friending, Invite, Key, Letter, Reads, ServerId, SignedEvent, TalkId, VersionVector,
};
use iroh::EndpointAddr;
use iroh::endpoint::{RecvStream, SendStream};
use serde::{Deserialize, Serialize};

use crate::guest::GuestSaid;

const MAX_FRAME: usize = 8 * 1024 * 1024;
/// What is set aside for something before any of it is here.
const FIRST_ROOM: usize = 64 * 1024;
const INVITE_PREFIX: &str = "earlybird:";

/// "Here is what I have of this server; send me the rest."
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Want {
    pub server: ServerId,
    pub have: VersionVector,
    /// Shown by someone the other side may not know as a member yet.
    pub invite: Option<Invite>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum Frame {
    Hello {
        address: Vec<u8>,
        wants: Vec<Want>,
    },
    Events {
        server: ServerId,
        events: Vec<SignedEvent>,
    },
    /// How to reach other members.
    Peers(Vec<(Key, Vec<u8>)>),
    /// How many events of the other side's we have, for each conversation with them.
    Talks(Vec<(TalkId, u64)>),
    /// Events of conversations, for them or for them to hold.
    Letters(Vec<Letter>),
    /// The letters that arrived.
    Got(Vec<EventId>),
    /// About being friends.
    Friend(Friending),
    /// About guests in a voice channel.
    Guest(GuestSaid),
    /// The bird its sender goes by. For friends, who may share no server with them.
    Bird(Bird),
    /// Messages of the other side's on this server, or in this conversation, that its sender has read, and when.
    Read {
        place: ServerId,
        reads: Reads,
    },
    /// The messages of which that is known now.
    ReadHeard(Vec<EventId>),
}

impl Frame {
    /// About how many bytes it takes.
    pub fn size(&self) -> usize {
        let events = |events: &mut dyn Iterator<Item = &SignedEvent>| -> usize {
            events.map(|event| event.bytes.len() + event.sig.len() + 100).sum()
        };
        200 + match self {
            Self::Events { events: all, .. } => events(&mut all.iter()),
            Self::Letters(all) => {
                events(&mut all.iter().map(|letter| &letter.event)) + all.iter().map(|l| l.to.len() * 32).sum::<usize>()
            }
            Self::Hello { wants, .. } => wants.iter().map(|want| 500 + want.have.len() * 40).sum(),
            Self::Peers(hints) => hints.iter().map(|(_, hint)| 32 + hint.len()).sum(),
            Self::Talks(counts) => counts.len() * 40,
            Self::Got(ids) | Self::ReadHeard(ids) => ids.len() * 32,
            Self::Read { reads, .. } => reads.len() * 40,
            Self::Friend(_) | Self::Guest(_) => 1000,
            Self::Bird(_) => 0,
        }
    }
}

pub(crate) async fn write_frame(send: &mut SendStream, frame: &Frame) -> Result<()> {
    let bytes = postcard::to_stdvec(frame)?;
    ensure!(bytes.len() <= MAX_FRAME, "too much to send at once");
    send.write_all(&(bytes.len() as u32).to_le_bytes()).await?;
    send.write_all(&bytes).await?;
    Ok(())
}

/// `None` for something that a later version says and we do not understand.
pub(crate) async fn read_frame(recv: &mut RecvStream) -> Result<Option<Frame>> {
    let mut length = [0; 4];
    recv.read_exact(&mut length).await?;
    let length = u32::from_le_bytes(length) as usize;
    ensure!(length <= MAX_FRAME, "the other side sent too much at once");
    let mut bytes = Vec::new();
    while bytes.len() < length {
        // Memory only for what has come, not for what they say will.
        let here = bytes.len();
        bytes.resize(length.min((here * 2).max(FIRST_ROOM)), 0);
        recv.read_exact(&mut bytes[here..]).await?;
    }
    Ok(postcard::from_bytes(&bytes).ok())
}

/// What one person copies and sends to a friend.
#[derive(Debug, Serialize, Deserialize)]
pub struct InviteCode {
    pub invite: Invite,
    /// Where to find whoever made the invite.
    pub address: EndpointAddr,
}

impl InviteCode {
    pub fn encode(&self) -> Result<String> {
        Ok(format!("{INVITE_PREFIX}{}", BASE64URL_NOPAD.encode(&postcard::to_stdvec(self)?)))
    }

    pub fn parse(text: &str) -> Result<Self> {
        // Chat apps like to wrap long lines.
        let text: String = text.split_whitespace().collect();
        let body = text.strip_prefix(INVITE_PREFIX).context("that is not an Earlybird invite")?;
        let damaged = "the invite is incomplete or damaged";
        let bytes = BASE64URL_NOPAD.decode(body.as_bytes()).context(damaged)?;
        postcard::from_bytes(&bytes).context(damaged)
    }
}
