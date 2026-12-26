//! Servers that an owner deleted. What was said there goes from every copy. What stays is who was on it and who could
//! decide that, without which nobody else could tell that it was deleted by someone who may.
//!
//! An owner who deletes a server without having heard that they are no owner any more ends it only for those who had not
//! heard either. A new invite brings those back, with all that was said.

use std::collections::BTreeSet;

use anyhow::Result;

use super::Node;
use super::copy::ServerData;
use super::sync::{VersionVector, lacks};
use crate::{Action, EventId, Invite, Key, ServerId, SignedEvent};

impl Node {
    /// Ends a server for everyone on it.
    pub fn delete_server(&mut self, server: ServerId) -> Result<SignedEvent> {
        let event = self.append(server, Action::DeleteServer)?;
        self.clear_pending(server)?;
        self.clear_out(server)?;
        self.dress_talks();
        self.forget_old_pictures()?;
        Ok(event)
    }

    pub(super) fn is_deleted(&self, server: &ServerId) -> bool {
        self.servers.get(server).is_some_and(|data| data.state.deleted.is_some())
    }

    /// Forgets what was said on a server, if it was deleted, and in its private channels.
    pub(super) fn clear_out(&mut self, server: ServerId) -> Result<()> {
        let me = self.me();
        if self.is_deleted(&server) {
            self.forget_channels_of(&server)?;
        }
        let Some(data) = self.servers.get(&server).filter(|data| data.state.deleted.is_some()) else { return Ok(()) };
        // Should we ever be back there, our own numbers must go on from the last one.
        let last = data.last_number(&me);
        let said = data.events.iter_ids().filter(|(_, body)| body.action.is_talk());
        let said = said.filter(|(_, body)| body.author != me || body.seq != last);
        let ids: Vec<EventId> = said.map(|((_, id), _)| id).collect();
        if ids.is_empty() {
            return Ok(());
        }
        let gone: BTreeSet<EventId> = ids.iter().copied().collect();
        let mut rest = ServerData { arriving: data.arriving, ..ServerData::default() };
        for (id, body) in data.events.bodies().filter(|(id, _)| !gone.contains(*id)) {
            if let Some(event) = data.events.event(id) {
                rest.add(*id, body.clone(), event.clone());
            }
        }
        rest.rebuild(server);
        self.store.remove_events(&server, &ids)?;
        self.servers.insert(server, rest);
        self.tidy_reads()
    }

    /// Whether someone was on a server when it was deleted, or was let in by someone who was, and is to be told so.
    pub fn is_to_hear_of_the_end(&self, server: &ServerId, who: &Key, invite: Option<&Invite>) -> bool {
        let Some(state) = self.servers.get(server).map(|data| &data.state) else { return false };
        let Some(deleted) = &state.deleted else { return false };
        let let_in = |invite: &Invite| {
            let good = invite.server == *server && invite.verify().is_ok() && state.still_good_for(invite, who);
            good && deleted.people.contains(&invite.issuer) && !state.banned.contains(who)
        };
        deleted.people.contains(who) || invite.is_some_and(let_in)
    }

    /// For them: what shows that it was deleted, as far as they do not have it yet.
    pub fn end_of(
        &self,
        server: &ServerId,
        who: &Key,
        invite: Option<&Invite>,
        theirs: &VersionVector,
    ) -> Option<Vec<SignedEvent>> {
        if !self.is_to_hear_of_the_end(server, who, invite) {
            return None;
        }
        let events = self.servers.get(server)?.events.iter();
        Some(events.filter(|(body, _)| lacks(theirs, body)).map(|(_, event)| event.clone()).collect())
    }
}
