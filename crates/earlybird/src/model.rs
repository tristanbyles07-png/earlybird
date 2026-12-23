//! What the chat shows, worked out from a server's state. No drawing here.

use chrono::NaiveDate;
use earlybird_core::{EventId, Key, Role, ServerState};
use gpui_kit::SharedString;

use crate::format::local;

/// Messages from one person closer together than this share one header.
const GROUP_MS: u64 = 5 * 60 * 1000;

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    /// Older messages that are not loaded.
    Earlier(usize),
    Start(SharedString),
    Day(NaiveDate),
    Message(Box<MessageRow>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct MessageRow {
    pub id: EventId,
    pub author: Key,
    pub name: SharedString,
    pub badge: Option<&'static str>,
    pub ts: u64,
    pub text: SharedString,
    pub edited: bool,
    /// Who is being answered and the start of what they said.
    pub reply: Option<(SharedString, SharedString)>,
    pub reactions: Vec<(SharedString, usize, bool)>,
    /// Shown under the previous message's name.
    pub grouped: bool,
    pub mine: bool,
    pub can_delete: bool,
}

pub fn badge(role: Option<Role>) -> Option<&'static str> {
    match role {
        Some(Role::Owner) => Some("Owner"),
        Some(Role::Admin) => Some("Admin"),
        _ => None,
    }
}

fn preview(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    let short: String = line.chars().take(90).collect();
    if short.len() < line.len() || text.lines().count() > 1 { format!("{short}…") } else { short }
}

/// The newest `limit` messages of a channel, with day markers.
pub fn rows(state: &ServerState, channel: &EventId, me: &Key, limit: usize) -> Vec<Row> {
    let messages = state.messages(channel);
    let hidden = messages.len().saturating_sub(limit);
    let mut rows = Vec::with_capacity(messages.len() - hidden + 8);
    if hidden > 0 {
        rows.push(Row::Earlier(hidden));
    } else if let Some(c) = state.channels.iter().find(|c| c.id == *channel) {
        rows.push(Row::Start(c.name.clone().into()));
    }
    let am_admin = state.role_of(me) >= Some(Role::Admin);
    let mut previous: Option<(Key, u64, NaiveDate)> = None;
    for message in &messages[hidden..] {
        let day = local(message.ts).date_naive();
        if previous.is_none_or(|(_, _, d)| d != day) {
            rows.push(Row::Day(day));
        }
        let reply = message.reply_to.map(|id| match state.message(&id) {
            Some(m) => (state.name_of(&m.author).into(), preview(&m.text).into()),
            None => (SharedString::default(), "Deleted message".into()),
        });
        let grouped = reply.is_none()
            && previous.is_some_and(|(author, ts, d)| {
                author == message.author && d == day && message.ts.saturating_sub(ts) < GROUP_MS
            });
        previous = Some((message.author, message.ts, day));
        rows.push(Row::Message(Box::new(MessageRow {
            id: message.id,
            author: message.author,
            name: state.name_of(&message.author).into(),
            badge: badge(state.role_of(&message.author)),
            ts: message.ts,
            text: message.text.clone().into(),
            edited: message.edited,
            reply,
            reactions: message
                .reactions
                .iter()
                .map(|(emoji, who)| (emoji.clone().into(), who.len(), who.contains(me)))
                .collect(),
            grouped,
            mine: message.author == *me,
            can_delete: message.author == *me || am_admin,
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
    use earlybird_core::Node;
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn groups_replies_and_older_messages() {
        let dir = TempDir::new().unwrap();
        let mut node = Node::open(dir.path()).unwrap();
        node.set_display_name("Ada").unwrap();
        let (server, _) = node.create_server("Friends").unwrap();
        let channel = node.server(&server).unwrap().channels[0].id;
        let me = node.me();
        let first = node.post(server, channel, "one", None).unwrap().id();
        node.post(server, channel, "two", None).unwrap();
        node.post(server, channel, "three", Some(first)).unwrap();
        let state = node.server(&server).unwrap();

        let all = rows(state, &channel, &me, 100);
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
        assert_eq!(messages[2].reply.as_ref().unwrap().1, "one");
        assert_eq!(messages[0].badge, Some("Owner"));

        let newest = rows(state, &channel, &me, 1);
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
