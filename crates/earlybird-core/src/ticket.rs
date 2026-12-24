//! Short codes, such as Earlybird/KJEvSVbhk for a server, Earlybird/@KJEvSVbhk for a person and Earlybird/+KJEvSVbhk for
//! a call. What they lead to does not fit in nine letters, so those are only the key to it: a note with the rest is
//! left, locked, in a public address book, under a name that also follows from the letters. Whoever keeps the address
//! book can neither read the note nor work out the letters.

use anyhow::{Context, Result, anyhow, ensure};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use data_encoding::BASE64URL_NOPAD;
use iroh_base::SecretKey;
use serde::{Deserialize, Serialize};

use crate::{Invite, Key};

pub(crate) const PREFIX: &str = "Earlybird/";
/// Without 0, O, I and l, which look like others.
const LETTERS: &[u8; 58] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
/// Nearly 53 bits. With a tenth of a second and 64 MiB for each guess, trying them all takes millions of years.
const LENGTH: usize = 9;
const NONCE: usize = 24;

/// Shows that someone knows a friend code, without the code.
pub type TicketProof = [u8; 16];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TicketKind {
    /// Leads to a server.
    Invite,
    /// Leads to a person.
    Friend,
    /// Leads to a person who lets us into a call.
    Guest,
}

impl TicketKind {
    /// What comes before the letters, after the prefix.
    fn mark(self) -> &'static str {
        match self {
            Self::Invite => "",
            Self::Friend => "@",
            Self::Guest => "+",
        }
    }

    fn salt(self) -> &'static [u8] {
        match self {
            Self::Invite => b"earlybird/ticket/1",
            Self::Friend => b"earlybird/friend/1",
            Self::Guest => b"earlybird/guest/1",
        }
    }
}

/// What a friend code leads to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FriendCard {
    pub key: Key,
    pub name: String,
}

impl FriendCard {
    /// The address book takes 245 letters, which is room for a name of this many bytes. Friends hear the rest later.
    const MAX_NAME_BYTES: usize = 100;

    pub fn new(key: Key, name: &str) -> Self {
        let fits = name.char_indices().map(|(at, c)| at + c.len_utf8()).take_while(|end| *end <= Self::MAX_NAME_BYTES);
        Self { key, name: name[..fits.last().unwrap_or(0)].trim().to_owned() }
    }
}

/// Most codes a message is searched for.
const MOST_CODES: usize = 3;

/// The short codes in a message, as they are to be typed.
pub fn codes_in(text: &str) -> Vec<(TicketKind, String)> {
    let mut codes = Vec::new();
    for (at, _) in text.match_indices(PREFIX) {
        let rest = &text[at + PREFIX.len()..];
        let kinds = [TicketKind::Friend, TicketKind::Guest, TicketKind::Invite];
        let Some((kind, rest)) = kinds.into_iter().find_map(|kind| Some((kind, rest.strip_prefix(kind.mark())?)))
        else {
            continue;
        };
        // Letters that are part of something longer are not a code.
        let end = rest.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(rest.len());
        if end == LENGTH && rest.bytes().take(LENGTH).all(|letter| LETTERS.contains(&letter)) {
            let code = (kind, format!("{PREFIX}{}{}", kind.mark(), &rest[..LENGTH]));
            if !codes.contains(&code) && codes.len() < MOST_CODES {
                codes.push(code);
            }
        }
    }
    codes
}

pub struct Ticket {
    kind: TicketKind,
    letters: String,
    /// Signs what is left in the address book. Its public half is the name to look under.
    secret: SecretKey,
    lock: [u8; 32],
}

fn random(bytes: &mut [u8]) -> Result<()> {
    getrandom::fill(bytes).map_err(|e| anyhow!("no random numbers: {e}"))
}

impl Ticket {
    /// A new one. Takes a moment, on purpose, like `parse`.
    pub fn new(kind: TicketKind) -> Result<Self> {
        let mut letters = String::new();
        while letters.len() < LENGTH {
            let mut byte = [0];
            random(&mut byte)?;
            // The rest of 256 would make some letters likelier than others.
            if usize::from(byte[0]) < LETTERS.len() * 4 {
                letters.push(LETTERS[usize::from(byte[0]) % LETTERS.len()].into());
            }
        }
        Self::from_letters(kind, letters)
    }

    /// Whether this looks like a short code, rather than a long invite or none.
    pub fn is_one(text: &str) -> bool {
        let text = text.trim();
        starts_with_prefix(text) || text.starts_with(['@', '+']) || text.len() == LENGTH
    }

    /// Whether this looks like an invitation to a call.
    pub fn is_for_a_call(text: &str) -> bool {
        let text = text.trim();
        text.strip_prefix('+').is_some() || (starts_with_prefix(text) && text[PREFIX.len()..].trim().starts_with('+'))
    }

    pub fn parse(kind: TicketKind, text: &str) -> Result<Self> {
        let text: String = text.split_whitespace().collect();
        let prefixed = starts_with_prefix(&text);
        let rest = if prefixed { &text[PREFIX.len()..] } else { &text };
        let person = rest.starts_with('@');
        let call = rest.starts_with('+');
        let letters = rest.strip_prefix(['@', '+']).unwrap_or(rest);
        let server = (prefixed && !person && !call) || text.starts_with("earlybird:");
        match kind {
            TicketKind::Invite => {
                ensure!(!person, "that is a friend code: use it under Add friend");
                ensure!(!call, "that is an invitation to a call, not to a server");
            }
            // On their own, nine letters could be any of them.
            TicketKind::Friend => {
                ensure!(!server, "that is an invite to a server, not a friend code: use Join with an invite");
                ensure!(!call, "that is an invitation to a call, not a friend code: use Join with an invite");
            }
            TicketKind::Guest => ensure!(!server && !person, "that is not an invitation to a call"),
        }
        let what = match kind {
            TicketKind::Invite => "invite",
            TicketKind::Friend => "friend code",
            TicketKind::Guest => "invitation",
        };
        ensure!(
            letters.len() == LENGTH && letters.bytes().all(|letter| LETTERS.contains(&letter)),
            "that {what} is not complete: after {PREFIX}{} come {LENGTH} letters and digits, never 0, O, I or l",
            kind.mark()
        );
        Self::from_letters(kind, letters.to_owned())
    }

    fn from_letters(kind: TicketKind, letters: String) -> Result<Self> {
        let cost = Params::new(64 * 1024, 3, 1, Some(64)).map_err(|e| anyhow!("{e}"))?;
        let mut keys = [0; 64];
        Argon2::new(Algorithm::Argon2id, Version::V0x13, cost)
            .hash_password_into(letters.as_bytes(), kind.salt(), &mut keys)
            .map_err(|e| anyhow!("cannot use that code: {e}"))?;
        let (secret, lock) = keys.split_at(32);
        Ok(Self { kind, letters, secret: SecretKey::from_bytes(secret.try_into()?), lock: lock.try_into()? })
    }

    /// What people send each other.
    pub fn text(&self) -> String {
        format!("{PREFIX}{}{}", self.kind.mark(), self.letters)
    }

    pub fn secret(&self) -> &SecretKey {
        &self.secret
    }

    pub fn proof(&self) -> TicketProof {
        let mut proof = TicketProof::default();
        proof.copy_from_slice(&blake3::derive_key("earlybird 2026-12 proof of a friend code", &self.lock)[..16]);
        proof
    }

    fn lock_up(&self, nonce: &XNonce, note: &impl Serialize) -> Result<Vec<u8>> {
        XChaCha20Poly1305::new(&self.lock.into())
            .encrypt(nonce, postcard::to_stdvec(note)?.as_slice())
            .map_err(|_| anyhow!("cannot encrypt the note"))
    }

    fn unlock<T: for<'a> Deserialize<'a>>(&self, nonce: &XNonce, sealed: &[u8]) -> Option<T> {
        let note = XChaCha20Poly1305::new(&self.lock.into()).decrypt(nonce, sealed).ok()?;
        postcard::from_bytes(&note).ok()
    }

    /// The invite, locked. A ticket is for one invite only, so the nonce need not vary.
    pub fn seal(&self, invite: &Invite) -> Result<String> {
        Ok(BASE64URL_NOPAD.encode(&self.lock_up(&XNonce::default(), invite)?))
    }

    pub fn open(&self, note: &str) -> Result<Invite> {
        let damaged = "that invite is damaged, ask for a new one";
        let sealed = BASE64URL_NOPAD.decode(note.as_bytes()).context(damaged)?;
        let invite: Invite = self.unlock(&XNonce::default(), &sealed).context(damaged)?;
        invite.verify()?;
        Ok(invite)
    }

    /// Who we are, locked, for a friend code or a call. Names change and the code stays, so there is a new nonce each time.
    pub fn seal_card(&self, card: &FriendCard) -> Result<String> {
        let mut nonce = [0; NONCE];
        random(&mut nonce)?;
        let sealed = self.lock_up(&nonce.into(), card)?;
        Ok(BASE64URL_NOPAD.encode(&[&nonce[..], &sealed].concat()))
    }

    pub fn open_card(&self, note: &str) -> Result<FriendCard> {
        let gone = match self.kind {
            TicketKind::Guest => "that invitation is damaged, ask for a new one",
            _ => "that friend code is no longer in use, ask for their new one",
        };
        let note = BASE64URL_NOPAD.decode(note.as_bytes()).context(gone)?;
        let (nonce, sealed) = note.split_first_chunk::<NONCE>().context(gone)?;
        let card: FriendCard = self.unlock(&(*nonce).into(), sealed).context(gone)?;
        crate::state::valid_name(&card.name)?;
        Ok(card)
    }
}

/// However they typed it.
fn starts_with_prefix(text: &str) -> bool {
    text.get(..PREFIX.len()).is_some_and(|start| start.eq_ignore_ascii_case(PREFIX))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nine_letters_open_the_invite_and_others_do_not() {
        let parse = |text: &str| Ticket::parse(TicketKind::Invite, text);
        let me = SecretKey::from_bytes(&[5; 32]);
        let invite = Invite::new([7; 32], &me, u64::MAX / 2, u64::MAX).unwrap();
        let ticket = Ticket::new(TicketKind::Invite).unwrap();
        let text = ticket.text();
        assert_eq!(text.len(), "Earlybird/KJEvSVbhk".len());
        let note = ticket.seal(&invite).unwrap();
        // What fits in the address book.
        assert!(note.len() <= 245, "{} letters", note.len());
        for typed in [text.clone(), format!(" {}\n", text.replace("Earlybird", "earlybird")), text[10..].to_owned()] {
            assert!(Ticket::is_one(&typed));
            let same = parse(&typed).unwrap();
            assert_eq!(same.secret().public(), ticket.secret().public());
            assert_eq!(same.open(&note).unwrap(), invite);
        }
        let other = parse("Earlybird/KJEvSVbhk").unwrap();
        assert!(other.open(&note).is_err());
        assert_ne!(other.secret().public(), ticket.secret().public());
        assert!(!note.contains(&text[10..]));
        for wrong in ["Earlybird/", "Earlybird/KJEvSVbh", "Earlybird/KJEvSVbh0", "Earlybird/KJEvSVbhkk", "hello"] {
            assert!(parse(wrong).is_err(), "{wrong}");
        }
        assert!(!Ticket::is_one("earlybird:AAAA") && !Ticket::is_one("é"));
    }

    #[test]
    fn a_friend_code_leads_to_a_person_and_is_told_apart_from_an_invite() {
        let ticket = Ticket::new(TicketKind::Friend).unwrap();
        // The longest a name can be, in letters that take the most room.
        let card = FriendCard::new([9; 32], &"🦅".repeat(crate::state::MAX_NAME_CHARS));
        assert_eq!(card.name, "🦅".repeat(25));
        assert_eq!(FriendCard::new([9; 32], "Bo").name, "Bo");
        let note = ticket.seal_card(&card).unwrap();
        assert!(note.len() <= 245, "{} letters", note.len());
        assert_ne!(note, ticket.seal_card(&card).unwrap());
        let text = ticket.text();
        assert!(text.starts_with("Earlybird/@") && text.len() == 20, "{text}");
        for typed in [&text, &text[10..], &text[11..]] {
            let same = Ticket::parse(TicketKind::Friend, typed).unwrap();
            assert_eq!((same.open_card(&note).unwrap(), same.proof()), (card.clone(), ticket.proof()));
        }
        // The same letters mean something else as an invite.
        let invite = Ticket::parse(TicketKind::Invite, &text[11..]).unwrap();
        assert!(invite.secret().public() != ticket.secret().public() && invite.open_card(&note).is_err());
        let why = |kind, text: &str| Ticket::parse(kind, text).err().unwrap().to_string();
        assert!(why(TicketKind::Invite, &text).contains("Add friend"));
        assert!(why(TicketKind::Friend, "Earlybird/KJEvSVbhk").contains("invite to a server"));
        assert!(why(TicketKind::Friend, "earlybird:AAAA").contains("invite to a server"));
        assert!(ticket.open_card("-").unwrap_err().to_string().contains("no longer in use"));
    }

    #[test]
    fn codes_are_found_in_messages() {
        let found = |text: &str| codes_in(text).into_iter().map(|(_, code)| code).collect::<Vec<_>>();
        let text = "Come! Earlybird/KJEvSVbhk, or add me: Earlybird/@KJEvSVbhk. (Earlybird/+KJEvSVbhk)";
        assert_eq!(found(text), ["Earlybird/KJEvSVbhk", "Earlybird/@KJEvSVbhk", "Earlybird/+KJEvSVbhk"]);
        let kinds: Vec<_> = codes_in(text).into_iter().map(|(kind, _)| kind).collect();
        assert_eq!(kinds, [TicketKind::Invite, TicketKind::Friend, TicketKind::Guest]);
        for none in ["Earlybird/KJEvSVbh", "Earlybird/KJEvSVbhkk", "Earlybird/KJEvSVbh0", "Earlybird/é", "KJEvSVbhk"] {
            assert!(found(none).is_empty(), "{none}");
        }
        assert_eq!(found("Earlybird/KJEvSVbhk Earlybird/KJEvSVbhk").len(), 1);
        let many: String = LETTERS.iter().map(|&letter| format!("Earlybird/KJEvSVbh{} ", char::from(letter))).collect();
        assert_eq!(found(&many).len(), MOST_CODES);
    }

    #[test]
    fn an_invitation_to_a_call_is_told_apart_from_the_others() {
        let ticket = Ticket::new(TicketKind::Guest).unwrap();
        let text = ticket.text();
        assert!(text.starts_with("Earlybird/+") && text.len() == 20, "{text}");
        let note = ticket.seal_card(&FriendCard::new([9; 32], "Ada")).unwrap();
        for typed in [&text, &text[10..]] {
            assert!(Ticket::is_one(typed) && Ticket::is_for_a_call(typed));
            assert_eq!(Ticket::parse(TicketKind::Guest, typed).unwrap().open_card(&note).unwrap().name, "Ada");
        }
        for other in ["Earlybird/KJEvSVbhk", "Earlybird/@KJEvSVbhk", "earlybird:AAAA", "@KJEvSVbhk", "KJEvSVbhk", "é"]
        {
            assert!(!Ticket::is_for_a_call(other), "{other}");
        }
        let why = |kind, text: &str| Ticket::parse(kind, text).err().unwrap().to_string();
        assert!(why(TicketKind::Invite, &text).contains("to a call"));
        assert!(why(TicketKind::Friend, &text).contains("to a call"));
        assert!(why(TicketKind::Guest, "Earlybird/KJEvSVbhk").contains("not an invitation"));
        assert!(why(TicketKind::Guest, "Earlybird/@KJEvSVbhk").contains("not an invitation"));
    }
}
