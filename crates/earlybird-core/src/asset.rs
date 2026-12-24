//! What a server's admins add for everyone to use: emoji, stickers and sounds. The files travel as profile pictures do.

use std::fmt;

use anyhow::{Result, ensure};
use data_encoding::BASE32_NOPAD;
use serde::{Deserialize, Serialize};

use crate::{EventId, Key, PictureId, Shared, Tag};

/// Most of one kind on a server.
pub(crate) const MAX_ASSETS: usize = 500;
/// Longest name of one, and longest way of writing one in a message.
const MAX_ASSET_NAME: usize = 32;
pub(crate) const MAX_EMOJI_BYTES: usize = 96;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AssetKind {
    Emoji,
    Sticker,
    /// For the soundboard.
    Sound,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub id: EventId,
    pub kind: AssetKind,
    pub name: String,
    pub file: PictureId,
    pub added_by: Key,
}

/// An emoji or a sticker as it stands in a message: `<e:name:file>`. It names the file itself, so it can be used on a
/// server that does not have it, and still shows after it is taken off the one that did.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Custom {
    pub kind: AssetKind,
    pub name: String,
    pub file: PictureId,
}

impl fmt::Display for Custom {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mark = if self.kind == AssetKind::Sticker { 's' } else { 'e' };
        write!(f, "<{mark}:{}:{}>", self.name, BASE32_NOPAD.encode(&self.file).to_lowercase())
    }
}

impl Custom {
    /// Reads one that `text` is, from start to end.
    pub fn parse(text: &str) -> Option<Self> {
        let inside = text.strip_prefix('<')?.strip_suffix('>')?;
        let (kind, rest) = match inside.split_once(':')? {
            ("e", rest) => (AssetKind::Emoji, rest),
            ("s", rest) => (AssetKind::Sticker, rest),
            _ => return None,
        };
        let (name, file) = rest.split_once(':')?;
        valid_asset_name(name).ok()?;
        let file = BASE32_NOPAD.decode(file.to_uppercase().as_bytes()).ok()?.try_into().ok()?;
        Some(Self { kind, name: name.to_owned(), file })
    }
}

impl From<&Asset> for Custom {
    fn from(asset: &Asset) -> Self {
        Self { kind: asset.kind, name: asset.name.clone(), file: asset.file }
    }
}

/// A message, taken apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece<'a> {
    Text(&'a str),
    Custom(Custom),
    /// A folder or a file to fetch.
    Shared(Shared),
    /// Someone who is told about it.
    Tag(Tag),
}

pub fn pieces(text: &str) -> Vec<Piece<'_>> {
    let mut pieces = Vec::new();
    let (mut from, mut at) = (0, 0);
    while let Some(open) = text[at..].find('<').map(|n| at + n) {
        let end = text[open..].find('>').map(|n| open + n + 1);
        let found = end.and_then(|end| {
            let inside = &text[open..end];
            let custom = Custom::parse(inside).map(Piece::Custom);
            let shared = || Shared::parse(inside).map(Piece::Shared);
            Some((end, custom.or_else(shared).or_else(|| Tag::parse(inside).map(Piece::Tag))?))
        });
        let Some((end, piece)) = found else {
            at = open + 1;
            continue;
        };
        if from < open {
            pieces.push(Piece::Text(&text[from..open]));
        }
        pieces.push(piece);
        (from, at) = (end, end);
    }
    if from < text.len() {
        pieces.push(Piece::Text(&text[from..]));
    }
    pieces
}

/// The files a message, or a reaction, shows.
pub(crate) fn files_in(text: &str) -> impl Iterator<Item = PictureId> + use<'_> {
    pieces(text).into_iter().filter_map(|piece| match piece {
        Piece::Custom(custom) => Some(custom.file),
        Piece::Text(_) | Piece::Shared(_) | Piece::Tag(_) => None,
    })
}

/// The folders and files a message shares.
pub fn files_shared_in(text: &str) -> impl Iterator<Item = Shared> + use<'_> {
    pieces(text).into_iter().filter_map(|piece| match piece {
        Piece::Shared(shared) => Some(shared),
        Piece::Text(_) | Piece::Custom(_) | Piece::Tag(_) => None,
    })
}

/// Names have no spaces, so that they can be typed between colons.
pub fn valid_asset_name(name: &str) -> Result<()> {
    ensure!((2..=MAX_ASSET_NAME).contains(&name.len()), "a name is 2 to {MAX_ASSET_NAME} characters");
    ensure!(
        name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'),
        "use only letters, digits, - and _ in the name"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emoji_are_found_among_words() {
        let crow = Custom { kind: AssetKind::Emoji, name: "crow_2".into(), file: [7; 32] };
        let wave = Custom { kind: AssetKind::Sticker, name: "wave".into(), file: [9; 32] };
        assert_eq!(Custom::parse(&crow.to_string()), Some(crow.clone()));
        assert!(crow.to_string().len() <= MAX_EMOJI_BYTES);
        let text = format!("a < b {crow}{wave} é <e:x>");
        let expected =
            [Piece::Text("a < b "), Piece::Custom(crow.clone()), Piece::Custom(wave.clone()), Piece::Text(" é <e:x>")];
        // A lone `<` hides nothing that follows it.
        assert_eq!(pieces(&text), expected);
        assert_eq!(pieces("<<e:no:way>"), [Piece::Text("<<e:no:way>")]);
        assert_eq!(files_in(&text).collect::<Vec<_>>(), [[7; 32], [9; 32]]);
        assert_eq!(pieces(""), []);
    }
}
