//! The left side in Skies: voice channels with the faces of whoever is in them, the channels to write in, and our own
//! corner. For our own places, the people we write to. Each of these is a bubble of its own, clear of all others.

use earlybird_core::{EventId, Key, Power, ServerId};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::wire::{Seat, faces, named};
use super::{Ink, below, count};
use crate::app::{Earlybird, tagged};
use crate::binds::{Does, hint};
use crate::design::style;
use crate::ease::Reachable;
use crate::model::{self, Who};
use crate::profile::{self, Pointed, face_and_sign};
use crate::settings::Section;
use crate::sidebar::{QUIET, tag_badge, tool};
use crate::theme::palette;
use crate::voice::{Person, occupants};
use crate::{birds, channels, events, friends, hush, menus, pages, roles, talks, voice};

/// How wide it is, up to where the conversation begins, and how much of that stays free on both sides.
pub const WIDE: f32 = 284.;
const EDGE: f32 = 16.;
/// How round a bubble is, and how far it is to the one below it.
const ROUND: f32 = 23.;
const GAP: f32 = 7.;
/// The faces of those in a voice channel.
const FACE: f32 = 36.;

pub fn left(app: &mut Earlybird, cx: &mut Context<Earlybird>) -> AnyElement {
    let server = app.beside().filter(|_| app.pages.is_none());
    let list = match (pages::list(app), app.beside()) {
        (Some((back, lines)), _) => all_pages(back, lines, cx),
        (None, Some(server)) => places(app, server, cx),
        (None, None) => conversations(app, cx),
    };
    let list = div().id("channels").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().pb_3().children(list);
    let list = match server {
        Some(server) => menus::beside_channels(list, server, cx).into_any_element(),
        None => list.into_any_element(),
    };
    let corner = corner(app, cx);
    div().w(px(WIDE)).h_full().flex().flex_col().child(list).child(corner).into_any_element()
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

/// One line in the list. The one that is open looks like the conversation beside it.
fn row(id: impl Into<ElementId>, open: bool, high: f32, ink: Ink, cx: &App) -> Stateful<Div> {
    bubble(id, open, ink, cx).h(px(high)).pl(px(16.)).pr(px(14.)).flex().items_center().gap_3()
}

fn bubble(id: impl Into<ElementId>, open: bool, ink: Ink, cx: &App) -> Stateful<Div> {
    let style = style(cx);
    let bubble = div()
        .id(id)
        .flex_none()
        .mx(px(EDGE))
        .mb(px(GAP))
        .rounded(px(ROUND))
        .cursor_pointer()
        .reachable(cx)
        .text_size(px(style.text))
        .text_color(ink.words);
    if open {
        bubble.bg(ink.open).font_weight(FontWeight::SEMIBOLD)
    } else {
        bubble.bg(ink.row).hover(move |s| s.bg(ink.row_pointed))
    }
}

/// The way back, and every page there is beside the one that is open.
fn all_pages(back: String, lines: Vec<pages::Line>, cx: &mut Context<Earlybird>) -> Vec<AnyElement> {
    let ink = Ink::behind(cx);
    let label = format!("Back to {back}");
    let back = row("back-to", false, 44., ink, cx)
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
        // All of them fit into a window as large as it is at first.
        row(("page", n), line.open, 44., ink, cx)
            .mb(px(5.))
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
pub fn last_said(app: &Earlybird, server: &ServerId, channel: &EventId) -> Option<String> {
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
    quiet: bool,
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
        new: hush::news(&node, &server, &c.id),
        tagged: tagged(&node, &server, &c.id),
        quiet: hush::is_quiet(&node, &server, &c.id),
        thread: c.from.is_some(),
    });
    let private = talks::channels_beside(&node, &server, app.sight).into_iter().map(|id| Line {
        server: id,
        id,
        name: talks::title(&node, &id),
        icon: Some(IconName::Lock),
        new: hush::news(&node, &id, &id),
        tagged: tagged(&node, &id, &id),
        quiet: hush::is_quiet(&node, &id, &id),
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
    let Line { server, id, name, icon, new, tagged, quiet, thread } = line;
    let open = app.reading() == Some(id);
    let new = if open { 0 } else { new };
    let said = (new > 0).then(|| last_said(app, &server, &id)).flatten();
    let label = format!("{} {name}", if thread { "Thread" } else { "Channel" });
    let ink = Ink::behind(cx);
    let line = row(("channel", index), open, if said.is_some() { 60. } else { 46. }, ink, cx)
        .aria_label(label)
        .test_support()
        .when(thread, |this| {
            let icon = Icon::new(IconName::CornerDownRight).size(px(16.)).text_color(ink.soft);
            this.ml(px(EDGE + 16.)).pl(px(14.)).gap_2().child(icon)
        })
        .child(words(name, said, new > 0 || open, ink))
        .children(icon.map(|icon| Icon::new(icon).size(px(16.)).text_color(ink.soft)))
        .when(quiet && !open, |this| this.opacity(QUIET).hover(|s| s.opacity(1.)))
        .when(tagged && !open, |this| this.child(tag_badge(cx)))
        .when(new > 0, |this| this.child(count(new, cx)))
        .on_click(cx.listener(move |app, _, window, cx| app.open_channel(server, id, window, cx)));
    menus::on_channel(line, server, id, cx).into_any_element()
}

/// The voice channels. A click joins, and opens the page of the one we are in.
fn voice_channels(
    app: &Earlybird,
    server: ServerId,
    rooms: Vec<(EventId, String)>,
    cx: &mut Context<Earlybird>,
) -> Vec<AnyElement> {
    let ink = Ink::behind(cx);
    let me = app.client.node().me();
    let joined = app.client.voice().map(|spot| (spot.server, spot.channel));
    let people = occupants(app, server, &rooms);
    let mut rows = Vec::new();
    let mut from = 0;
    for (n, ((id, name), people)) in rooms.into_iter().zip(people).enumerate() {
        let here = joined == Some((server, id));
        let open = here && app.at_lounge();
        let label = format!("Voice channel {name}");
        let join = cx.listener(move |app: &mut Earlybird, _: &ClickEvent, window, cx| {
            app.join_voice(server, id, window, cx);
        });
        let sign = |icon: IconName| Icon::new(icon).size(px(17.)).text_color(ink.soft).into_any_element();
        if people.is_empty() {
            let row = row(("voice", n), open, 46., ink, cx).aria_label(label).test_support();
            let row = row.child(words(name, None, false, ink)).child(sign(IconName::Volume2)).on_click(join);
            rows.push(menus::on_room(row, server, id, cx).into_any_element());
            continue;
        }
        let count = people.len();
        let line = in_a_line(&people, me);
        // All of it can be clicked. This says so.
        let aside = if here { sign(IconName::Volume2) } else { join_sign(cx) };
        let seats = people.into_iter().map(Seat::in_voice).collect();
        let faces = faces(app, FACE, WIDE - 2. * EDGE - 28., ink.words, seats, from, cx);
        from += count;
        let top = div().h(px(40.)).flex().items_center().gap_2().child(words(name, Some(line), true, ink)).child(aside);
        let row = bubble(("voice", n), open, ink, cx)
            .aria_label(label)
            .test_support()
            .pl(px(16.))
            .pr(px(12.))
            .pt(px(10.))
            .pb(px(13.))
            .flex()
            .flex_col()
            .gap(px(9.))
            .on_click(join)
            .child(top)
            .child(faces);
        rows.push(menus::on_room(row, server, id, cx).into_any_element());
    }
    rows
}

/// Says that a click joins.
fn join_sign(cx: &App) -> AnyElement {
    let p = palette(cx);
    div()
        .flex_none()
        .h(px(34.))
        .px(px(15.))
        .flex()
        .items_center()
        .rounded(px(13.))
        .bg(p.accent)
        .text_color(p.on_accent)
        .text_size(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        .child("Join")
        .into_any_element()
}

/// What is going on in a voice channel, for the one with the key `me`.
pub fn in_a_line(people: &[Person], me: Key) -> String {
    let mut showing = people.iter().filter(|person| person.sharing && person.who.key != me);
    match (showing.next(), showing.count()) {
        (Some(one), 0) => format!("{} is showing their screen", one.who.name),
        (Some(one), more) => format!("{} and {more} more show their screens", one.who.name),
        (None, _) if people.len() == 1 && people[0].who.key == me => "Only you so far".into(),
        (None, _) => {
            let name = |one: &Person| if one.who.key == me { "You".into() } else { one.who.name.clone() };
            named(&people.iter().map(name).collect::<Vec<_>>())
        }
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
    let open = app.server.is_none() && app.friends.open && !app.at_lounge();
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
            let row = row(("talk", n), open, 60., ink, cx)
                .aria_label(format!("Conversation {}", talk.name))
                .test_support()
                .child(picture)
                .child(words(talk.name, said, open || talk.new > 0, ink))
                .when(talk.quiet && !open, |this| this.opacity(QUIET).hover(|s| s.opacity(1.)))
                .when(talk.tagged, |this| this.child(tag_badge(cx)))
                .when(talk.new > 0, |this| this.child(count(talk.new, cx)))
                .on_click(cx.listener(move |app, _, window, cx| app.select_server(id, window, cx)));
            menus::on_channel(row, id, id, cx).into_any_element()
        })
        .collect()
}

/// Someone's face, and whether they can be reached.
pub fn person(app: &Earlybird, who: &Who, size: f32, cx: &mut Context<Earlybird>) -> Div {
    let pointed = app.pointed == Some(Pointed::Member(who.key));
    face_and_sign(app, who, size, pointed, birds::around_sign(cx), cx)
}

/// Who we are, our microphone, and the way to the settings.
fn corner(app: &Earlybird, cx: &mut Context<Earlybird>) -> impl IntoElement + use<> {
    let ink = Ink::behind(cx);
    let me = Who::me(&app.client.node());
    let key = me.key;
    let doing = app.doing(&key).unwrap_or_else(|| "Set a status".into());
    let photo = face_and_sign(app, &me, 44., app.pointed == Some(Pointed::Me), birds::around_sign(cx), cx);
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
        .reachable(cx)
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
        .bg(style(cx).sheet)
        .text_color(ink.words)
        .child(who)
        // During a call, these are where the rest of it is.
        .when(app.call.is_none(), |this| {
            this.child(voice::microphone(app, cx).h(px(44.)).w(px(40.)))
                // Without a call there is nothing to hear, so this only shows to be undone.
                .children(app.deafened.then(|| voice::headphones(app, cx).h(px(44.)).w(px(40.))))
        })
        .child(gear(cx))
}

/// The way to the settings.
pub fn gear(cx: &mut Context<Earlybird>) -> Button {
    tool("settings", IconName::SlidersHorizontal, hint("Settings", Does::Settings, cx))
        .h(px(44.))
        .w(px(40.))
        .on_click(cx.listener(|app, _, window, cx| app.open_page(pages::Place::App(Section::You), window, cx)))
}
