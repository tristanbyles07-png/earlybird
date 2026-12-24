//! Guests: people a member lets into one voice channel, who do not join the server. A pass, signed by that member, is
//! all they have. Everyone in the channel checks it alone, against their own copy of the server.

use anyhow::{Context, Result, anyhow};
use iroh_base::{PublicKey, SecretKey, Signature};
use serde::{Deserialize, Serialize};

use crate::{ChannelKind, EventId, Key, Power, ServerId, ServerState};

/// How long an invitation to a call works, and how long a guest can stay.
pub const GUEST_LIFETIME_MS: u64 = 12 * 60 * 60 * 1000;
/// How far apart people's clocks may be.
const CLOCKS_MS: u64 = 60 * 60 * 1000;

/// "They may be in this voice channel until then."
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuestPass {
    pub server: ServerId,
    pub channel: EventId,
    pub guest: Key,
    pub issuer: Key,
    pub expires_ms: u64,
    pub nonce: [u8; 16],
    pub sig: Vec<u8>,
}

/// "That pass is no longer good."
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PutOut {
    pub pass: GuestPass,
    pub by: Key,
    pub sig: Vec<u8>,
}

fn check(key: &Key, input: &[u8], sig: &[u8]) -> Result<()> {
    let key = PublicKey::from_bytes(key).context("bad key")?;
    let sig: [u8; 64] = sig.try_into().context("bad signature length")?;
    key.verify(input, &Signature::from_bytes(&sig)).context("it has been altered")
}

impl GuestPass {
    pub fn new(server: ServerId, channel: EventId, guest: Key, secret: &SecretKey, expires_ms: u64) -> Result<Self> {
        let mut nonce = [0u8; 16];
        getrandom::fill(&mut nonce).map_err(|e| anyhow!("no random numbers: {e}"))?;
        let issuer = *secret.public().as_bytes();
        let mut pass = Self { server, channel, guest, issuer, expires_ms, nonce, sig: Vec::new() };
        pass.sig = secret.sign(&pass.signing_input()).to_bytes().to_vec();
        Ok(pass)
    }

    fn signing_input(&self) -> Vec<u8> {
        let (expires, domain) = (self.expires_ms.to_le_bytes(), &b"earlybird/guest-pass/1"[..]);
        [domain, &self.server, &self.channel, &self.guest, &self.issuer, &expires, &self.nonce].concat()
    }

    /// Checks the signature only.
    pub fn verify(&self) -> Result<()> {
        check(&self.issuer, &self.signing_input(), &self.sig)
    }
}

impl PutOut {
    pub fn new(pass: GuestPass, secret: &SecretKey) -> Self {
        let mut out = Self { pass, by: *secret.public().as_bytes(), sig: Vec::new() };
        out.sig = secret.sign(&out.signing_input()).to_bytes().to_vec();
        out
    }

    fn signing_input(&self) -> Vec<u8> {
        [&b"earlybird/put-out/1"[..], &self.pass.signing_input(), &self.by].concat()
    }

    /// Checks the signatures only.
    pub fn verify(&self) -> Result<()> {
        self.pass.verify()?;
        check(&self.by, &self.signing_input(), &self.sig)
    }
}

impl ServerState {
    /// Whether a pass, whose signature was checked, is good now.
    pub fn lets_in(&self, pass: &GuestPass, at_ms: u64) -> bool {
        pass.server == self.id
            && at_ms < pass.expires_ms
            && pass.expires_ms <= at_ms.saturating_add(GUEST_LIFETIME_MS + CLOCKS_MS)
            && self.members.contains_key(&pass.issuer)
            && !self.banned.contains(&pass.guest)
            && self.channel(&pass.channel).is_some_and(|channel| channel.kind == ChannelKind::Voice)
    }

    /// Those who look after people, and whoever let the guest in.
    pub fn may_put_out(&self, who: &Key, pass: &GuestPass, at_ms: u64) -> bool {
        pass.server == self.id
            && self.members.contains_key(who)
            && (*who == pass.issuer || self.may(who, Power::People, at_ms))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pass_is_for_one_person_and_cannot_be_changed() {
        let (ada, eve) = (SecretKey::from_bytes(&[1; 32]), SecretKey::from_bytes(&[2; 32]));
        let pass = GuestPass::new([7; 32], [8; 32], [9; 32], &ada, 1000).unwrap();
        pass.verify().unwrap();
        for changed in [
            GuestPass { guest: [3; 32], ..pass.clone() },
            GuestPass { channel: [3; 32], ..pass.clone() },
            GuestPass { expires_ms: 9000, ..pass.clone() },
            GuestPass { issuer: *eve.public().as_bytes(), ..pass.clone() },
        ] {
            assert!(changed.verify().is_err());
        }
        let out = PutOut::new(pass.clone(), &eve);
        out.verify().unwrap();
        assert_ne!(out.pass, GuestPass::new([7; 32], [8; 32], [9; 32], &ada, 1000).unwrap(), "a new pass is new");
        assert!(PutOut { by: *ada.public().as_bytes(), ..out }.verify().is_err());
    }
}
