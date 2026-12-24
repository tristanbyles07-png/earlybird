//! A copy of someone's identity to keep somewhere safe, as text locked with a passphrase. It holds the key and their
//! name, not messages: friends have those, and send them once a new invite brings the person back.

use anyhow::{Context, Result, anyhow, ensure};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use data_encoding::BASE64URL_NOPAD;
use iroh_base::SecretKey;
use serde::{Deserialize, Serialize};

const PREFIX: &str = "earlybird-key:";
/// Says how the rest was made, so a later version can change it and still read this.
const FORMAT: u8 = 1;
const SALT: usize = 16;
const NONCE: usize = 24;
const HEAD: usize = 1 + SALT + NONCE;
/// Whoever finds a backup can guess at its passphrase for as long as they like, so a short one will not do.
pub const MIN_PASSPHRASE_CHARS: usize = 12;

#[derive(Clone, Serialize, Deserialize)]
pub struct Backup {
    secret: [u8; 32],
    name: Option<String>,
}

impl Backup {
    pub(crate) fn new(secret: &SecretKey, name: Option<String>) -> Self {
        Self { secret: secret.to_bytes(), name }
    }

    pub(crate) fn secret(&self) -> SecretKey {
        SecretKey::from_bytes(&self.secret)
    }

    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// The backup as text that only `passphrase` opens. Takes a moment, on purpose.
    pub fn seal(&self, passphrase: &str) -> Result<String> {
        ensure!(
            passphrase.chars().count() >= MIN_PASSPHRASE_CHARS,
            "use a passphrase of at least {MIN_PASSPHRASE_CHARS} characters, such as four unrelated words"
        );
        let mut head = [0; HEAD];
        getrandom::fill(&mut head[1..]).map_err(|e| anyhow!("no random numbers: {e}"))?;
        head[0] = FORMAT;
        let contents = postcard::to_stdvec(self)?;
        let sealed = cipher(passphrase, &head)?
            .encrypt(&nonce(&head)?, Payload { msg: &contents, aad: &head })
            .map_err(|_| anyhow!("cannot encrypt the backup"))?;
        Ok(format!("{PREFIX}{}", BASE64URL_NOPAD.encode(&[&head[..], &sealed].concat())))
    }

    pub fn open(text: &str, passphrase: &str) -> Result<Self> {
        let text: String = text.split_whitespace().collect();
        let body =
            text.strip_prefix(PREFIX).context("that is not an Earlybird backup: it starts with earlybird-key:")?;
        let damaged = "the backup is incomplete or damaged";
        let bytes = BASE64URL_NOPAD.decode(body.as_bytes()).context(damaged)?;
        ensure!(bytes.first().is_none_or(|format| *format == FORMAT), "that backup needs a newer version of Earlybird");
        let (head, sealed) = bytes.split_first_chunk::<HEAD>().context(damaged)?;
        let contents = cipher(passphrase, head)?
            .decrypt(&nonce(head)?, Payload { msg: sealed, aad: head })
            .map_err(|_| anyhow!("wrong passphrase, or part of the backup is missing"))?;
        postcard::from_bytes(&contents).context(damaged)
    }
}

fn nonce(head: &[u8; HEAD]) -> Result<XNonce> {
    XNonce::try_from(&head[1 + SALT..]).map_err(|_| anyhow!("bad nonce length"))
}

/// Makes the key from the passphrase with Argon2id over 64 MiB, which makes guessing slow and costly.
fn cipher(passphrase: &str, head: &[u8; HEAD]) -> Result<XChaCha20Poly1305> {
    let cost = Params::new(64 * 1024, 3, 1, Some(32)).map_err(|e| anyhow!("{e}"))?;
    let mut key = [0; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, cost)
        .hash_password_into(passphrase.as_bytes(), &head[1..1 + SALT], &mut key)
        .map_err(|e| anyhow!("cannot use that passphrase: {e}"))?;
    Ok(XChaCha20Poly1305::new(&key.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSPHRASE: &str = "correct horse battery";

    #[test]
    fn a_backup_opens_only_with_its_passphrase() {
        let backup = Backup { secret: [9; 32], name: Some("Ada".into()) };
        let text = backup.seal(PASSPHRASE).unwrap();
        // Copying it out of a message may wrap it.
        let wrapped = format!("  {}\r\n{}  ", &text[..40], &text[40..]);
        let opened = Backup::open(&wrapped, PASSPHRASE).unwrap();
        assert_eq!((opened.secret, opened.name()), ([9; 32], Some("Ada")));
        assert!(Backup::open(&text, "correct horse batterz").is_err());
        assert_ne!(text, backup.seal(PASSPHRASE).unwrap(), "each backup has its own salt");
    }

    #[test]
    fn short_passphrases_and_damaged_backups_are_refused() {
        let backup = Backup { secret: [9; 32], name: None };
        assert!(backup.seal("elevenchars").is_err());
        let text = backup.seal(PASSPHRASE).unwrap();
        let bytes = BASE64URL_NOPAD.decode(&text.as_bytes()[PREFIX.len()..]).unwrap();
        // Any byte changed, in the salt, the nonce or the contents, and it does not open.
        for at in [1, 1 + SALT, HEAD, bytes.len() - 1] {
            let mut changed = bytes.clone();
            changed[at] ^= 1;
            let changed = format!("{PREFIX}{}", BASE64URL_NOPAD.encode(&changed));
            assert!(Backup::open(&changed, PASSPHRASE).is_err(), "byte {at}");
        }
        for wrong in ["", "earlybird:abc", PREFIX, "earlybird-key:AQ", &text[..60]] {
            assert!(Backup::open(wrong, PASSPHRASE).is_err(), "{wrong:?}");
        }
        let mut newer = bytes;
        newer[0] = 2;
        let error = Backup::open(&format!("{PREFIX}{}", BASE64URL_NOPAD.encode(&newer)), PASSPHRASE).err().unwrap();
        assert!(error.to_string().contains("newer version"));
    }
}
