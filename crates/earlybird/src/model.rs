//! What the chat shows, worked out from a server's state. No drawing here.

use std::collections::HashMap;

use chrono::NaiveDate;
use earlybird_core::{
    AssetKind, Bird, EventId, Friend, Key, Message, Node, Pictures, Piece, Power, Rank, ServerId, ServerState, pieces,
};
use gpui_kit::SharedString;

use crate::format::local;
use crate::roles::{self, Sight, Tint};
use crate::seen::{self, Reader};
use crate::tags;

/// Messages from one person closer together than this share one header.
const GROUP_MS: u64 = 5 * 60 * 1000;

/// Someone, as others see them.
#[derive(Clone, Debug, PartialEq)]
pub struct Who {
    pub key: Key,
    pub name: SharedString,
    pub pictures: Pictures,
    /// None, if they never chose one.
    pub bird: Option<Bird>,
    /// The colours of their role, where that is known.
    pub tint: Option<Tint>,
}

impl Who {
    pub fn on(state: &ServerState, key: &Key) -> Self {
        Self {
            key: *key,
            name: state.name_of(key).into(),
            pictures: state.pictures_of(key),
            bird: state.bird_of(key),
            tint: roles::tint_of(state, key),
        }
    }

    pub fn me(node: &Node) -> Self {
        let name = node.display_name().unwrap_or_default().into();
        Self { key: node.me(), name, pictures: node.my_pictures(), bird: node.my_bird(), tint: None }
    }

    pub fn befriended(node: &Node, friend: &Friend) -> Self {
        Self {
            key: friend.key,
            name: friend.look.name.clone().into(),
            pictures: friend.look.pictures,
            bird: node.bird_of_friend(&friend.key),
            tint: None,
        }
    }

    /// Going by `server` if it knows them, then by any other we share with them, or by what they told us as a friend.
    pub fn find(node: &Node, server: Option<ServerId>, key: &Key) -> Option<Self> {
        if *key == node.me() {
            return Some(Self::me(node));
        }
        let on = |ids: Vec<ServerId>| {
            let mut states = ids.into_iter().filter_map(|id| node.server(&id));
            states.find(|state| state.names.contains_key(key)).map(|state| Self::on(state, key))
        };
        let friend = || node.friend(key).map(|friend| Self::befriended(node, friend));
        on(server.into_iter().chain(node.my_servers()).collect()).or_else(friend).or_else(|| on(node.talks()))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    /// Older messages that are not loaded.
    Earlier(usize),
    Start(SharedString),
    Day(NaiveDate),
    /// From here on, this many are new.
    New(usize),
    Message(Box<MessageRow>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct MessageRow {
    pub id: EventId,
    pub author: Who,
    pub rank: Option<Rank>,
    pub ts: u64,
    pub text: SharedString,
    /// Whether it names us, or everyone.
    pub tags_us: bool,
    pub edited: bool,
    /// Who is being answered and the start of what they said. Nobody, if that message is gone.
    pub replies: Vec<(Option<Who>, SharedString)>,
    /// The thread that started here: which, what it is called, and how much was said in it.
    pub thread: Option<(EventId, SharedString, usize)>,
    pub reactions: Vec<(SharedString, usize, bool)>,
    /// Shown under the previous message's name.
    pub grouped: bool,
    pub mine: bool,
    pub can_delete: bool,
    pub pinned: bool,
    pub can_pin: bool,
    /// For whom this is the last of ours that they have read, and when they did.
    pub seen: Vec<Reader>,
}

/// A message in words alone, with the names of the emoji and stickers in it, and of whoever it tags.
pub fn in_words(state: &ServerState, text: &str) -> String {
    let word = |piece: Piece| match piece {
        Piece::Text(text) => text.to_owned(),
        Piece::Custom(custom) if custom.kind == AssetKind::Sticker => format!("[{}]", custom.name),
        Piece::Custom(custom) => format!(":{}:", custom.name),
        Piece::Shared(shared) if shared.folder => format!("[folder {}]", shared.name),
        Piece::Shared(shared) => format!("[file {}]", shared.name),
        Piece::Tag(tag) => format!("@{}", state.name_tagged(&tag)),
    };
    pieces(text).into_iter().map(word).collect()
}

pub fn preview(state: &ServerState, text: &str) -> String {
    let text = &in_words(state, text);
    let line = text.lines().next().unwrap_or_default();
    let short: String = line.chars().take(90).collect();
    if short.len() < line.len() || text.lines().count() > 1 { format!("{short}…") } else { short }
}

/// The newest `limit` messages of a channel, with day markers. What others said later than `new_after` is new.
pub fn rows(
    node: &Node,
    state: &ServerState,
    sight: Sight,
    channel: &EventId,
    limit: usize,
    new_after: Option<u64>,
) -> Vec<Row> {
    let me = &node.me();
    let messages = state.messages(channel);
    let hidden = messages.len().saturating_sub(limit);
    let mut rows = Vec::with_capacity(messages.len() - hidden + 8);
    if hidden > 0 {
        rows.push(Row::Earlier(hidden));
    } else if let Some(c) = state.channels.iter().find(|c| c.id == *channel) {
        rows.push(Row::Start(c.name.clone().into()));
    }
    let may_delete = roles::may(node, sight, &state.id, Power::Messages);
    // Everyone may in private.
    let may_pin = may_delete || *channel == state.id;
    let is_new = |message: &&Message| message.author != *me && new_after.is_some_and(|after| message.ts > after);
    let first_new = messages.iter().find(is_new).map(|message| message.id);
    let mut last_read: HashMap<EventId, Vec<Reader>> = seen::last_read(node, state, messages).into_iter().collect();
    let mut previous: Option<(Key, u64, NaiveDate)> = None;
    for message in &messages[hidden..] {
        let day = local(message.ts).date_naive();
        if previous.is_none_or(|(_, _, d)| d != day) {
            rows.push(Row::Day(day));
        }
        let starts_new = first_new == Some(message.id);
        if starts_new {
            rows.push(Row::New(messages.iter().filter(is_new).count()));
        }
        let reply = |id: &EventId| match state.message(id) {
            Some(m) => (Some(Who::on(state, &m.author)), preview(state, &m.text).into()),
            None => (None, "Deleted message".into()),
        };
        let replies: Vec<_> = message.replies.iter().map(reply).collect();
        let thread = state.thread_of(&message.id);
        let grouped = !starts_new
            && replies.is_empty()
            && previous.is_some_and(|(author, ts, d)| {
                author == message.author && d == day && message.ts.saturating_sub(ts) < GROUP_MS
            });
        previous = Some((message.author, message.ts, day));
        rows.push(Row::Message(Box::new(MessageRow {
            id: message.id,
            author: Who::on(state, &message.author),
            rank: state.rank_of(&message.author),
            ts: message.ts,
            text: message.text.clone().into(),
            tags_us: message.author != *me && tags::is_for(&message.text, me),
            edited: message.edited,
            replies,
            thread: thread.map(|t| (t.id, t.name.clone().into(), state.messages(&t.id).len())),
            reactions: message
                .reactions
                .iter()
                .map(|(emoji, who)| (emoji.clone().into(), who.len(), who.contains(me)))
                .collect(),
            grouped,
            mine: message.author == *me,
            can_delete: message.author == *me || may_delete,
            pinned: state.is_pinned(&message.id),
            can_pin: may_pin,
            seen: last_read.remove(&message.id).unwrap_or_default(),
        })));
    }
    rows
}

/// Splits a message into plain text and ``` fenced code.
pub fn parts(text: &str) -> Vec<(bool, &str)> {
    let mut parts = Vec::new();
    let pieces: Vec<&str> = text.split("```").collect();
    for (i, piece) in pieces.iter().enumerate() {
        // An odd piece is code only if its fence was closed.
        let code = i % 2 == 1 && i + 1 < pieces.len();
        let piece = if code {
            piece.strip_prefix('\n').unwrap_or(piece).trim_end()
        } else if i % 2 == 1 {
            // Put back the lone fence we split on.
            &text[text.len() - piece.len() - 3..]
        } else {
            piece.trim_matches('\n')
        };
        if !piece.is_empty() {
            parts.push((code, piece));
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn groups_replies_and_older_messages() {
        let dir = TempDir::new().unwrap();
        let mut node = Node::open(dir.path()).unwrap();
        node.set_display_name("Ada").unwrap();
        let (server, _) = node.create_server("Friends").unwrap();
        let channel = node.server(&server).unwrap().channels[0].id;
        let first = node.post(server, channel, "one", None).unwrap().id();
        node.post(server, channel, "two", None).unwrap();
        node.post(server, channel, "three", Some(first)).unwrap();
        let state = node.server(&server).unwrap();

        let all = rows(&node, state, None, &channel, 100, None);
        assert!(matches!(&all[0], Row::Start(name) if name == "general"));
        assert!(matches!(all[1], Row::Day(_)));
        let messages: Vec<_> = all
            .iter()
            .filter_map(|r| match r {
                Row::Message(m) => Some(m),
                _ => None,
            })
            .collect();
        assert_eq!(messages.iter().map(|m| m.grouped).collect::<Vec<_>>(), [false, true, false]);
        assert_eq!(messages[2].replies[0].1, "one");
        assert_eq!(messages[0].rank, Some(Rank::Owner));
        assert_eq!((messages[0].author.name.as_ref(), messages[0].author.pictures), ("Ada", Pictures::default()));

        let newest = rows(&node, state, None, &channel, 1, None);
        assert_eq!(newest[0], Row::Earlier(2));
        assert_eq!(newest.len(), 3);
    }

    #[test]
    fn code_fences_are_separated() {
        assert_eq!(
            parts("run this:\n```\ncargo test\n```\nthanks"),
            [(false, "run this:"), (true, "cargo test"), (false, "thanks")]
        );
        assert_eq!(parts("just ``` one fence"), [(false, "just "), (false, "``` one fence")]);
        assert_eq!(parts("plain"), [(false, "plain")]);
    }
}
