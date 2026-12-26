//! Who has read what we said, and when. It stands below the last message that each of them has read. Those who have an
//! older version, or have turned this off, do not say so.

use std::collections::BTreeSet;

use earlybird_core::{EventId, Key, Message, Node, ServerId, ServerState};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::{Earlybird, read_up_to};
use crate::design::style;
use crate::ease::Reachable;
use crate::format;
use crate::model::{MessageRow, Who};
use crate::profile::{face, small_heading};
use crate::theme::palette;

/// How many of our own messages are looked through for the last one that somebody has read.
const LOOKED_THROUGH: usize = 40;
/// How many faces there are below one, and how many names.
const FACES: usize = 5;
const NAMES: usize = 3;

/// Somebody who has read a message, and when.
pub type Reader = (Who, u64);

/// For each of our messages that is the last one that somebody has read: who that is.
pub fn last_read(node: &Node, state: &ServerState, messages: &[Message]) -> Vec<(EventId, Vec<Reader>)> {
    if !node.tells_reads() {
        return Vec::new();
    }
    let me = node.me();
    let mut found: BTreeSet<Key> = BTreeSet::new();
    let mut all = Vec::new();
    for message in messages.iter().rev().filter(|message| message.author == me).take(LOOKED_THROUGH) {
        if found.len() + 1 >= state.members.len() {
            break;
        }
        let seen = node.seen_by(&state.id, &message.id);
        let new: Vec<Reader> = seen
            .into_iter()
            .filter(|(who, _)| found.insert(*who))
            .map(|(who, at)| (Who::on(state, &who), at))
            .collect();
        if !new.is_empty() {
            all.push((message.id, new));
        }
    }
    all
}

/// When that was, within a sentence.
fn moment(at: u64) -> String {
    let words = format::moment(at);
    let day = ["Today", "Yesterday"].into_iter().find(|day| words.starts_with(day));
    day.map_or(words.clone(), |day| words.replacen(day, &day.to_lowercase(), 1))
}

/// Who that is, in a few words. Between two it is clear who.
fn in_words(readers: &[Reader], between_two: bool) -> String {
    let names = || readers.iter().map(|(who, _)| who.name.to_string()).collect::<Vec<_>>();
    match readers {
        [(_, at)] if between_two => format!("Seen {}", moment(*at)),
        [(who, at)] => format!("Seen by {}, {}", who.name, moment(*at)),
        some if some.len() <= NAMES => {
            let mut names = names();
            let last = names.pop().unwrap_or_default();
            format!("Seen by {} and {last}", names.join(", "))
        }
        many => format!("Seen by {} people", many.len()),
    }
}

/// The line below a message.
pub fn line(app: &Earlybird, m: &MessageRow, cx: &mut Context<Earlybird>) -> Option<AnyElement> {
    if m.seen.is_empty() {
        return None;
    }
    let p = palette(cx);
    let id = m.id;
    let between_two = {
        let node = app.client.node();
        app.server.and_then(|server| node.talk(&server)).is_some_and(|talk| talk.is_pair())
    };
    let words = in_words(&m.seen, between_two);
    let each = m.seen.iter().map(|(who, at)| format!("{}, {}", who.name, moment(*at))).collect::<Vec<_>>().join("\n");
    let faces: Vec<_> = m.seen.iter().take(FACES).map(|(who, _)| face(app, who, 18., false, cx)).collect();
    let line = div()
        .id("seen")
        .aria_label(words.clone())
        .test_support()
        .max_w_full()
        .py(px(2.))
        .px(px(4.))
        .flex()
        .items_center()
        .gap(px(5.))
        .rounded(px(8.))
        .cursor_pointer()
        .reachable(cx)
        .text_size(px(style(cx).small.min(13.)))
        .text_color(p.muted)
        .hover(|s| s.text_color(p.bright))
        .tooltip(move |window, cx| Tooltip::new(each.clone()).build(window, cx))
        .map(|this| {
            if between_two {
                this.child(Icon::new(IconName::CheckCheck).flex_none().size(px(15.)))
            } else {
                this.child(div().flex_none().flex().gap(px(2.)).children(faces))
            }
        })
        .child(div().min_w_0().truncate().child(words))
        .on_click(cx.listener(move |app, _, window, cx| show(app, id, window, cx)));
    // No wider than its words.
    Some(div().max_w_full().flex().child(line).into_any_element())
}

/// Everybody who has read one of our messages, and those who have not said so.
pub fn show(app: &mut Earlybird, message: EventId, window: &mut Window, cx: &mut Context<Earlybird>) {
    let Some(server) = app.server else { return };
    let app = cx.entity();
    window.open_dialog(cx, move |dialog, window, cx| {
        let p = palette(cx);
        let (seen, others) = people(&app.read(cx).client.node(), server, &message);
        let row = |n: usize, who: Who, at: Option<u64>, cx: &mut App| {
            let face = app.update(cx, |app, cx| face(app, &who, 34., false, cx));
            let when = at.map_or_else(String::new, format::moment);
            div()
                .id(("reader", n))
                .aria_label(if at.is_some() { format!("{}, {when}", who.name) } else { who.name.to_string() })
                .test_support()
                .flex_none()
                .h(px(46.))
                .flex()
                .items_center()
                .gap_3()
                .child(face)
                .child(div().flex_1().min_w_0().truncate().text_color(p.bright).child(who.name))
                .child(div().flex_none().text_size(px(14.)).text_color(p.secondary).child(when))
        };
        let nobody = seen.is_empty();
        let seen: Vec<_> = seen.into_iter().enumerate().map(|(n, (who, at))| row(n, who, Some(at), cx)).collect();
        let start = seen.len();
        let others: Vec<_> = others.into_iter().enumerate().map(|(n, who)| row(start + n, who, None, cx)).collect();
        let rest = (!others.is_empty()).then(|| {
            let why = "Whoever has an older Earlybird, or has turned this off, never shows up above.";
            div()
                .pt_3()
                .child(small_heading("NOT SEEN YET", cx))
                .children(others)
                .child(div().pt_1().text_size(px(13.)).text_color(p.muted).child(why))
        });
        let none = nobody.then(|| div().text_color(p.secondary).child("Nobody has said so yet."));
        let high = (window.viewport_size().height - px(260.)).max(px(120.));
        dialog.title("Seen by").w(px(400.)).child(
            div()
                .id("readers")
                .test_support()
                .max_h(high)
                .overflow_y_scroll()
                .children(none)
                .children(seen)
                .children(rest),
        )
    });
}

/// Who has read a message, the first of them first, and who else could.
fn people(node: &Node, server: ServerId, message: &EventId) -> (Vec<Reader>, Vec<Who>) {
    let Some(state) = node.server(&server) else { return Default::default() };
    let seen = node.seen_by(&server, message);
    let others = state.members.keys().filter(|key| **key != node.me() && !seen.iter().any(|(who, _)| who == *key));
    let mut others: Vec<Who> = others.map(|key| Who::on(state, key)).collect();
    others.sort_by_key(|who| who.name.to_lowercase());
    (seen.into_iter().map(|(who, at)| (Who::on(state, &who), at)).collect(), others)
}

impl Earlybird {
    /// Tells those who wrote what is in a channel that we have read it. To be asked for before that is noted down here:
    /// it goes by what was read until then. Not while our copy is in use.
    pub fn tell_read(&self, server: ServerId, channel: EventId) {
        let before = read_up_to(&self.client.node(), &server, &channel);
        // That it is on screen matters more than that somebody hears of it.
        let _ = self.client.note_read(server, channel, before);
    }
}

#[cfg(test)]
mod tests {
    use earlybird_core::{Checked, now_ms};
    use tempfile::TempDir;

    use super::{EventId, Node, in_words, last_read, moment, people};

    #[test]
    fn everybody_stands_below_the_last_they_have_read() {
        let folders: [TempDir; 3] = std::array::from_fn(|_| TempDir::new().unwrap());
        let [mut ada, mut bo, mut cy] = folders.each_ref().map(|folder| Node::open(folder.path()).unwrap());
        for (node, name) in [(&mut ada, "Ada"), (&mut bo, "Bo"), (&mut cy, "Cy")] {
            node.set_display_name(name).unwrap();
        }
        let (server, _) = ada.create_server("Friends").unwrap();
        for node in [&mut bo, &mut cy] {
            node.join(ada.invite(server, 60_000).unwrap()).unwrap();
            for back in [false, true, false] {
                let (from, to) = if back { (&mut *node, &mut ada) } else { (&mut ada, &mut *node) };
                let missing = from.missing_for(&server, &to.vector(&server));
                to.ingest(server, Checked::all(missing), true).unwrap();
            }
        }
        let channel = ada.server(&server).unwrap().channels[0].id;
        let [one, two, three] = ["one", "two", "three"].map(|text| ada.post(server, channel, text, None).unwrap().id());
        let at = now_ms();
        let read = |node: &Node, ids: &[EventId]| {
            ada.take_reads(node.me(), server, ids.iter().map(|id| (*id, at)).collect()).unwrap();
        };
        let shown = || {
            let state = ada.server(&server).unwrap();
            let all = last_read(&ada, state, state.messages(&channel)).into_iter();
            all.map(|(id, who)| (id, in_words(&who, false))).collect::<Vec<_>>()
        };
        assert!(shown().is_empty());
        read(&bo, &[one]);
        read(&cy, &[one, two]);
        let when = moment(at);
        assert_eq!(shown(), [(two, format!("Seen by Cy, {when}")), (one, format!("Seen by Bo, {when}"))]);
        read(&bo, &[two, three]);
        read(&cy, &[three]);
        assert_eq!(shown(), [(three, "Seen by Bo and Cy".to_owned())]);
        let (seen, others) = people(&ada, server, &two);
        assert_eq!((seen.len(), others.len()), (2, 0));
        ada.set_tells_reads(false).unwrap();
        assert!(shown().is_empty());
    }
}
