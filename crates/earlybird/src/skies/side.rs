//! The left side in Skies: voice channels as wires with whoever is in them, the channels to write in, and our own
//! corner. For our own places, the people we write to.

use earlybird_core::{EventId, Power, ServerId};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::wire::{Seat, Wire, wire};
use super::{Ink, Kind, below, button, count};
use crate::app::{Earlybird, tagged, unread};
use crate::design::style;
use crate::model::{self, Who};
use crate::profile::{self, Pointed, face};
use crate::screen::Place;
use crate::settings::Section;
use crate::sidebar::{tag_badge, tool};
use crate::theme::palette;
use crate::voice::{Person, occupants};
use crate::{channels, events, friends, pages, roles, talks, voice};

/// How wide it is, up to where the conversation begins, and how much of that stays free on the left.
pub const WIDE: f32 = 284.;
const EDGE: f32 = 16.;

pub fn left(app: &mut Earlybird, cx: &mut Context<Earlybird>) -> AnyElement {
    let list = match (pages::list(app), app.beside()) {
        (Some((back, lines)), _) => all_pages(back, lines, cx),
        (None, Some(server)) => places(app, server, cx),
        (None, None) => conversations(app, cx),
    };
    let list = div().id("channels").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().pb_3().children(list);
    // During a call its bar has the microphone, and the rest goes to the top.
    let corner = app.call.is_none().then(|| corner(app, cx));
    div().w(px(WIDE)).h_full().flex().flex_col().child(list).children(corner).into_any_element()
}

/// The words above some channels, with a way to add another.
fn group(text: &'static str, add: Option<Button>, cx: &App) -> Div {
    div()
        .flex_none()
        .h(px(44.))
        .pl(px(EDGE + 12.))
        .pr(px(EDGE + 8.))
        .flex()
        .items_center()
        .child(
            div().flex_1().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(style(cx).soft).child(text),
        )
        .children(add)
}

/// One line in the list. The one that is open belongs to the conversation beside it.
fn row(id: impl Into<ElementId>, open: bool, high: f32, ink: Ink, cx: &App) -> Stateful<Div> {
    let style = style(cx);
    let row = div()
        .id(id)
        .flex_none()
        .ml(px(EDGE))
        .h(px(high))
        .pl_3()
        .flex()
        .items_center()
        .gap_3()
        .cursor_pointer()
        .text_size(px(style.text))
        .text_color(ink.words);
    if open {
        row.rounded_l(px(16.)).pr(px(EDGE + 12.)).bg(style.sheet).font_weight(FontWeight::SEMIBOLD)
    } else {
        row.rounded(px(14.)).mr(px(EDGE)).pr_3().hover(move |s| s.bg(ink.over))
    }
}

/// The way back, and every page there is beside the one that is open.
fn all_pages(back: String, lines: Vec<pages::Line>, cx: &mut Context<Earlybird>) -> Vec<AnyElement> {
    let ink = Ink::behind(cx);
    let label = format!("Back to {back}");
    let back = row("back-to", false, 48., ink, cx)
        .mb_3()
        .aria_label(label.clone())
        .test_support()
        .font_weight(FontWeight::SEMIBOLD)
        .child(Icon::new(IconName::ArrowLeft).size(px(20.)))
        .child(div().flex_1().min_w_0().truncate().child(label))
        .on_click(cx.listener(|app, _, window, cx| {
            app.close_page(window, cx);
        }));
    let lines = lines.into_iter().enumerate().map(|(n, line)| {
        row(("page", n), line.open, 48., ink, cx)
            .aria_label(line.name)
            .test_support()
            .child(Icon::new(line.icon).size(px(20.)))
            .child(div().flex_1().min_w_0().truncate().child(line.name))
            .children(line.unsaved.then(|| pages::unsaved_mark(cx)))
            .on_click(cx.listener(move |app, _, window, cx| app.open_page(line.place, window, cx)))
            .into_any_element()
    });
    std::iter::once(back.into_any_element()).chain(lines).collect()
}

/// A name, and what is said below it.
fn words(name: impl Into<SharedString>, line: Option<String>, strong: bool, ink: Ink) -> Div {
    let weight = if strong { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM };
    div()
        .flex_1()
        .min_w_0()
        .child(div().truncate().line_height(px(21.)).font_weight(weight).child(name.into()))
        .children(line.map(|line| below(line, ink).text_size(px(13.)).line_height(px(18.))))
}

/// The last thing said, and by whom, if there is anything new to say about it.
fn last_said(app: &Earlybird, server: &ServerId, channel: &EventId) -> Option<String> {
    let node = app.client.node();
    let state = node.server(server)?;
    let last = state.messages(channel).last()?;
    let who = if last.author == node.me() { "You".to_owned() } else { state.name_of(&last.author) };
    Some(format!("{who}: {}", model::preview(state, &last.text)))
}

/// A channel to write in, as listed.
struct Line {
    server: ServerId,
    id: EventId,
    name: String,
    icon: Option<IconName>,
    new: usize,
    tagged: bool,
    thread: bool,
}

fn places(app: &Earlybird, server: ServerId, cx: &mut Context<Earlybird>) -> Vec<AnyElement> {
    let in_use = channels::rooms_in_use(app, server);
    let node = app.client.node();
    let me = node.me();
    let Some(state) = node.server(&server).filter(|s| s.members.contains_key(&me)) else { return Vec::new() };
    let may_add = roles::may(&node, app.sight, &server, Power::Channels);
    let public = channels::listed(&node, state, app.channel).into_iter().map(|c| Line {
        server,
        id: c.id,
        name: c.name.clone(),
        icon: c.gathering.map(|_| IconName::CalendarClock),
        new: unread(&node, &server, &c.id),
        tagged: tagged(&node, &server, &c.id),
        thread: c.from.is_some(),
    });
    let private = talks::channels_beside(&node, &server, app.sight).into_iter().map(|id| Line {
        server: id,
        id,
        name: talks::title(&node, &id),
        icon: Some(IconName::Lock),
        new: unread(&node, &id, &id),
        tagged: tagged(&node, &id, &id),
        thread: false,
    });
    let lines: Vec<Line> = public.chain(private).collect();
    let rooms: Vec<_> =
        channels::rooms(state, |room| in_use.contains(room)).into_iter().map(|c| (c.id, c.name.clone())).collect();
    drop(node);

    let mut list: Vec<AnyElement> = Vec::new();
    list.extend(
        roles::sight_banner(app, server, cx)
            .map(|banner| div().flex_none().pl(px(EDGE)).pr(px(EDGE)).child(banner).into_any_element()),
    );
    if may_add || !rooms.is_empty() {
        let add = may_add.then(|| {
            tool("new-voice-channel", IconName::Plus, "Add a voice channel")
                .small()
                .on_click(cx.listener(|app, _, window, cx| channels::create(app, true, window, cx)))
        });
        list.push(group("Voice", add, cx).into_any_element());
        list.extend(voice_channels(app, server, rooms, cx));
    }
    let add = may_add.then(|| {
        tool("new-channel", IconName::Plus, "Add a channel")
            .small()
            .on_click(cx.listener(|app, _, window, cx| channels::create(app, false, window, cx)))
    });
    list.push(group("Chat", add, cx).into_any_element());
    for (index, line) in lines.into_iter().enumerate() {
        list.push(channel(app, index, line, cx));
    }
    let ahead = events::ahead(app, &server);
    if ahead > 0 {
        let ink = Ink::behind(cx);
        let soon = row("events", false, 46., ink, cx)
            .aria_label("Events")
            .test_support()
            .child(Icon::new(IconName::Calendar).size(px(18.)))
            .child(words("Events", None, false, ink))
            .child(below(ahead.to_string(), ink))
            .on_click(cx.listener(move |app, _, window, cx| {
                app.open_page(pages::Place::Server(server, pages::Page::Events), window, cx);
            }));
        list.push(soon.into_any_element());
    }
    let groups = talks_beside(app, Some(server), Ink::behind(cx), cx);
    if !groups.is_empty() {
        list.push(group("Private groups", None, cx).into_any_element());
        list.extend(groups);
    }
    list
}

fn channel(app: &Earlybird, index: usize, line: Line, cx: &mut Context<Earlybird>) -> AnyElement {
    let Line { server, id, name, icon, new, tagged, thread } = line;
    let open = app.reading() == Some(id);
    let new = if open { 0 } else { new };
    let said = (new > 0).then(|| last_said(app, &server, &id)).flatten();
    let label = format!("{} {name}", if thread { "Thread" } else { "Channel" });
    let ink = Ink::behind(cx);
    row(("channel", index), open, if said.is_some() { 60. } else { 46. }, ink, cx)
        .aria_label(label)
        .test_support()
        .when(thread, |this| {
            let icon = Icon::new(IconName::CornerDownRight).size(px(16.)).text_color(ink.soft);
            this.pl(px(20.)).gap_2().child(icon)
        })
        .child(words(name, said, new > 0 || open, ink))
        .children(icon.map(|icon| Icon::new(icon).size(px(16.)).text_color(ink.soft)))
        .when(tagged && !open, |this| this.child(tag_badge(cx)))
        .when(new > 0, |this| this.child(count(new, cx)))
        .on_click(cx.listener(move |app, _, window, cx| app.open_channel(server, id, window, cx)))
        .into_any_element()
}

fn voice_channels(
    app: &Earlybird,
    server: ServerId,
    rooms: Vec<(EventId, String)>,
    cx: &mut Context<Earlybird>,
) -> Vec<AnyElement> {
    let (ink, gold) = (Ink::behind(cx), style(cx).talking);
    let joined = app.client.voice().map(|spot| (spot.server, spot.channel));
    let people = occupants(app, server, &rooms);
    let mut rows = Vec::new();
    let mut from = 0;
    for (n, ((id, name), people)) in rooms.into_iter().zip(people).enumerate() {
        let here = joined == Some((server, id));
        let label = format!("Voice channel {name}");
        let join = cx.listener(move |app: &mut Earlybird, _: &ClickEvent, window, cx| {
            app.join_voice(server, id, window, cx);
        });
        if people.is_empty() {
            let line = div().flex_1().min_w(px(24.)).h(px(2.)).rounded_full().bg(ink.words.opacity(0.4));
            let row = row(("voice", n), false, 44., ink, cx).aria_label(label).test_support();
            let name = div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(name);
            rows.push(row.child(name).child(line).on_click(join).into_any_element());
            continue;
        }
        let count = people.len();
        let line = in_a_line(&people);
        let act = act(app, n, &name, here, &people, cx);
        let hang =
            Wire { size: 42., step: 52., sag: 7., wide: 240., start: Some(0.), names: true, ink: ink.words, gold };
        let seats = people.into_iter().map(Seat::in_voice).collect();
        let wire = wire(app, hang, seats, from, cx);
        from += count;
        let top = div().h(px(52.)).flex().items_center().gap_2().child(words(name, Some(line), true, ink)).child(act);
        rows.push(
            div()
                .id(("voice", n))
                .aria_label(label)
                .test_support()
                .flex_none()
                .mx(px(EDGE))
                .mb_2()
                .px_3()
                .pb_1()
                .rounded(px(16.))
                .text_color(ink.words)
                .text_size(px(17.))
                .when(!here, |this| this.cursor_pointer().hover(move |s| s.bg(ink.over)).on_click(join))
                .child(top)
                .child(div().ml(px(-3.)).child(wire))
                .into_any_element(),
        );
    }
    rows
}

/// What is going on in a voice channel.
fn in_a_line(people: &[Person]) -> String {
    let mut showing = people.iter().filter(|person| person.sharing);
    match (showing.next(), showing.count()) {
        (Some(one), 0) => format!("{} is showing their screen", one.who.name),
        (Some(one), more) => format!("{} and {more} more show their screens", one.who.name),
        (None, _) if people.len() == 1 => "1 person".into(),
        (None, _) => format!("{} people", people.len()),
    }
}

/// The one thing to do with a voice channel now.
fn act(
    app: &Earlybird,
    n: usize,
    name: &str,
    here: bool,
    people: &[Person],
    cx: &mut Context<Earlybird>,
) -> AnyElement {
    let small = |button: Button| button.flex_none().px(px(15.));
    if !here {
        // All of it can be clicked. This says so.
        let p = palette(cx);
        return div()
            .flex_none()
            .h(px(44.))
            .px(px(18.))
            .flex()
            .items_center()
            .rounded(px(14.))
            .bg(p.accent)
            .text_color(p.on_accent)
            .text_size(px(15.5))
            .font_weight(FontWeight::SEMIBOLD)
            .child("Join")
            .into_any_element();
    }
    let watching = app.watching().map(|watching| (watching.from, watching.place));
    let me = app.client.node().me();
    let shown = people.iter().find(|person| person.sharing && person.who.key != me);
    let watched = watching.filter(|(from, _)| people.iter().any(|person| person.who.key == *from));
    match (watched, shown) {
        (Some((_, Place::Stage)), _) => small(button(("hide", n), Kind::Quiet, cx).label("Hide"))
            .accessibility_label("Hide the screen you watch")
            .on_click(cx.listener(|app, _, window, cx| {
                app.clear_stage();
                app.refresh(window, cx);
                app.focus_composer(window, cx);
            }))
            .into_any_element(),
        (Some(_), _) => small(button(("show", n), Kind::Main, cx).label("Show"))
            .accessibility_label("Show the screen you watch here")
            .on_click(cx.listener(|app, _, window, cx| app.show_stage(window, cx)))
            .into_any_element(),
        (None, Some(person)) => {
            let key = person.who.key;
            small(button(("watch", n), Kind::Main, cx).label("Watch"))
                .accessibility_label(format!("Watch {}'s screen", person.who.name))
                .on_click(cx.listener(move |app, _, window, cx| app.watch_screen(key, window, cx)))
                .into_any_element()
        }
        (None, None) => small(button(("leave", n), Kind::Quiet, cx).label("Leave"))
            .accessibility_label(format!("Leave {name}"))
            .on_click(cx.listener(|app, _, window, cx| app.leave_voice(window, cx)))
            .into_any_element(),
    }
}

/// The people we write to, our notes, and the way to our friends.
fn conversations(app: &Earlybird, cx: &mut Context<Earlybird>) -> Vec<AnyElement> {
    let new = tool("new-message", IconName::Plus, "New message")
        .small()
        .on_click(cx.listener(|app, _, window, cx| talks::pick(app, None, window, cx)));
    let ink = Ink::behind(cx);
    let mut list = vec![group("Messages", Some(new), cx).into_any_element(), friends_row(app, ink, cx)];
    list.extend(talks_beside(app, None, ink, cx));
    list.push(notes_row(app, ink, cx));
    list
}

/// A round picture that is no face.
fn round(icon: IconName, size: f32, ink: Ink) -> Div {
    div()
        .flex_none()
        .size(px(size))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(ink.over)
        .child(Icon::new(icon).size(px(size * 0.45)).text_color(ink.words))
}

pub fn friends_row(app: &Earlybird, ink: Ink, cx: &mut Context<Earlybird>) -> AnyElement {
    let waiting = friends::waiting(&app.client.node());
    let open = app.server.is_none() && app.friends.open && !app.on_stage();
    row("friends", open, 60., ink, cx)
        .aria_label("Friends")
        .test_support()
        .child(round(IconName::Users, 40., ink))
        .child(words("Your friends", None, open || waiting > 0, ink))
        .when(waiting > 0, |this| this.child(count(waiting, cx)))
        .on_click(cx.listener(move |app, _, window, cx| friends::go(app, window, cx)))
        .into_any_element()
}

pub fn notes_row(app: &Earlybird, ink: Ink, cx: &mut Context<Earlybird>) -> AnyElement {
    let (me, open) = {
        let node = app.client.node();
        (node.me(), app.server.is_some_and(|id| talks::is_notes(&node, &id)))
    };
    row("notes", open && app.reading().is_some(), 60., ink, cx)
        .aria_label("Notes to self")
        .test_support()
        .child(round(IconName::Pencil, 40., ink))
        .child(words("Notes to self", None, open, ink))
        .on_click(cx.listener(move |app, _, window, cx| app.message(me, window, cx)))
        .into_any_element()
}

/// Conversations, those of a server or our own.
pub fn talks_beside(
    app: &Earlybird,
    beside: Option<ServerId>,
    ink: Ink,
    cx: &mut Context<Earlybird>,
) -> Vec<AnyElement> {
    let talks = talks::lines(app, beside);
    talks
        .into_iter()
        .enumerate()
        .map(|(n, talk)| {
            let id = talk.id;
            let open = app.server == Some(id) && app.reading().is_some();
            let picture = match &talk.with {
                Some(who) => person(app, who, 40., cx),
                None if talk.people == 1 => round(IconName::Pencil, 40., ink),
                None => round(IconName::Users, 40., ink),
            };
            let said = last_said(app, &id, &id);
            row(("talk", n), open, 60., ink, cx)
                .aria_label(format!("Conversation {}", talk.name))
                .test_support()
                .child(picture)
                .child(words(talk.name, said, open || talk.new > 0, ink))
                .when(talk.tagged, |this| this.child(tag_badge(cx)))
                .when(talk.new > 0, |this| this.child(count(talk.new, cx)))
                .on_click(cx.listener(move |app, _, window, cx| app.select_server(id, window, cx)))
                .into_any_element()
        })
        .collect()
}

/// Someone's face. Of those who are away there is only an outline.
pub fn person(app: &Earlybird, who: &Who, size: f32, cx: &mut Context<Earlybird>) -> Div {
    let here = app.client.is_online(&who.key) || who.key == app.client.node().me();
    if !here {
        return profile::outline(app, who, size, cx);
    }
    face(app, who, size, app.pointed == Some(Pointed::Member(who.key)), cx)
}

/// Who we are, our microphone, and the way to the settings.
fn corner(app: &Earlybird, cx: &mut Context<Earlybird>) -> impl IntoElement + use<> {
    let ink = Ink::behind(cx);
    let me = Who::me(&app.client.node());
    let key = me.key;
    let doing = app.client.status_of(&key).line().unwrap_or_else(|| "Set a status".into());
    let photo = face(app, &me, 40., app.pointed == Some(Pointed::Me), cx);
    let who = div()
        .id("me")
        .aria_label("Your profile")
        .test_support()
        .flex_1()
        .min_w_0()
        .p(px(2.))
        .flex()
        .items_center()
        .gap(px(10.))
        .rounded(px(16.))
        .cursor_pointer()
        .hover(move |s| s.bg(ink.over))
        .on_hover(cx.listener(|app, over, _, cx| app.point(Pointed::Me, *over, cx)))
        .on_click(cx.listener(move |app, _, window, cx| profile::show(app, key, app.server, window, cx)))
        .child(photo)
        .child(words(me.name, Some(doing), true, ink).text_size(px(15.)));
    div()
        .flex_none()
        .ml(px(EDGE))
        .mr(px(EDGE))
        .p(px(6.))
        .flex()
        .items_center()
        .gap(px(2.))
        .rounded(px(20.))
        .bg(ink.over)
        .text_color(ink.words)
        .child(who)
        .child(voice::microphone(app, cx).h(px(44.)).w(px(40.)))
        // Without a call there is nothing to hear, so this only shows to be undone.
        .children(app.deafened.then(|| voice::headphones(app, cx).h(px(44.)).w(px(40.))))
        .child(gear(cx))
}

/// The way to the settings.
pub fn gear(cx: &mut Context<Earlybird>) -> Button {
    tool("settings", IconName::SlidersHorizontal, "Settings (Ctrl+,)")
        .h(px(44.))
        .w(px(40.))
        .on_click(cx.listener(|app, _, window, cx| app.open_page(pages::Place::App(Section::You), window, cx)))
}
