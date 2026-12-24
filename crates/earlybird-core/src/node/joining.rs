//! Invites, and joining servers with them.

use anyhow::{Result, ensure};
use data_encoding::HEXLOWER;
use serde::{Deserialize, Serialize};

use super::{Node, arriving_key};
use crate::{Action, Invite, ServerId, ServerState, SignedEvent, now_ms};

/// Where the short invites we have left are stored.
const LEFT_INVITES: &str = "left_invites";
/// How long asking for an invite again gives the same one.
const REUSE_MS: u64 = 24 * 60 * 60 * 1000;

/// Set once someone has joined a server knowing its rules.
pub(super) fn agreed_key(server: &ServerId) -> String {
    format!("agreed/{}", HEXLOWER.encode(server))
}

pub(super) fn looking_key(server: &ServerId) -> String {
    format!("looking/{}", HEXLOWER.encode(server))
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
    pub fn pending_invites(&self) -> Vec<Invite> {
        self.pending.values().cloned().collect()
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

    /// The invite we are still waiting to use for `server`, if any.
    pub fn pending_invite(&self, server: &ServerId) -> Option<&Invite> {
        self.pending.get(server)
    }

    /// The invite we joined with, to show peers that have not seen our join.
    pub fn my_invite(&self, server: &ServerId) -> Option<Invite> {
        let data = self.servers.get(server)?;
        let (_, id) = data.joins.get(&self.me())?;
        match &data.events.body(id)?.action {
            Action::Join { invite, .. } => Some(invite.clone()),
            _ => None,
        }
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

    pub(super) fn clear_pending(&mut self, server: ServerId) -> Result<()> {
        self.pending.remove(&server);
        self.stop_looking(&server)?;
        self.store.set_pending(&server, None)
    }
}
