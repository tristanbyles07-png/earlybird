//! Someone named in a message, so that they are told about it: `@name`, or `@everyone` who can read it.

use std::fmt;

use data_encoding::BASE32_NOPAD;

use crate::{Key, Piece, pieces};

const EVERYONE: &str = "everyone";

/// It stands in a message as `<@key>` or `<@everyone>`. A key stays right when someone takes another name, and tells two
/// people with the same one apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tag {
    Person(Key),
    Everyone,
}

impl fmt::Display for Tag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Person(key) => write!(f, "<@{}>", BASE32_NOPAD.encode(key).to_lowercase()),
            Self::Everyone => write!(f, "<@{EVERYONE}>"),
        }
    }
}

impl Tag {
    /// Reads one that `text` is, from start to end.
    pub fn parse(text: &str) -> Option<Self> {
        let who = text.strip_prefix("<@")?.strip_suffix('>')?;
        if who == EVERYONE {
            return Some(Self::Everyone);
        }
        let key = BASE32_NOPAD.decode(who.to_uppercase().as_bytes()).ok()?.try_into().ok()?;
        Some(Self::Person(key))
    }
}

/// Whoever a message names.
pub fn tags_in(text: &str) -> impl Iterator<Item = Tag> + use<'_> {
    pieces(text).into_iter().filter_map(|piece| match piece {
        Piece::Tag(tag) => Some(tag),
        Piece::Text(_) | Piece::Custom(_) | Piece::Shared(_) => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_found_among_words() {
        let bo = Tag::Person([7; 32]);
        assert_eq!(Tag::parse(&bo.to_string()), Some(bo));
        assert_eq!(Tag::parse("<@everyone>"), Some(Tag::Everyone));
        for words in ["<@>", "<@no>", "<@Everyone>", "@everyone", "<everyone>", "<@everyone"] {
            assert_eq!(Tag::parse(words), None, "{words}");
        }
        let text = format!("a < b {bo}, and <<@everyone>> <@no>");
        let expected = [
            Piece::Text("a < b "),
            Piece::Tag(bo),
            Piece::Text(", and <"),
            Piece::Tag(Tag::Everyone),
            Piece::Text("> <@no>"),
        ];
        assert_eq!(pieces(&text), expected);
        assert_eq!(tags_in(&text).collect::<Vec<_>>(), [bo, Tag::Everyone]);
    }
}
