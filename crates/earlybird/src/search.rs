//! Lists of messages to go to: what a search finds, and what is pinned in a channel.

use std::cmp::Reverse;

use earlybird_core::{ChannelKind, EventId, Message, Node, ServerId, ServerState};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::design::{corner, letters};
use crate::dialogs::focus_later;
use crate::ease::Reachable;
use crate::format::moment;
use crate::model::{Who, in_words, preview};
use crate::profile::face;
use crate::sidebar::tool;
use crate::talks;
use crate::theme::palette;

/// A server, or a conversation, and the channel in it.
type Place = (ServerId, EventId);

/// How many are listed. Whoever needs more had better search for more words.
const MOST: usize = 40;
/// Fewer letters are in nearly everything.
const FEWEST_LETTERS: usize = 2;

/// A message to go to.
#[derive(Clone)]
struct Hit {
    place: Place,
    id: EventId,
    who: Who,
    ts: u64,
    said: String,
    /// The name of where it was said.
    on: String,
}

impl Hit {
    fn new(node: &Node, state: &ServerState, channel: EventId, message: &Message) -> Self {
        let on = if node.talk(&state.id).is_some() {
            talks::title(node, &state.id)
        } else {
            format!("#{}, {}", state.channel(&channel).map_or("", |c| &c.name), state.name)
        };
        Self {
            place: (state.id, channel),
            id: message.id,
            who: Who::on(state, &message.author),
            ts: message.ts,
            said: preview(state, &message.text),
            on,
        }
    }
}

/// The start of the line that has the first of `words`, or else of the message.
fn line_with(text: &str, words: &[String]) -> String {
    /// Letters before the word.
    const BEFORE: usize = 30;
    const WHOLE: usize = 90;
    let has = |line: &&str| words.first().is_some_and(|word| line.to_lowercase().contains(word));
    let line = text.lines().find(has).or_else(|| text.lines().next()).unwrap_or_default().trim();
    let lower = line.to_lowercase();
    let at = words.first().and_then(|word| lower.find(word)).map_or(0, |at| lower[..at].chars().count());
    let from = if at > WHOLE - BEFORE { at - BEFORE } else { 0 };
    let shown: String = line.chars().skip(from).take(WHOLE).collect();
    let before = if from > 0 { "…" } else { "" };
    let after = if line.chars().count() > from + WHOLE { "…" } else { "" };
    format!("{before}{shown}{after}")
}

/// Messages with all the words of `query`: those said here first, then those on this server, and the newest first.
fn find(node: &Node, query: &str, here: Option<Place>) -> Vec<Hit> {
    let query = query.trim().to_lowercase();
    if query.chars().count() < FEWEST_LETTERS {
        return Vec::new();
    }
    let words: Vec<String> = query.split_whitespace().map(str::to_owned).collect();
    let mut found: Vec<(&ServerState, EventId, &Message)> = Vec::new();
    for state in node.my_servers().into_iter().chain(node.talks()).filter_map(|id| node.server(&id)) {
        let has_them = |message: &&Message| {
            // Only what has one of these can read otherwise than it is stored.
            let text = if message.text.contains('<') { in_words(state, &message.text) } else { message.text.clone() };
            let text = text.to_lowercase();
            words.iter().all(|word| text.contains(word))
        };
        for channel in state.channels.iter().filter(|c| c.kind != ChannelKind::Voice) {
            let there = state.messages(&channel.id).iter().rev().filter(has_them).take(MOST);
            found.extend(there.map(|message| (state, channel.id, message)));
        }
    }
    let away = |server: ServerId, channel: EventId| match here {
        Some(place) if place == (server, channel) => 0,
        Some((ours, _)) if ours == server => 1,
        _ => 2,
    };
    found.sort_by_key(|(state, channel, message)| (away(state.id, *channel), Reverse((message.ts, message.id))));
    found.truncate(MOST);
    let hit = |(state, channel, message): (&ServerState, EventId, &Message)| Hit {
        said: line_with(&in_words(state, &message.text), &words),
        ..Hit::new(node, state, channel, message)
    };
    found.into_iter().map(hit).collect()
}

/// Goes to a message, and closes the list it was in.
fn go(app: &Entity<Earlybird>, hit: &Hit, window: &mut Window, cx: &mut App) {
    window.close_dialog(cx);
    let (place, id) = (hit.place, hit.id);
    app.update(cx, |app, cx| app.show_message(place, id, window, cx));
}

/// The list itself. `chosen` is the one that Enter goes to.
fn list(app: &Entity<Earlybird>, hits: &[Hit], chosen: Option<usize>, window: &Window, cx: &mut App) -> AnyElement {
    let p = palette(cx);
    let mut rows = Vec::new();
    for (n, hit) in hits.iter().enumerate() {
        let photo = app.update(cx, |app, cx| face(app, &hit.who, 32., false, cx).into_any_element());
        let (to, one) = (app.clone(), hit.clone());
        let about = format!("{} · {}", hit.on, moment(hit.ts));
        rows.push(
            div()
                .id(("hit", n))
                .aria_label(format!("Message by {}: {}", hit.who.name, hit.said))
                .test_support()
                .p_2()
                .flex()
                .items_center()
                .gap_3()
                .rounded(corner(8., cx))
                .cursor_pointer()
                .reachable(cx)
                .when(chosen == Some(n), |this| this.bg(p.active))
                .hover(|s| s.bg(p.hover))
                .child(div().flex_none().child(photo))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_none()
                                        .max_w(px(180.))
                                        .truncate()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.bright)
                                        .child(hit.who.name.clone()),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(letters(12., cx))
                                        .text_color(p.muted)
                                        .child(about),
                                ),
                        )
                        .child(div().truncate().text_color(p.text).child(hit.said.clone())),
                )
                .on_click(move |_, window, cx| go(&to, &one, window, cx)),
        );
    }
    let height = px(440.).min(window.viewport_size().height - px(220.));
    div().id("hits").max_h(height).overflow_y_scroll().children(rows).into_any_element()
}

struct Search {
    app: Entity<Earlybird>,
    input: Entity<InputState>,
    here: Option<Place>,
    hits: Vec<Hit>,
    _typing: Subscription,
}

/// Ctrl+F: looks for words in everything that was said.
pub fn open(window: &mut Window, cx: &mut Context<Earlybird>) {
    let app = cx.entity();
    // It is being updated now, so what is needed of it is asked for later.
    window.defer(cx, move |window, cx| {
        let here = app.read_with(cx, |app, _| app.server.zip(app.channel));
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Words that were said"));
        focus_later(&input, window, cx);
        let search = cx.new(|cx| {
            let typing = cx.subscribe(&input, |this: &mut Search, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let query = input.read(cx).value().to_string();
                    this.hits = find(&this.app.read(cx).client.node(), &query, this.here);
                    cx.notify();
                }
            });
            Search { app, input, here, hits: Vec::new(), _typing: typing }
        });
        window.open_dialog(cx, move |dialog, _, _| {
            let on_enter = search.clone();
            dialog.title("Search messages").w(px(560.)).child(search.clone()).on_ok(move |_, window, cx| {
                let (app, first) = on_enter.read_with(cx, |this, _| (this.app.clone(), this.hits.first().cloned()));
                if let Some(first) = first {
                    go(&app, &first, window, cx);
                }
                // Going there closes it.
                false
            })
        });
    });
}

impl Render for Search {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let typed = self.input.read(cx).value().trim().chars().count();
        let note = if typed < FEWEST_LETTERS {
            Some("It looks through every server and conversation you are in, on this PC.")
        } else if self.hits.is_empty() {
            Some("Nobody said that, as far as you have it.")
        } else {
            None
        };
        let list = list(&self.app.clone(), &self.hits, Some(0), window, cx);
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(Input::new(&self.input))
            .children(note.map(|note| div().px_2().text_color(p.muted).child(note)))
            .child(list)
    }
}

/// Opens what is pinned in the channel on screen, if anything is.
pub fn pins_button(app: &Earlybird, server: ServerId, cx: &mut Context<Earlybird>) -> Option<Button> {
    let channel = app.channel?;
    app.client.node().server(&server)?.pinned(&channel).next()?;
    Some(
        tool("pins", IconName::Pin, "Pinned messages")
            .on_click(cx.listener(move |_, _, window, cx| open_pins((server, channel), window, cx))),
    )
}

fn open_pins(place: Place, window: &mut Window, cx: &mut Context<Earlybird>) {
    let app = cx.entity();
    window.open_dialog(cx, move |dialog, window, cx| {
        let hits: Vec<Hit> = {
            let node = app.read(cx).client.node();
            let (server, channel) = place;
            let state = node.server(&server);
            state.map_or_else(Vec::new, |state| {
                state.pinned(&channel).map(|message| Hit::new(&node, state, channel, message)).collect()
            })
        };
        let none = hits.is_empty().then(|| div().py_4().text_color(palette(cx).muted).child("Nothing is pinned here."));
        let list = list(&app, &hits, None, window, cx);
        dialog.title("Pinned messages").w(px(560.)).child(div().children(none).child(list))
    });
}

#[cfg(test)]
mod tests {
    use earlybird_core::{Node, ServerId};
    use tempfile::TempDir;

    use super::{find, line_with};

    #[test]
    fn words_are_found_wherever_they_were_said() {
        let dir = TempDir::new().unwrap();
        let mut node = Node::open(dir.path()).unwrap();
        node.set_display_name("Ada").unwrap();
        let (one, _) = node.create_server("One").unwrap();
        let (two, _) = node.create_server("Two").unwrap();
        let general = |node: &Node, server: &ServerId| node.server(server).unwrap().channels[0].id;
        let (first, second) = (general(&node, &one), general(&node, &two));
        node.post(one, first, "Dinner on Friday, at eight", None).unwrap();
        node.post(two, second, "friday is fine", None).unwrap();
        let gone = node.post(two, second, "Friday, not", None).unwrap().id();
        node.delete(two, gone).unwrap();
        let said = |query: &str, here| find(&node, query, here).into_iter().map(|hit| hit.said).collect::<Vec<_>>();
        assert_eq!(said("friday", None), ["friday is fine", "Dinner on Friday, at eight"]);
        assert_eq!(said("friday", Some((one, first)))[0], "Dinner on Friday, at eight", "what is here comes first");
        assert_eq!(said(" EIGHT  dinner ", None), ["Dinner on Friday, at eight"], "all words, in any order");
        for nothing in ["saturday", "f", "", "friday saturday"] {
            assert!(said(nothing, None).is_empty(), "{nothing:?}");
        }
        assert_eq!(find(&node, "fine", None)[0].on, "#general, Two");
    }

    #[test]
    fn the_part_with_the_word_is_shown() {
        let words = ["eight".to_owned()];
        assert_eq!(line_with("first line\nat eight", &words), "at eight");
        let long = format!("{} eight {}", "a".repeat(200), "b".repeat(200));
        let shown = line_with(&long, &words);
        assert!(shown.contains("eight") && shown.starts_with('…') && shown.ends_with('…'));
        assert_eq!(shown.chars().count(), 92);
    }
}
