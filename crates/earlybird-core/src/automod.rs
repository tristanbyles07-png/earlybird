//! What a server refuses to post, by itself. Every copy applies the same rules to the same messages, so a message that
//! breaks one shows up nowhere, whatever program sent it.

use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};

use crate::ticket::PREFIX;

/// Most words to refuse, and the longest of them.
const MAX_WORDS: usize = 200;
const MAX_WORD_CHARS: usize = 40;
/// Someone may post this many messages in this time.
pub(crate) const FLOOD_COUNT: usize = 8;
pub(crate) const FLOOD_MS: u64 = 10_000;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoMod {
    /// Words and phrases. A `*` at either end stands for the rest of a word.
    pub words: Vec<String>,
    pub no_links: bool,
    /// Invites to other servers.
    pub no_invites: bool,
    pub no_flooding: bool,
}

/// Lower case words with one space around each, so that a whole word can be looked for.
fn plain(text: &str) -> String {
    let mut out = String::from(" ");
    for word in text.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()) {
        out.push_str(&word.to_lowercase());
        out.push(' ');
    }
    out
}

impl AutoMod {
    pub(crate) fn check_rules(&self) -> Result<()> {
        ensure!(self.words.len() <= MAX_WORDS, "at most {MAX_WORDS} words can be refused");
        for word in &self.words {
            ensure!(word.chars().count() <= MAX_WORD_CHARS, "\"{word}\" is too long to refuse");
            ensure!(plain(word) != " ", "\"{word}\" has no letters in it");
        }
        Ok(())
    }

    /// Why something may not be posted, if it may not.
    pub(crate) fn check_text(&self, text: &str) -> Result<()> {
        let small = text.to_lowercase();
        if self.no_invites && (small.contains("earlybird:") || small.contains(&PREFIX.to_lowercase())) {
            bail!("this server does not allow invites in messages");
        }
        if self.no_links && ["http://", "https://", "www."].iter().any(|start| small.contains(start)) {
            bail!("this server does not allow links");
        }
        if self.words.is_empty() {
            return Ok(());
        }
        let words = plain(text);
        let refused = self.words.iter().any(|rule| {
            let wanted = plain(rule);
            let wanted = if rule.starts_with('*') { wanted.trim_start() } else { &wanted };
            words.contains(if rule.ends_with('*') { wanted.trim_end() } else { wanted })
        });
        ensure!(!refused, "that has a word this server does not allow");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_words_are_refused_and_stars_reach_further() {
        let rules =
            AutoMod { words: ["Bad", "very rude", "rot*", "*fish"].map(Into::into).into(), ..Default::default() };
        rules.check_rules().unwrap();
        for text in ["bad", "so BAD!", "a (bad) word", "very, rude", "rotten", "swordfish", "bad\nluck"] {
            assert!(rules.check_text(text).is_err(), "{text}");
        }
        for text in ["badge", "rude, very", "carrot", "fishing", "fine", ""] {
            assert!(rules.check_text(text).is_ok(), "{text}");
        }
        assert!(AutoMod { words: vec!["*".into()], ..Default::default() }.check_rules().is_err());
    }

    #[test]
    fn links_and_invites() {
        let (links, invites) =
            (AutoMod { no_links: true, ..Default::default() }, AutoMod { no_invites: true, ..Default::default() });
        assert!(links.check_text("see HTTPS://example.com").is_err() && links.check_text("see example").is_ok());
        assert!(invites.check_text("join earlybird:AAA").is_err() && invites.check_text("the early bird: me").is_ok());
        assert!(invites.check_text("join Earlybird/KJEvSVbhk").is_err());
        assert!(invites.check_text("https://example.com").is_ok());
    }
}
