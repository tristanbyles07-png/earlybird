use anyhow::{Context, Result};
use iroh_base::{PublicKey, SecretKey, Signature};
use serde::{Deserialize, Serialize};

use crate::{Key, ServerId};

const DOMAIN: &[u8] = b"earlybird/invite/1";

/// Permission to join one server until it expires, signed by a member. Every
/// member can check it alone, so no host has to be online to approve a join.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invite {
    pub server: ServerId,
    pub issuer: Key,
    /// A member removed after this moment cannot use the invite.
    pub issued_ms: u64,
    pub expires_ms: u64,
    pub nonce: [u8; 16],
    pub sig: Vec<u8>,
}

impl Invite {
    pub fn new(server: ServerId, secret: &SecretKey, issued_ms: u64, expires_ms: u64) -> Result<Self> {
        let mut nonce = [0u8; 16];
        getrandom::fill(&mut nonce).map_err(|e| anyhow::anyhow!("no random numbers: {e}"))?;
        let mut invite =
            Self { server, issuer: *secret.public().as_bytes(), issued_ms, expires_ms, nonce, sig: Vec::new() };
        invite.sig = secret.sign(&invite.signing_input()).to_bytes().to_vec();
        Ok(invite)
    }

    fn signing_input(&self) -> Vec<u8> {
        let mut out = DOMAIN.to_vec();
        out.extend_from_slice(&self.server);
        out.extend_from_slice(&self.issuer);
        out.extend_from_slice(&self.issued_ms.to_le_bytes());
        out.extend_from_slice(&self.expires_ms.to_le_bytes());
        out.extend_from_slice(&self.nonce);
        out
    }

    /// Checks the signature only. Whether the issuer is still a member is
    /// decided against the server's state.
    pub fn verify(&self) -> Result<()> {
        let issuer = PublicKey::from_bytes(&self.issuer).context("bad issuer key")?;
        let sig: [u8; 64] = self.sig.as_slice().try_into().context("bad signature length")?;
        issuer.verify(&self.signing_input(), &Signature::from_bytes(&sig)).context("the invite has been altered")
    }
}
