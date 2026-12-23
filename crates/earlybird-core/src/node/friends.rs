//! Friends: people who agreed to stay in touch, on a server together or not. One asks, with the other's code or because
//! they are on a server together, and the other says yes. What passes between them needs no signatures: it goes straight
//! from one to the other, over connections that prove who is at each end.

use std::collections::BTreeSet;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use super::Node;
use crate::state::valid_name;
use crate::{Key, Pictures, TicketProof, now_ms};

/// Where our own friend code is stored.
const CODE: &str = "friend_code";
const MAX_REQUEST_CHARS: usize = 200;
/// Most people who can be waiting for our answer, or be ignored.
const MAX_ASKING: usize = 100;

/// What we give a friend, and recognise when they show it again: it follows from our own key and theirs. After our copy
/// is lost and our identity restored, that is how we know who our friends were.
type Pass = [u8; 32];

/// How someone goes by.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Look {
    pub name: String,
    pub pictures: Pictures,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Standing {
    /// We asked them.
    Asked {
        proof: Option<TicketProof>,
    },
    /// They asked us.
    Asking,
    /// They asked, and we would rather not. They are not told.
    Ignored,
    Friends {
        pass: Pass,
    },
    /// No longer, or our request was taken back. They are told the next time we meet.
    Over,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Friend {
    pub key: Key,
    pub look: Look,
    pub standing: Standing,
    /// What was said with the request.
    pub words: String,
    pub since_ms: u64,
}

impl Friend {
    pub fn is_friend(&self) -> bool {
        matches!(self.standing, Standing::Friends { .. })
    }
}

/// What two people tell each other about being friends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Friending {
    Ask {
        look: Look,
        words: String,
        proof: Option<TicketProof>,
    },
    /// Said again at each meeting, and when our looks change.
    Yes {
        look: Look,
        /// For them to keep.
        pass: Pass,
        /// The one they gave us.
        shown: Option<Pass>,
    },
    No,
}

/// Something to tell the person at this computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FriendNews {
    Asked,
    Accepted,
}

/// What came of something we were told.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Friended {
    pub reply: Option<Friending>,
    pub news: Option<FriendNews>,
    pub changed: bool,
}

/// Our own code, and what whoever knows it can show.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FriendCode {
    pub text: String,
    pub proof: TicketProof,
}

fn tidy(words: &str) -> String {
    let words: String = words.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    words.trim().chars().take(MAX_REQUEST_CHARS).collect()
}

impl Node {
    /// Everyone we have an understanding with, or half of one.
    pub fn friends(&self) -> impl Iterator<Item = &Friend> {
        self.friends.values().filter(|friend| friend.standing != Standing::Over)
    }

    pub fn friend(&self, key: &Key) -> Option<&Friend> {
        self.friends.get(key).filter(|friend| friend.standing != Standing::Over)
    }

    pub fn is_friend(&self, key: &Key) -> bool {
        self.friend(key).is_some_and(Friend::is_friend)
    }

    /// Everyone we can write to: our friends, and those on our servers.
    pub fn people(&self) -> BTreeSet<Key> {
        let mut people = self.known_members();
        people.extend(self.friends().filter(|friend| friend.is_friend()).map(|friend| friend.key));
        people
    }

    /// Everyone to connect to. Besides those we are in touch with, that is whoever has yet to get our request.
    pub fn to_reach(&self) -> BTreeSet<Key> {
        let mut keys = self.contacts();
        keys.extend(self.friends().filter(|f| matches!(f.standing, Standing::Asked { .. })).map(|f| f.key));
        keys
    }

    pub fn my_look(&self) -> Look {
        Look { name: self.display_name().unwrap_or_default(), pictures: self.my_pictures() }
    }

    fn pass_for(&self, key: &Key) -> Pass {
        let ours = blake3::derive_key("earlybird 2026-12 pass for a friend", &self.secret.to_bytes());
        *blake3::keyed_hash(&ours, key).as_bytes()
    }

    fn keep_friend(&mut self, friend: Friend) -> Result<()> {
        self.store.set_friend(&friend)?;
        self.friends.insert(friend.key, friend);
        self.dress_talks();
        Ok(())
    }

    /// Asks someone to be our friend. `proof` is for those we do not share a server with. If they had asked us, that
    /// settles it.
    pub fn ask_friend(&mut self, key: Key, name: &str, proof: Option<TicketProof>, words: &str) -> Result<()> {
        ensure!(key != self.me(), "that is you");
        ensure!(self.display_name().is_some(), "choose your name first");
        let known = self.share_a_server(&[&self.me(), &key]);
        ensure!(proof.is_some() || known, "you need their friend code");
        let standing = match self.friend(&key).map(|friend| &friend.standing) {
            Some(Standing::Friends { .. }) => anyhow::bail!("you are friends already"),
            Some(Standing::Asking | Standing::Ignored) => return self.answer_friend(key, true),
            _ => Standing::Asked { proof },
        };
        valid_name(name)?;
        ensure!(
            words.trim().chars().count() <= MAX_REQUEST_CHARS,
            "that is a long message: {MAX_REQUEST_CHARS} characters at most"
        );
        let look = Look { name: name.trim().to_owned(), pictures: Pictures::default() };
        self.keep_friend(Friend { key, look, standing, words: tidy(words), since_ms: now_ms() })
    }

    /// Asks someone on one of our servers.
    pub fn ask_member(&mut self, key: Key, words: &str) -> Result<()> {
        let servers = self.my_servers();
        let on = servers.iter().filter_map(|id| self.server(id)).find(|s| s.members.contains_key(&key));
        let name = on.context("you do not share a server any more")?.name_of(&key);
        self.ask_friend(key, &name, None, words)
    }

    pub fn answer_friend(&mut self, key: Key, yes: bool) -> Result<()> {
        let mut friend = self.friend(&key).context("they no longer ask")?.clone();
        ensure!(matches!(friend.standing, Standing::Asking | Standing::Ignored), "they did not ask");
        // They tell us theirs once they know.
        friend.standing = if yes { Standing::Friends { pass: Pass::default() } } else { Standing::Ignored };
        friend.since_ms = now_ms();
        self.keep_friend(friend)
    }

    /// Ends a friendship, or takes back a request.
    pub fn end_friendship(&mut self, key: Key) -> Result<()> {
        let mut friend = self.friend(&key).context("you are not friends")?.clone();
        friend.standing = Standing::Over;
        (friend.words, friend.since_ms) = (String::new(), now_ms());
        self.keep_friend(friend)
    }

    fn yes(&self, key: &Key, theirs: Pass) -> Friending {
        let shown = Some(theirs).filter(|pass| *pass != Pass::default());
        Friending::Yes { look: self.my_look(), pass: self.pass_for(key), shown }
    }

    /// What to tell someone when we meet them, or when it has changed.
    pub fn friend_news_for(&self, key: &Key) -> Option<Friending> {
        let friend = self.friends.get(key)?;
        match &friend.standing {
            Standing::Asked { proof } => {
                Some(Friending::Ask { look: self.my_look(), words: friend.words.clone(), proof: *proof })
            }
            Standing::Friends { pass } => Some(self.yes(key, *pass)),
            Standing::Over => Some(Friending::No),
            Standing::Asking | Standing::Ignored => None,
        }
    }

    /// Takes what someone says about being friends.
    pub fn take_friending(&mut self, from: Key, said: Friending) -> Result<Friended> {
        let before = self.friends.get(&from).cloned();
        let standing = before.as_ref().map(|friend| &friend.standing);
        let kept = |look: Look, standing, words| Friend { key: from, look, standing, words, since_ms: now_ms() };
        match said {
            Friending::Ask { look, words, proof } => {
                valid_name(&look.name)?;
                match standing {
                    // Both asked, or our answer did not arrive.
                    Some(Standing::Asked { .. }) => {
                        self.keep_friend(kept(look, Standing::Friends { pass: Pass::default() }, String::new()))?;
                        let news = Some(FriendNews::Accepted);
                        Ok(Friended { reply: Some(self.yes(&from, Pass::default())), news, changed: true })
                    }
                    Some(Standing::Friends { pass }) => {
                        Ok(Friended { reply: Some(self.yes(&from, *pass)), ..Default::default() })
                    }
                    Some(Standing::Asking | Standing::Ignored) => {
                        let mut friend = before.clone().context("no such request")?;
                        (friend.look, friend.words) = (look, tidy(&words));
                        let changed = Some(&friend) != before.as_ref();
                        if changed {
                            self.keep_friend(friend)?;
                        }
                        Ok(Friended { changed, ..Default::default() })
                    }
                    None | Some(Standing::Over) => {
                        let knows = proof.is_some() && proof == self.friend_code().map(|code| code.proof);
                        let waiting = |f: &&Friend| matches!(f.standing, Standing::Asking | Standing::Ignored);
                        let room = self.friends().filter(waiting).count() < MAX_ASKING;
                        if !room || !(knows || self.share_a_server(&[&self.me(), &from])) {
                            return Ok(Friended::default());
                        }
                        self.keep_friend(kept(look, Standing::Asking, tidy(&words)))?;
                        Ok(Friended { reply: None, news: Some(FriendNews::Asked), changed: true })
                    }
                }
            }
            Friending::Yes { look, pass, shown } => {
                valid_name(&look.name)?;
                let recognised = shown == Some(self.pass_for(&from));
                let news = match standing {
                    Some(Standing::Asked { .. }) => Some(FriendNews::Accepted),
                    Some(Standing::Friends { .. }) => None,
                    None | Some(Standing::Asking | Standing::Ignored) if recognised => None,
                    // They have yet to hear that it is over, or never asked us.
                    _ => return Ok(Friended { reply: Some(Friending::No), ..Default::default() }),
                };
                let mut friend = kept(look, Standing::Friends { pass }, String::new());
                if let Some(before) = before.as_ref().filter(|before| before.is_friend()) {
                    friend.since_ms = before.since_ms;
                }
                let changed = Some(&friend) != before.as_ref();
                if changed {
                    self.keep_friend(friend)?;
                }
                // They have yet to get our pass, if this is the first they hear from us as a friend.
                let reply = news.map(|_| self.yes(&from, pass));
                Ok(Friended { reply, news, changed })
            }
            Friending::No => match standing {
                Some(Standing::Friends { .. } | Standing::Asking | Standing::Ignored) => {
                    self.store.remove_friend(&from)?;
                    self.friends.remove(&from);
                    Ok(Friended { changed: true, ..Default::default() })
                }
                _ => Ok(Friended::default()),
            },
        }
    }

    pub fn friend_code(&self) -> Option<FriendCode> {
        postcard::from_bytes(&self.store.meta_kept(CODE).ok()??).ok()
    }

    /// From now on, only who knows this one can ask to be our friend, besides those on our servers.
    pub fn set_friend_code(&mut self, code: &FriendCode) -> Result<()> {
        self.store.set_meta(CODE, &postcard::to_stdvec(code)?)
    }

    /// For becoming someone else: it leads to who we were.
    pub(super) fn forget_friend_code(&mut self) -> Result<()> {
        self.store.remove_meta(CODE)
    }
}
