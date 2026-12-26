//! Home: everything we have not read yet, by where it was said, to answer right there. What was new when one came stays
//! until one leaves, so that nothing jumps away while it is read.

use std::collections::BTreeMap;

use earlybird_core::{ChannelKind, EventId, Node, ServerId};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::{Earlybird, read_up_to};
use crate::design::Design;
use crate::ease::Reachable;
use crate::format::{colour_among, moment};
use crate::model::{self, Who};
use crate::profile::face;
use crate::reading::Spot;
use crate::sidebar::tool;
use crate::skies::wire::{Seat, faces};
use crate::theme::{coloured, palette, within};
use crate::{channels, emoji, home, menus, reading, replies, tags, talks, voice};

/// How many messages of one place are shown.
const LAST: usize = 3;
/// Tells the birds here apart from those in lists.
const HERE: usize = 30_000;

/// Somewhere with something new, and since when.
pub struct Fresh {
    pub server: ServerId,
    pub channel: EventId,
    after: u64,
}

/// Where a place is answered from here.
pub struct Answer {
    input: Entity<InputState>,
    _typing: Subscription,
}

/// What a place is called, what it is on if that needs saying, and its sign.
pub fn called(app: &Earlybird, spot: &Spot) -> (String, String, IconName) {
    let node = app.client.node();
    if node.talk(&spot.server).is_some() {
        let on = talks::home_of(&node, &spot.server).and_then(|home| Some(node.server(&home)?.name.clone()));
        return (talks::title(&node, &spot.server), on.unwrap_or_default(), IconName::Lock);
    }
    let Some(state) = node.server(&spot.server) else { return (String::new(), String::new(), IconName::Hash) };
    let channel = state.channel(&spot.channel);
    let name = channel.map(|channel| channel.name.clone()).unwrap_or_default();
    (name, state.name.clone(), channel.map_or(IconName::Hash, channels::icon_of))
}

/// Where something is new that is not on screen.
pub fn elsewhere(app: &Earlybird) -> Vec<Spot> {
    let shown = |spot: &Spot| {
        let place = Some((spot.server, spot.channel));
        app.server.zip(app.channel) == place || app.simple.columns.iter().any(|column| Some(column.place) == place)
    };
    reading::places(app).into_iter().filter(|spot| spot.new > 0 && !shown(spot)).collect()
}

/// Whether one can write there now.
fn is_open(node: &Node, server: &ServerId, channel: &EventId) -> bool {
    let state = node.server(server);
    let there = state.and_then(|state| Some((state, state.channel(channel)?)));
    there.is_some_and(|(state, channel)| channels::closed(state, channel).is_none()) && !node.is_catching_up(server)
}

impl Earlybird {
    /// Notes what is new while we are at home, and has a box ready to answer each.
    pub fn keep_news(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.main.is_some() {
            return;
        }
        let at_home = self.design == Design::Simple && self.server.is_none();
        if at_home {
            let places = reading::places(self);
            let node = self.client.node();
            self.simple.news.retain(|one| places.iter().any(|spot| spot.channel == one.channel));
            for spot in places.into_iter().filter(|spot| spot.new > 0) {
                if !self.simple.news.iter().any(|one| one.channel == spot.channel) {
                    let after = read_up_to(&node, &spot.server, &spot.channel);
                    self.simple.news.push(Fresh { server: spot.server, channel: spot.channel, after });
                }
            }
        } else {
            self.simple.news.clear();
        }
        let news = &self.simple.news;
        let is_new = |channel: &EventId| news.iter().any(|one| one.channel == *channel);
        // What is half written stays for when one is back.
        self.simple.answers.retain(|channel, one| is_new(channel) || !one.input.read(cx).value().trim().is_empty());
        let places: Vec<_> = news.iter().map(|one| (one.server, one.channel)).collect();
        for (server, channel) in places {
            if self.simple.answers.contains_key(&channel) {
                continue;
            }
            let (name, ..) = called(self, &Spot { server, channel, new: 0 });
            let private = self.client.node().talk(&server).is_some_and(|talk| talk.is_pair());
            let hint = if private { format!("Answer {name}") } else { format!("Answer in {name}") };
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
            let typing = cx.subscribe_in(&input, window, move |app, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => app.answer_news(server, channel, window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            });
            self.simple.answers.insert(channel, Answer { input, _typing: typing });
        }
    }

    fn answer_news(&mut self, server: ServerId, channel: EventId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(answer) = self.simple.answers.get(&channel) else { return };
        let input = answer.input.clone();
        let text = input.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return input.update(cx, |input, cx| input.focus(window, cx));
        }
        let text = tags::encode(&text, &tags::people(&self.client.node(), &server));
        let text = emoji::encode(&text, &self.typed_emoji(Some(server)));
        let result = self.client.act(server, |node| node.answer(server, channel, &text, &[]));
        if result.is_ok() {
            input.update(cx, |input, cx| {
                input.set_value("", window, cx);
                input.focus(window, cx);
            });
            // Whoever answers has read it.
            self.tell_read(server, channel);
            self.read_places(&[(server, channel)], window, cx);
        }
        self.report(result, window, cx);
    }

    fn done_with(&mut self, server: ServerId, channel: EventId, window: &mut Window, cx: &mut Context<Self>) {
        self.simple.news.retain(|one| one.channel != channel);
        // It was all there to read.
        self.tell_read(server, channel);
        self.read_places(&[(server, channel)], window, cx);
    }
}

/// "Bo", "Bo and Cleo", "Bo, Cleo and 2 others".
fn together(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [one, other] => format!("{one} and {other}"),
        [one, other, third] => format!("{one}, {other} and {third}"),
        [one, other, rest @ ..] => format!("{one}, {other} and {} others", rest.len()),
    }
}

/// The calls that go on without us.
fn calls(app: &Earlybird, cx: &mut Context<Earlybird>) -> Vec<AnyElement> {
    let ours = app.client.voice().map(|spot| spot.channel);
    let rooms: Vec<(ServerId, String, EventId, String)> = {
        let node = app.client.node();
        let states: Vec<_> = node.my_servers().into_iter().filter_map(|id| node.server(&id)).collect();
        let rooms = states.into_iter().flat_map(|state| {
            state.channels_of(ChannelKind::Voice).map(|room| (state.id, state.name.clone(), room.id, room.name.clone()))
        });
        rooms.collect()
    };
    let mut cards = Vec::new();
    for (server, on, room, name) in rooms {
        let people: Vec<_> = voice::occupants(app, server, &[(room, name.clone())]).into_iter().flatten().collect();
        if people.is_empty() || ours == Some(room) {
            continue;
        }
        let names: Vec<_> = people.iter().map(|person| person.who.name.to_string()).collect();
        let are = if names.len() == 1 { "is" } else { "are" };
        let words = format!("{} {are} in {name}", together(&names));
        let colours = app.page_colours(&server, cx);
        let card = within(colours, || {
            let p = palette(cx);
            let seats = people.into_iter().map(Seat::in_voice).collect();
            let n = cards.len();
            div()
                .p_4()
                .flex()
                .items_center()
                .gap_4()
                .rounded(px(18.))
                .bg(if colours.is_some() { p.bg } else { p.surface })
                .child(faces(app, 40., 184., p.bright, seats, HERE + 100 * n, cx).flex_none())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(17.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(p.bright)
                                .child(words.clone()),
                        )
                        .child(div().truncate().text_color(p.secondary).child(on)),
                )
                .child(
                    div()
                        .id(("join-call", n))
                        .aria_label(format!("Join {name}"))
                        .test_support()
                        .flex_none()
                        .h(px(40.))
                        .px_5()
                        .flex()
                        .items_center()
                        .rounded(px(12.))
                        .bg(p.accent)
                        .text_color(p.on_accent)
                        .text_size(px(15.))
                        .font_weight(FontWeight::BOLD)
                        .cursor_pointer()
                        .reachable(cx)
                        .hover(|s| s.opacity(0.9))
                        .child("Join")
                        .on_click(cx.listener(move |app, _, window, cx| app.join_voice(server, room, window, cx))),
                )
        });
        cards.push(coloured(colours, card).into_any_element());
    }
    cards
}

/// A message as it is shown here.
struct Said {
    id: EventId,
    who: Who,
    at: u64,
    text: String,
}

/// One place with what is new there.
fn section(app: &Earlybird, n: usize, one: &Fresh, cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    let (server, channel) = (one.server, one.channel);
    let (name, on, _) = called(app, &Spot { server, channel, new: 0 });
    let (said, all, hue, open) = {
        let node = app.client.node();
        let state = node.server(&server);
        let messages = state.map_or(&[][..], |state| state.messages(&channel));
        let fresh: Vec<_> = messages.iter().rev().take_while(|message| message.ts > one.after).collect();
        let said = state.map_or_else(Vec::new, |state| {
            let last = fresh.iter().take(LAST).rev();
            let said = last.map(|message| Said {
                id: message.id,
                who: Who::on(state, &message.author),
                at: message.ts,
                text: model::in_words(state, &message.text),
            });
            said.collect()
        });
        let home = if node.talk(&server).is_some() { talks::home_of(&node, &server) } else { Some(server) };
        (said, fresh.len(), home.map(|home| colour_among(&home, &node.my_servers())), is_open(&node, &server, &channel))
    };
    let about = match (on.is_empty(), all > LAST) {
        (true, false) => "Private".to_owned(),
        (true, true) => format!("Private, the last {LAST} of {all}"),
        (false, false) => on,
        (false, true) => format!("{on}, the last {LAST} of {all}"),
    };
    let title = div()
        .id(("news", n))
        .aria_label(format!("Go to {name}, {about}"))
        .test_support()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(10.))
        .cursor_pointer()
        .reachable(cx)
        .children(hue.map(|hue| div().flex_none().size(px(12.)).rounded(px(4.)).bg(hue)))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(21.))
                .line_height(px(28.))
                .font_weight(FontWeight::BOLD)
                .text_color(p.bright)
                .child(name.clone()),
        )
        .child(div().flex_none().text_color(p.muted).child(about))
        .on_click(cx.listener(move |app, event: &ClickEvent, window, cx| {
            app.go_or_beside(server, channel, event, window, cx);
        }));
    let title = menus::on_channel(title, server, channel, cx);
    let read = Button::new(("read-news", n))
        .ghost()
        .small()
        .label("Mark as read")
        .accessibility_label(format!("Mark {name} as read"))
        .on_click(cx.listener(move |app, _, window, cx| app.done_with(server, channel, window, cx)));
    let mut rows = Vec::new();
    for (at, one) in said.into_iter().enumerate() {
        let id = one.id;
        rows.push(
            div()
                .id(("new-message", at))
                .aria_label(format!("{}: {}", one.who.name, one.text))
                .test_support()
                .px_2()
                .py(px(6.))
                .flex()
                .gap_3()
                .rounded(px(12.))
                .cursor_pointer()
                .reachable(cx)
                .hover(|s| s.bg(p.row))
                .child(face(app, &one.who, 36., false, cx).flex_none())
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
                                        .min_w_0()
                                        .truncate()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.bright)
                                        .child(one.who.name.clone()),
                                )
                                .child(div().flex_none().text_size(px(13.)).text_color(p.muted).child(moment(one.at))),
                        )
                        .child(div().text_size(px(16.)).line_height(px(23.)).line_clamp(4).child(one.text)),
                )
                .on_click(cx.listener(move |app, _, window, cx| {
                    app.show_message((server, channel), id, window, cx);
                })),
        );
    }
    let answer = app.simple.answers.get(&channel).filter(|_| open).map(|answer| {
        let writing = !answer.input.read(cx).value().trim().is_empty();
        div()
            .mt(px(6.))
            .h(px(46.))
            .pl_2()
            .pr(px(6.))
            .flex()
            .items_center()
            .rounded(px(14.))
            .bg(p.field)
            .child(div().flex_1().min_w_0().child(
                Input::new(&answer.input).appearance(false).aria_label(format!("Answer {name}")).text_size(px(15.)),
            ))
            .child(
                tool("send-news", IconName::SendHorizontal, "Send")
                    .accessibility_label(format!("Send to {name}"))
                    .text_color(if writing { p.bright } else { p.muted })
                    .on_click(cx.listener(move |app, _, window, cx| app.answer_news(server, channel, window, cx))),
            )
    });
    div()
        .id(("news-of", n))
        .flex()
        .flex_col()
        .child(div().px_2().pb_1().flex().items_center().gap_3().child(title).child(div().flex_1()).child(read))
        .children(rows)
        .children(answer)
        .into_any_element()
}

/// The page itself.
pub fn page(app: &Earlybird, cx: &mut Context<Earlybird>) -> AnyElement {
    if app.client.node().is_unused() {
        return home::start(app, cx);
    }
    let p = palette(cx);
    let calls = calls(app, cx);
    let sections: Vec<_> = app.simple.news.iter().enumerate().map(|(n, one)| section(app, n, one, cx)).collect();
    let nothing = sections.is_empty().then(|| {
        div()
            .id("all-read")
            .aria_label("You have read everything")
            .test_support()
            .px_2()
            .child(
                div()
                    .text_size(px(26.))
                    .line_height(px(34.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(p.bright)
                    .child("You have read everything"),
            )
            .child(div().mt_1().text_color(p.secondary).child("What your friends write next shows up here."))
    });
    // Those with something new are above already.
    let new: BTreeMap<ServerId, ()> = app.simple.news.iter().map(|one| (one.server, ())).collect();
    let servers = replies::on_servers(app, |server| !new.contains_key(server), cx);
    div()
        .id("news-page")
        .test_support()
        .size_full()
        .overflow_y_scroll()
        .bg(p.bg)
        .child(
            div()
                .w_full()
                .max_w(px(860.))
                .mx_auto()
                .px(px(28.))
                .py(px(28.))
                .flex()
                .flex_col()
                .gap(px(30.))
                .children((!calls.is_empty()).then(|| div().flex().flex_col().gap_3().children(calls)))
                .children(nothing)
                .children(sections)
                .children(servers),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::together;

    #[test]
    fn it_says_who_is_together() {
        let names = |all: &[&str]| all.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
        assert_eq!(together(&names(&["Bo"])), "Bo");
        assert_eq!(together(&names(&["Bo", "Cleo"])), "Bo and Cleo");
        assert_eq!(together(&names(&["Bo", "Cleo", "Dan"])), "Bo, Cleo and Dan");
        assert_eq!(together(&names(&["Bo", "Cleo", "Dan", "Eve"])), "Bo, Cleo and 2 others");
    }
}
