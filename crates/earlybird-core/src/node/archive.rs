//! A server in a file: everything said on it, as each member signed it. It brings the server back on a new PC, for
//! someone who was on it, or lends its shape to a new one. It is not locked: whoever has the file can read it all.

use std::collections::BTreeMap;
use std::fmt::Write;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use super::Node;
use crate::state::replay;
use crate::{
    Action, ChannelKind, Checked, EventId, MAX_PICTURE_BYTES, Piece, ServerId, ServerState, SignedEvent, pieces,
};

const MAGIC: &[u8] = b"earlybird server 1\n";
/// Largest file to read back.
pub const MAX_ARCHIVE_BYTES: u64 = 1024 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Contents {
    server: ServerId,
    events: Vec<SignedEvent>,
    pictures: Vec<Vec<u8>>,
}

/// A server read from a file, with every signature checked.
pub struct Archive {
    server: ServerId,
    events: Vec<Checked>,
    pictures: Vec<Vec<u8>>,
    state: ServerState,
}

impl Archive {
    /// Takes a moment for a large one, and needs nothing of ours.
    pub fn read(data: &[u8]) -> Result<Self> {
        let data = data.strip_prefix(MAGIC).context("that is not a server saved by Earlybird")?;
        let Contents { server, events, pictures } = postcard::from_bytes(data).context("the file is damaged")?;
        let count = events.len();
        let mut events = Checked::all(events);
        ensure!(events.len() == count, "the file is damaged, or someone has changed it");
        events.retain(|event| event.body.server.map_or(event.id == server, |its| its == server));
        events.sort_by_key(|event| (event.body.ts, event.id));
        let state = replay(server, events.iter().map(|event| (&event.id, &event.body)));
        ensure!(state.is_founded(), "the beginning of that server is missing");
        Ok(Self { server, events, pictures, state })
    }

    pub fn server(&self) -> ServerId {
        self.server
    }

    pub fn state(&self) -> &ServerState {
        &self.state
    }
}

impl Node {
    /// Everything we have of a server.
    pub fn save_server(&self, server: &ServerId) -> Result<Vec<u8>> {
        ensure!(self.my_servers().contains(server), "you are not on that server");
        let data = self.servers.get(server).context("no such server")?;
        let events = data.events.iter().map(|(_, event)| event.clone()).collect();
        let pictures = data.state.files().filter_map(|id| self.picture(&id)).collect();
        let mut file = MAGIC.to_vec();
        file.extend(postcard::to_stdvec(&Contents { server: *server, events, pictures })?);
        Ok(file)
    }

    /// What was said on a server, to read with anything. `when` writes a time.
    pub fn write_out(&self, server: &ServerId, when: impl Fn(u64) -> String) -> Result<String> {
        ensure!(self.my_servers().contains(server), "you are not on that server");
        let state = self.server(server).context("no such server")?;
        let mut text = format!("{}\n", state.name);
        if !state.about.is_empty() {
            writeln!(text, "{}", state.about)?;
        }
        for channel in state.channels.iter().filter(|c| c.kind != ChannelKind::Voice) {
            let sign = if channel.kind == ChannelKind::Thread { "Thread: " } else { "#" };
            writeln!(text, "\n=== {sign}{} ===", channel.name)?;
            for message in state.messages(&channel.id) {
                let word = |piece: Piece| match piece {
                    Piece::Text(text) => text.to_owned(),
                    Piece::Custom(custom) => format!(":{}:", custom.name),
                    Piece::Shared(shared) => format!("[{}]", shared.name),
                    Piece::Tag(tag) => format!("@{}", state.name_tagged(&tag)),
                };
                let said: String = pieces(&message.text).into_iter().map(word).collect();
                let (who, said) = (state.name_of(&message.author), said.replace('\n', "\n    "));
                writeln!(text, "[{}] {who}: {said}", when(message.ts))?;
            }
        }
        Ok(text)
    }

    /// Brings back a server we were on. If we had it already, what was missing is added. If not, we say nothing there
    /// until we know that nobody has seen more of what we said than is in the file: see `catching_up`.
    pub fn bring_back(&mut self, archive: Archive) -> Result<ServerId> {
        let (server, me) = (archive.server, self.me());
        ensure!(archive.state.members.contains_key(&me), "you were not on that server when it was saved");
        if !self.my_servers().contains(&server) {
            ensure!(!self.is_deleted(&server), "that server was deleted: you can start a new one like it");
            let was_here = self.servers.get(&server).is_some_and(|data| data.state.is_founded());
            ensure!(!was_here, "you are no longer on that server: ask someone there for an invite");
            self.clear_pending(server)?;
            if archive.state.members.len() > 1 {
                self.store.set_meta(&catching_up_key(&server), &[])?;
                self.catching_up.insert(server, None);
            }
            self.servers.entry(server).or_default().state.id = server;
        }
        for picture in archive.pictures.iter().filter(|data| !data.is_empty() && data.len() <= MAX_PICTURE_BYTES) {
            self.add_picture(picture)?;
        }
        self.take_in(server, archive.events, false, false)?;
        self.forget_old_pictures()?;
        Ok(server)
    }

    /// A new server of our own with the channels, roles, emoji and rules of another. Nobody's messages come along: they
    /// were signed for the old one.
    pub fn start_like(&mut self, archive: &Archive, name: &str) -> Result<(ServerId, Vec<SignedEvent>)> {
        let old = &archive.state;
        let (server, mut events) = self.create_server(name)?;
        let made: Vec<(EventId, ChannelKind)> =
            self.server(&server).map_or_else(Vec::new, |s| s.channels.iter().map(|c| (c.id, c.kind)).collect());
        let mut act = |node: &mut Self, action: Action| -> Result<()> {
            events.push(node.append(server, action)?);
            Ok(())
        };
        let wanted: Vec<_> =
            old.channels.iter().filter(|c| c.gathering.is_none() && c.kind != ChannelKind::Thread).collect();
        for channel in &wanted {
            let there = self.server(&server).is_some_and(|s| {
                s.channels_of(channel.kind).any(|c| c.name.to_lowercase() == channel.name.to_lowercase())
            });
            if !there {
                let name = channel.name.clone();
                let voice = channel.kind == ChannelKind::Voice;
                let add = if voice { Action::CreateVoiceChannel { name } } else { Action::CreateChannel { name } };
                act(self, add)?;
            }
        }
        // The ones a new server starts with, unless the old one had them too.
        for (id, kind) in made {
            let name = self.server(&server).and_then(|s| s.channel(&id)).map(|c| c.name.to_lowercase());
            let kept = wanted.iter().any(|c| c.kind == kind && Some(c.name.to_lowercase()) == name);
            let others = self.server(&server).map_or(0, |s| s.channels_of(ChannelKind::Text).count());
            if !kept && (kind == ChannelKind::Voice || others > 1) {
                act(self, Action::ChangeChannel { channel: id, name: None })?;
            }
        }
        for role in &old.roles {
            act(self, Action::SetRole { change: None, info: role.info.clone() })?;
        }
        if !old.about.is_empty() || !old.rules.is_empty() {
            act(self, Action::SetAbout { about: old.about.clone(), rules: old.rules.clone() })?;
        }
        act(self, Action::SetAutoMod(old.automod.clone()))?;
        if let Some(view) = old.view {
            act(self, Action::SetView { view })?;
        }
        let files: BTreeMap<_, _> = archive.pictures.iter().map(|data| (crate::picture_id(data), data)).collect();
        for asset in &old.assets {
            if let Some(data) = files.get(&asset.file) {
                events.push(self.add_asset(server, asset.kind, &asset.name, data)?);
            }
        }
        Ok((server, events))
    }

    /// Whether we brought a server back from a file, and nobody has told us yet how much we had said there.
    pub fn is_catching_up(&self, server: &ServerId) -> bool {
        self.catching_up.contains_key(server)
    }

    /// Someone from there has this many of our events. Once that is no more than we have, we can go on. Returns
    /// whether that is now.
    pub fn heard_count(&mut self, server: &ServerId, theirs: &super::VersionVector) -> Result<bool> {
        let me = self.me();
        // Someone who has just joined knows nothing, which is no answer.
        if !theirs.is_empty()
            && let Some(said) = self.catching_up.get_mut(server)
        {
            *said = (*said).max(Some(theirs.get(&me).copied().unwrap_or(0)));
        }
        self.catch_up(server)
    }

    /// Goes on in a server brought back from a file, if we now have all we were told we said there.
    pub(super) fn catch_up(&mut self, server: &ServerId) -> Result<bool> {
        let me = self.me();
        let ours = self.servers.get(server).map_or(0, |data| data.last_number(&me));
        let enough = self.catching_up.get(server).is_some_and(|said| said.is_some_and(|said| said <= ours));
        if enough {
            self.carry_on(server)?;
        }
        Ok(enough)
    }

    /// Goes on in a server brought back from a file without asking anyone.
    pub fn carry_on(&mut self, server: &ServerId) -> Result<()> {
        self.catching_up.remove(server);
        self.store.remove_meta(&catching_up_key(server))
    }
}

pub(super) fn catching_up_key(server: &ServerId) -> String {
    format!("catching_up/{}", data_encoding::HEXLOWER.encode(server))
}
