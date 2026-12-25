//! Calls, guests in them, and what everyone is doing.

use anyhow::{Context, Result, ensure};
use earlybird_core::{ChannelKind, EventId, Key, PictureId, PutOut, ServerId, now_ms};

use super::Client;
use crate::voice::{self, Mood, Status, VoiceMember, VoiceSpot};
use crate::{Command, Said, Visiting, guest, lock};

impl Client {
    /// Joins a voice channel, leaving any other. Others are told; the sound
    /// itself goes through `voice_heard` and `voice_said`.
    pub fn join_voice(&self, server: ServerId, channel: EventId, muted: bool, deafened: bool) -> Result<()> {
        let visiting = self.visiting().is_some_and(|place| (place.server, place.channel) == (server, channel));
        if !visiting {
            let node = self.node();
            let state = node.server(&server).context("no such server")?;
            ensure!(state.members.contains_key(&node.me()), "you are not a member");
            let room = state.channel(&channel).filter(|c| c.kind == ChannelKind::Voice);
            let room = room.context("no such voice channel")?;
            ensure!(state.is_open(room, now_ms()), "that channel is only open while its event goes on");
        }
        // Screens are shared within a channel.
        self.stop_sharing();
        self.stop_watching();
        if !visiting {
            self.end_visit();
        }
        lock(&self.shared.voice).mine = Some(VoiceSpot { server, channel, muted, deafened });
        self.send(Command::Voice);
        Ok(())
    }

    pub fn leave_voice(&self) {
        self.stop_sharing();
        self.stop_watching();
        lock(&self.shared.voice).mine = None;
        self.send(Command::Voice);
        self.end_visit();
    }

    /// Makes an invitation to the voice channel we are in, such as Earlybird/+KJEvSVbhk, for people who are not on the
    /// server. It works for 12 hours, while we have Earlybird open. The answer comes once it can be used.
    pub fn invite_guest(&self) -> async_channel::Receiver<Result<String>> {
        self.ask(|answer| Command::InviteGuest { answer })
    }

    /// Uses such an invitation. The answer comes once we are let in, and says which channel to join.
    pub fn visit(&self, text: &str) -> async_channel::Receiver<Result<Visiting>> {
        self.ask(|answer| Command::Visit { text: text.to_owned(), answer })
    }

    /// The channel we are a guest in, or may be.
    pub fn visiting(&self) -> Option<Visiting> {
        lock(&self.shared.guests).visiting().cloned()
    }

    fn end_visit(&self) {
        if let Some(visit) = lock(&self.shared.guests).visit.take() {
            self.send(Command::EndVisit(Box::new(visit)));
        }
    }

    /// What someone is called that we only know from a call with guests.
    pub fn guest_name(&self, key: &Key) -> Option<String> {
        lock(&self.shared.guests).name_of(key)
    }

    /// Who let this guest in. `None` for anyone who is not a guest of ours.
    pub fn let_in_by(&self, key: &Key) -> Option<Key> {
        lock(&self.shared.guests).guests.get(key).map(|guest| guest.pass.issuer)
    }

    pub fn may_put_out(&self, key: &Key) -> bool {
        let node = self.node();
        let board = lock(&self.shared.guests);
        let Some(pass) = board.guests.get(key).map(|guest| &guest.pass) else { return false };
        node.server(&pass.server).is_some_and(|state| state.may_put_out(&node.me(), pass, now_ms()))
    }

    /// Puts a guest out of the call. They cannot come back without a new invitation.
    pub fn put_out(&self, key: &Key) -> Result<()> {
        ensure!(self.may_put_out(key), "only whoever let them in, or someone who looks after people, can do that");
        let out = {
            let node = self.node();
            let pass = lock(&self.shared.guests).guests.get(key).map(|guest| guest.pass.clone());
            PutOut::new(pass.context("they have left")?, &node.secret_key())
        };
        self.send(Command::PutOut(Box::new(out)));
        Ok(())
    }

    /// Changes what others see us doing.
    pub fn set_status(&self, status: Status) {
        let status = status.tidy();
        if std::mem::replace(&mut lock(&self.shared.status).mine, status.clone()) != status {
            self.send(Command::Status);
        }
    }

    /// What someone says they are doing, ourselves included.
    pub fn status_of(&self, key: &Key) -> Status {
        // Not both locks at once.
        let me = self.node().me();
        let board = lock(&self.shared.status);
        if *key == me {
            return board.mine.clone();
        }
        board.others.get(key).map(|(status, _)| status.clone()).unwrap_or_default()
    }

    /// Changes whether others see that we can be reached.
    pub fn set_mood(&self, mood: Mood) {
        if std::mem::replace(&mut lock(&self.shared.status).mood, mood) != mood {
            self.send(Command::Status);
        }
    }

    /// Whether someone says they can be reached, ourselves included.
    pub fn mood_of(&self, key: &Key) -> Mood {
        // Not both locks at once.
        let me = self.node().me();
        let board = lock(&self.shared.status);
        if *key == me {
            return board.mood;
        }
        board.moods.get(key).map(|(mood, _)| *mood).unwrap_or_default()
    }

    /// Plays a sound from the server's soundboard to everyone in our voice channel. `Update::Sound` comes for us too.
    pub fn play_sound(&self, sound: PictureId) -> Result<()> {
        let spot = self.voice().context("join a voice channel first")?;
        ensure!(voice::on_board(&self.node(), &spot.server, &sound), "that sound is not on this server");
        self.send(Command::Sound(sound));
        Ok(())
    }

    /// Shows others whether we are muted or deafened.
    pub fn set_voice_flags(&self, muted: bool, deafened: bool) {
        if let Some(mine) = lock(&self.shared.voice).mine.as_mut() {
            (mine.muted, mine.deafened) = (muted, deafened);
        }
        self.send(Command::Voice);
    }

    /// Where we are in voice. Becomes `None` if we are removed from the server.
    pub fn voice(&self) -> Option<VoiceSpot> {
        lock(&self.shared.voice).mine
    }

    /// The others in a voice channel.
    pub fn voice_members(&self, server: ServerId, channel: EventId) -> Vec<VoiceMember> {
        let mut members: Vec<_> = lock(&self.shared.voice)
            .others
            .iter()
            .filter(|(_, p)| p.spot.server == server && p.spot.channel == channel)
            .map(|(key, p)| VoiceMember { key: *key, muted: p.spot.muted, deafened: p.spot.deafened })
            .collect();
        let node = self.node();
        let spot = VoiceSpot { server, channel, muted: false, deafened: false };
        members.retain(|m| guest::together(&node, &self.shared.guests, &spot, &m.key));
        members
    }

    /// Audio from the others in our voice channel: (who, number, packet).
    pub fn voice_heard(&self) -> async_channel::Receiver<(Key, u32, Vec<u8>)> {
        self.network.heard.clone()
    }

    /// Takes our own audio to the others in our voice channel.
    pub fn voice_said(&self) -> async_channel::Sender<Said> {
        self.network.said.clone()
    }

    /// How many in our voice channel have a connection too weak for our full voice. They get the light one.
    pub fn weak_lines(&self) -> usize {
        lock(&self.shared.voice).lines.values().filter(|line| line.weak).count()
    }
}
