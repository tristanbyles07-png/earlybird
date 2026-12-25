//! Short invites and friend codes: what is left in the address book, and what is found there.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use earlybird_core::{FriendCard, FriendCode, Key, LeftInvite, SecretKey, ServerId, Ticket, TicketKind};
use iroh::{EndpointAddr, PublicKey};

use super::Hub;
use crate::wire::Frame;
use crate::{INVITE_LIFETIME_MS, InviteCode, lock};

const BOOK_TIMEOUT: Duration = Duration::from_secs(15);

impl Hub {
    /// Leaves a short invite, or the one we left not long ago.
    pub(super) async fn leave_invite(self: Arc<Self>, server: ServerId) -> Result<String> {
        let recent = lock(&self.shared.node).recent_invite(&server);
        let left = match recent {
            Some(left) => left,
            None => {
                let invite = lock(&self.shared.node).invite(server, INVITE_LIFETIME_MS)?;
                let ticket = tokio::task::spawn_blocking(|| Ticket::new(TicketKind::Invite)).await??;
                let left = LeftInvite {
                    text: ticket.text(),
                    server,
                    issued_ms: invite.issued_ms,
                    expires_ms: invite.expires_ms,
                    secret: ticket.secret().to_bytes(),
                    note: ticket.seal(&invite)?,
                };
                lock(&self.shared.node).add_left_invite(left.clone())?;
                left
            }
        };
        self.leave(&left).await?;
        Ok(left.text)
    }

    async fn leave(&self, left: &LeftInvite) -> Result<()> {
        self.leave_note(&SecretKey::from_bytes(&left.secret), &left.note).await
    }

    pub(super) async fn leave_note(&self, secret: &SecretKey, note: &str) -> Result<()> {
        let address = self.address();
        let left = self.book.leave(secret, note, &address);
        tokio::time::timeout(BOOK_TIMEOUT, left).await.context("the address book did not answer, are you online?")?
    }

    /// Leaves our friend code, with the name we go by now.
    pub(super) async fn friend_code(self: Arc<Self>, fresh: bool) -> Result<String> {
        let old = lock(&self.shared.node).friend_code();
        let (old, new) = tokio::task::spawn_blocking(move || {
            let old = old.map(|code| Ticket::parse(TicketKind::Friend, &code.text)).transpose()?;
            let new = (fresh || old.is_none()).then(|| Ticket::new(TicketKind::Friend)).transpose()?;
            anyhow::Ok((old, new))
        })
        .await??;
        if let Some(new) = &new {
            lock(&self.shared.node).set_friend_code(&FriendCode { text: new.text(), proof: new.proof() })?;
            // Nothing that anyone can open.
            if let Some(old) = &old
                && let Err(error) = self.leave_note(old.secret(), "-").await
            {
                tracing::debug!("the old friend code could not be taken away: {error:#}");
            }
        }
        let ticket = new.or(old).context("no friend code")?;
        let name = lock(&self.shared.node).display_name().context("choose your name first")?;
        self.leave_note(ticket.secret(), &ticket.seal_card(&FriendCard::new(self.me, &name))?).await?;
        Ok(ticket.text())
    }

    /// If we have ever given out a friend code.
    pub(super) async fn leave_card_again(self: Arc<Self>) {
        if lock(&self.shared.node).friend_code().is_none() {
            return;
        }
        if let Err(error) = self.friend_code(false).await {
            tracing::debug!("the friend code could not be left again: {error:#}");
        }
    }

    pub(super) async fn ask_friend(self: Arc<Self>, text: String, words: String) -> Result<Key> {
        let ticket = tokio::task::spawn_blocking(move || Ticket::parse(TicketKind::Friend, &text)).await??;
        let (note, address) =
            self.read_note(&ticket).await?.context("nobody has that friend code. Check each letter, or ask again")?;
        let FriendCard { key, name } = ticket.open_card(&note)?;
        {
            let mut node = lock(&self.shared.node);
            node.ask_friend(key, &name, Some(ticket.proof()), &words)?;
            if let Some(address) = address {
                node.set_peer_hint(&key, &postcard::to_stdvec(&address)?)?;
            }
        }
        // There may be an attempt under way to where they were before.
        if !lock(&self.peers).contains_key(&key) {
            lock(&self.dials).entry(key).or_default().busy = true;
            tokio::spawn(self.clone().dial(key));
        }
        self.settle_with(key);
        Ok(key)
    }

    /// Tells someone how things stand with them, now or once we meet.
    pub(super) fn settle_with(self: &Arc<Self>, key: Key) {
        self.tell_friend(&key);
        // As a friend they may have things for us, and we for them.
        self.hello(key);
        self.deliver();
        if let Some(dial) = lock(&self.dials).get_mut(&key) {
            dial.not_before = None;
        }
        self.dial_missing();
        self.changed();
    }

    pub(super) fn tell_friend(&self, key: &Key) {
        let peers = lock(&self.peers);
        let Some(peer) = peers.get(key) else { return };
        let node = lock(&self.shared.node);
        if let Some(said) = node.friend_news_for(key) {
            peer.frames.send(Frame::Friend(said));
        }
        if let Some(bird) = node.bird_for(key) {
            peer.frames.send(Frame::Bird(bird));
        }
    }

    /// Now and then, as the address book forgets.
    pub(super) async fn leave_invites_again(self: Arc<Self>) {
        let all = lock(&self.shared.node).left_invites();
        for left in all {
            if let Err(error) = self.leave(&left).await {
                tracing::debug!("an invite could not be left again: {error:#}");
            }
        }
        self.leave_card_again().await;
    }

    pub(super) async fn read_note(&self, ticket: &Ticket) -> Result<Option<(String, Option<EndpointAddr>)>> {
        let read = self.book.read(ticket.secret().public());
        tokio::time::timeout(BOOK_TIMEOUT, read).await.context("the address book did not answer, are you online?")?
    }

    pub(super) async fn read_invite(self: Arc<Self>, text: String) -> Result<InviteCode> {
        let ticket = tokio::task::spawn_blocking(move || Ticket::parse(TicketKind::Invite, &text)).await??;
        let missing = "no such invite. Check each letter, or ask for a new one: they last 7 days";
        let (note, address) = self.read_note(&ticket).await?.context(missing)?;
        let invite = ticket.open(&note)?;
        let address = address.map_or_else(|| PublicKey::from_bytes(&invite.issuer).map(EndpointAddr::new), Ok)?;
        Ok(InviteCode { invite, address })
    }
}
