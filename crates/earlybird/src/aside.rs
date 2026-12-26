//! Private messages at the right edge of the window, beside whatever is open: who there is to write to, or one
//! conversation. It takes some of the room there is, and all the rest moves together to make way. One conversation is an
//! `Earlybird` of its own, as in a window of its own, so what is written there stays there.

use std::time::{Duration, Instant};

use earlybird_core::{EventId, Key, Node, ServerId, TalkId};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::binds::{Does, hint};
use crate::design::{Design, is_skies, style};
use crate::ease::Reachable;
use crate::format::{hex, unhex};
use crate::model::Who;
use crate::popout::Main;
use crate::profile::{self, face_and_sign};
use crate::sidebar::{COLUMN, QUIET, count_badge, tag_badge, tool};
use crate::simple::line::{self, Shape};
use crate::skies::frame::{EDGE, PEOPLE, ROUND};
use crate::skies::moves::slowing;
use crate::skies::side;
use crate::theme::{Palette, coloured, palette, within};
use crate::{birds, chat, files, friends, hush, menus, talks};

/// The settings with whether it is out, and which conversation is open there.
const OUT: &str = "aside/out";
const TALK: &str = "aside/talk";

/// How long it takes to come or go.
const MOVES: Duration = Duration::from_millis(240);
/// How wide it is: this part of the window, within these.
const PART: f32 = 0.27;
const NARROW: f32 = 290.;
const WIDE: f32 = 350.;
/// How much of a conversation has to be left beside it. With less, it lies over the edge of that.
const LEFT: f32 = 270.;
/// The same for one with a list of people on its other side.
const LEFT_BESIDE_PEOPLE: f32 = 340.;
const FACE: f32 = 40.;

/// The conversation that is open there.
pub struct Talk {
    pub id: TalkId,
    pub app: Entity<Earlybird>,
}

#[derive(Default)]
pub struct Aside {
    out: bool,
    /// When it began to move. The number tells one movement from another.
    moved: Option<(usize, Instant)>,
    count: usize,
    /// Whether what the window shows is private itself. As of the last look at what there is.
    in_private: bool,
    pub talk: Option<Talk>,
}

impl Aside {
    pub fn kept(node: &Node) -> Self {
        Self { out: node.setting(OUT).as_deref() == Some("on"), ..Self::default() }
    }

    /// Which movement it is in the middle of.
    fn moving(&self) -> Option<usize> {
        self.moved.filter(|(_, since)| since.elapsed() < MOVES * 2).map(|(number, _)| number)
    }
}

/// How much is new in private, wherever that is listed.
pub fn unread(node: &Node) -> usize {
    node.talks().iter().filter(|id| is_private(node, id)).map(|id| hush::news(node, id, id)).sum()
}

/// Whether this is a conversation that is listed there, and no server or part of one.
pub fn is_private(node: &Node, id: &TalkId) -> bool {
    node.talk(id).is_some_and(|talk| !talk.is_channel())
}

impl Earlybird {
    /// Whether this is the conversation in there.
    pub fn is_aside(&self) -> bool {
        self.main.as_ref().is_some_and(Main::is_aside)
    }

    /// Whether there is a place for it. At home and in private, the conversations are listed anyway.
    pub fn may_have_aside(&self) -> bool {
        let at_home = match self.design {
            Design::Skies => self.at_panels(),
            Design::Simple => self.server.is_none() && self.pages.is_none() && !self.on_stage(),
        };
        self.main.is_none() && !at_home && !self.aside.in_private && !self.stage_is_full()
    }

    pub fn aside_shown(&self) -> bool {
        self.aside.out && self.may_have_aside()
    }

    /// The conversation there, if it is on screen.
    pub fn read_aside(&self) -> Option<(ServerId, EventId)> {
        let shown = self.aside_shown() && !self.hidden;
        self.aside.talk.as_ref().filter(|_| shown).map(|talk| (talk.id, talk.id))
    }

    /// Whether it is on screen, with all the conversations.
    pub fn lists_aside(&self) -> bool {
        self.aside_shown() && !self.hidden && self.aside.talk.is_none()
    }

    /// How much of the window it takes, with what is between it and the rest.
    fn aside_takes(&self) -> f32 {
        let edge = if self.design == Design::Skies { EDGE } else { 2. };
        (self.room.width.as_f32() * PART).clamp(NARROW, WIDE).round() + edge
    }

    /// Whether there is so little room that it lies over the edge of the rest, as with everything twice as large.
    fn aside_over(&self) -> bool {
        self.room.width.as_f32() - self.aside_takes() - self.list_takes() < LEFT
    }

    /// The same for the list on the left.
    fn list_takes(&self) -> f32 {
        match self.design {
            Design::Skies => side::WIDE + EDGE,
            Design::Simple if self.list_stays() => crate::simple::places::WIDE,
            Design::Simple => 0.,
        }
    }

    /// How wide the window is for all the rest.
    pub fn wide(&self) -> f32 {
        let taken = if self.aside_shown() && !self.aside_over() { self.aside_takes() } else { 0. };
        self.room.width.as_f32() - taken
    }

    /// Whether the people on a server have a place of their own beside the conversation. Skies only.
    pub fn people_fit(&self) -> bool {
        let left = self.wide() - side::WIDE - EDGE - PEOPLE;
        self.is_roomy() || self.aside_shown() && self.is_wide() && left >= LEFT_BESIDE_PEOPLE
    }

    /// The same in Simple: whether they make way for private messages, as there is no room for both.
    pub fn people_give_way(&self) -> bool {
        self.design == Design::Simple && self.aside_shown() && self.wide() - self.list_takes() - COLUMN < LEFT
    }

    /// Has it come, or go.
    pub fn toggle_aside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.in_main(cx, |app, window, cx| app.toggle_aside(window, cx)) || !self.may_have_aside() {
            return;
        }
        self.slide_aside(!self.aside.out, window, cx);
        if !self.aside.out {
            self.focus_composer(window, cx);
        } else if let Some(talk) = &self.aside.talk {
            focus_later(&talk.app, window, cx);
        }
    }

    fn slide_aside(&mut self, out: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.move_aside(out, cx);
        self.refresh(window, cx);
    }

    pub fn move_aside(&mut self, out: bool, cx: &mut Context<Self>) {
        if self.aside.out != out {
            self.aside.out = out;
            self.aside.count += 1;
            self.aside.moved = Some((self.aside.count, Instant::now()));
            let _ = self.client.node().set_setting(OUT, if out { "on" } else { "off" });
            // What it held is let go of once it is out of sight.
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(MOVES * 2).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
    }

    /// Opens a conversation there, unless it is on screen already.
    pub fn open_aside(&mut self, id: TalkId, window: &mut Window, cx: &mut Context<Self>) {
        if self.in_main(cx, move |app, window, cx| app.open_aside(id, window, cx)) {
            return;
        }
        if !self.may_have_aside() || self.is_open_here(&id) && self.reading().is_some() {
            return self.open_channel(id, id, window, cx);
        }
        if self.aside.talk.as_ref().is_none_or(|talk| talk.id != id) {
            self.close_talk(cx);
            self.add_talk(id, window, cx);
        }
        self.slide_aside(true, window, cx);
        if let Some(talk) = &self.aside.talk {
            focus_later(&talk.app, window, cx);
        }
    }

    /// The same with someone, whether we have written to them before or not.
    fn message_aside(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        match self.client.arrange(|node| node.open_talk(key)) {
            Ok(talk) => self.open_aside(talk, window, cx),
            Err(error) => {
                self.report(Err(error), window, cx);
            }
        }
    }

    /// Writes to somebody without leaving the server that is open. Without one, their conversation is what opens.
    pub fn message_from_here(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_aside() || self.beside().is_some() && self.may_have_aside() {
            self.message_aside(key, window, cx);
        } else {
            self.message(key, window, cx);
        }
    }

    /// Whether a conversation is what is open, or one of those beside that.
    fn is_open_here(&self, id: &TalkId) -> bool {
        let beside = self.is_side_by_side() && self.simple.columns.iter().any(|column| column.place.0 == *id);
        self.server == Some(*id) || beside
    }

    fn add_talk(&mut self, id: TalkId, window: &mut Window, cx: &mut Context<Self>) {
        let main = Main::aside(cx.weak_entity(), window.window_handle());
        let (client, data_dir, reach) = (self.client.clone(), self.data_dir.clone(), self.reach);
        let app = cx.new(|cx| Self::beside_main(client, data_dir, reach, main, (id, id), window, cx));
        self.aside.talk = Some(Talk { id, app });
        self.note_talk();
    }

    /// Goes from a conversation back to who there is to write to.
    fn close_talk(&mut self, cx: &mut Context<Self>) {
        if let Some(talk) = self.aside.talk.take() {
            talk.app.update(cx, |app, cx| app.keep_half_written(cx));
            self.note_talk();
        }
    }

    fn note_talk(&self) {
        let id = self.aside.talk.as_ref().map_or_else(String::new, |talk| hex(&talk.id));
        let _ = self.client.node().set_setting(TALK, &id);
    }

    /// Lets go of a conversation that is gone, or that is open beside this now.
    pub fn keep_aside(&mut self, cx: &mut Context<Self>) {
        self.aside.in_private = self.server.is_some() && self.beside().is_none();
        let Some(id) = self.aside.talk.as_ref().map(|talk| talk.id) else { return };
        if !crate::popout::is_there(&self.client.node(), &(id, id)) {
            self.aside.talk = None;
            return self.note_talk();
        }
        if self.is_open_here(&id) {
            return self.close_talk(cx);
        }
        let shown = self.aside_shown();
        if let Some(talk) = &self.aside.talk {
            talk.app.update(cx, |app, _| app.hidden = !shown);
        }
    }

    /// Opens what was open there when Earlybird was closed.
    pub fn restore_aside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let kept = self.client.node().setting(TALK).and_then(|id| unhex(&id));
        let there = kept.filter(|id| crate::popout::is_there(&self.client.node(), &(*id, *id)));
        if let Some(id) = there.filter(|id| !self.is_open_here(id)) {
            self.add_talk(id, window, cx);
            self.keep_aside(cx);
        }
    }

    /// The conversation itself, in there.
    pub fn as_aside(&self, id: TalkId, cx: &mut Context<Self>) -> AnyElement {
        let (page, bar) = (self.page_colours(&id, cx), self.bar_colours(&id, cx));
        let whole = within(page, || conversation(self, id, bar, cx));
        div().size_full().flex().child(coloured(page, whole)).into_any_element()
    }
}

/// Takes the keyboard there. Not now: this may come from something in it, and it may only be drawn with the next picture.
fn focus_later(app: &Entity<Earlybird>, window: &mut Window, cx: &mut App) {
    let app = app.clone();
    window.defer(cx, move |window, cx| app.update(cx, |app, cx| app.focus_composer(window, cx)));
}

/// What has it come, with how much is new there.
pub fn new_on(button: impl IntoElement, app: &Earlybird, cx: &App) -> Div {
    let new = if app.aside_shown() { 0 } else { unread(&app.client.node()) };
    let badge = (new > 0).then(|| div().absolute().top(px(-4.)).right(px(-4.)).child(count_badge(new, cx)));
    div().relative().flex_none().child(button).children(badge)
}

/// What is said about it, for the button.
pub fn tip(app: &Earlybird, cx: &App) -> SharedString {
    if app.aside_shown() {
        return hint("Close private messages", Does::Aside, cx);
    }
    // For those who only hear what the button is called.
    match unread(&app.client.node()) {
        0 => hint("Private messages", Does::Aside, cx),
        new => hint(&format!("Private messages, {new} new"), Does::Aside, cx),
    }
}

/// Puts it beside what else is in the window.
pub fn beside(app: &Earlybird, rest: Div, cx: &mut Context<Earlybird>) -> Div {
    let whole = div().relative().flex_1().min_h_0().w_full().flex().child(rest.h_full().min_w_0());
    let (shown, moving) = (app.aside_shown(), app.aside.moving().filter(|_| app.may_have_aside()));
    if !shown && moving.is_none() {
        return whole;
    }
    let skies = is_skies(cx);
    let (takes, over) = (app.aside_takes(), app.aside_over());
    let edge = if skies { EDGE } else { 0. };
    let content = match &app.aside.talk {
        Some(talk) => talk.app.clone().into_any_element(),
        None => {
            let colours = app.home_colours(cx);
            coloured(colours, app.parts.aside()).into_any_element()
        }
    };
    let sheet = div()
        .id("aside")
        .aria_label("Private messages")
        .test_support()
        .track_focus(&app.regions.aside)
        .occlude()
        .size_full()
        .overflow_hidden()
        .when(skies, |this| this.rounded(px(ROUND)).bg(style(cx).sheet))
        .when(over, |this| this.shadow_lg().bg(palette(cx).panel))
        .child(content);
    // It keeps its width, so that nothing in it moves about while it comes out from behind the edge.
    let inside = div().absolute().left_0().top_0().bottom_0().w(px(takes)).pr(px(edge)).pb(px(edge));
    let inside = inside.when(!skies, |this| this.pl(px(2.))).child(sheet);
    let out = div().flex_none().h_full().overflow_hidden().child(inside);
    let out = if over { out.absolute().right_0().top_0().bottom_0() } else { out.relative() };
    let out = match moving {
        Some(number) => {
            let slide = move |this: Div, done: f32| {
                let done = slowing(done);
                this.w(px(takes * if shown { done } else { 1. - done }))
            };
            out.with_animation(("aside", number), Animation::new(MOVES), slide).into_any_element()
        }
        None => out.w(px(takes)).into_any_element(),
    };
    whole.child(out)
}

fn top(cx: &App) -> Div {
    let high = if is_skies(cx) { 66. } else { 58. };
    div().flex_none().h(px(high)).pl(px(12.)).pr(px(10.)).flex().items_center().gap(px(6.))
}

fn close(cx: &mut Context<Earlybird>) -> impl IntoElement + use<> {
    tool("close-aside", IconName::X, "Close private messages")
        .text_color(palette(cx).secondary)
        .on_click(cx.listener(|app, _, window, cx| app.toggle_aside(window, cx)))
}

/// Who it is with, and whether they are here.
fn named(app: &Earlybird, id: &TalkId) -> (String, Option<Who>, String) {
    let (title, with, me, people) = {
        let node = app.client.node();
        let people = node.talk(id).map(|talk| talk.people().clone()).unwrap_or_default();
        (talks::title(&node, id), talks::other(&node, id), node.me(), people)
    };
    let here = people.iter().filter(|key| **key == me || app.client.is_online(key)).count();
    let about = match &with {
        Some(who) if app.client.is_online(&who.key) => app.doing(&who.key).unwrap_or_else(|| "Here now".into()),
        Some(_) => "Not here now".into(),
        None if people.len() < 2 => "Only you can read this".into(),
        None => format!("{} people, {here} here", people.len()),
    };
    (title, with, about)
}

fn conversation(
    app: &Earlybird,
    id: TalkId,
    bar: Option<Palette>,
    cx: &mut Context<Earlybird>,
) -> impl IntoElement + use<> {
    let p = palette(cx);
    let (name, with, about) = named(app, &id);
    let picture = picture(app, with.as_ref(), 36., cx);
    let key = with.map(|who| who.key);
    let words = div()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .truncate()
                .text_size(px(16.))
                .line_height(px(21.))
                .font_weight(FontWeight::BOLD)
                .text_color(p.bright)
                .child(name.clone()),
        )
        .child(div().truncate().text_size(px(13.)).line_height(px(17.)).text_color(p.secondary).child(about));
    let who = div()
        .id("aside-name")
        .aria_label(format!("Private with {name}"))
        .test_support()
        .flex_1()
        .min_w_0()
        .py_1()
        .px(px(6.))
        .flex()
        .items_center()
        .gap(px(10.))
        .rounded(px(14.))
        .child(picture)
        .child(words)
        .when_some(key, |this, key| {
            this.cursor_pointer()
                .hover(|s| s.bg(p.hover))
                .on_click(cx.listener(move |app, _, window, cx| profile::show(app, key, None, window, cx)))
        });
    let back = tool("aside-back", IconName::ArrowLeft, "All private messages").text_color(p.secondary).on_click(
        cx.listener(|app, _, _, cx| {
            app.tell_main(cx, |app, window, cx| {
                app.close_talk(cx);
                app.refresh(window, cx);
                window.focus(&app.regions.aside, cx);
            });
        }),
    );
    let whole = tool("aside-whole", IconName::Maximize2, "Open it in the whole window")
        .text_color(p.secondary)
        .on_click(cx.listener(move |app, _, window, cx| app.open_channel(id, id, window, cx)));
    let head = top(cx).child(back).child(menus::on_channel(who, id, id, cx)).child(whole).child(close(cx));
    let foot = if is_skies(cx) {
        match chat::unwritable(app, id, cx) {
            Some(why) => why,
            None => chat::composer(app, cx).into_any_element(),
        }
    } else {
        line::foot(app, id, Shape::Column, bar, cx).into_any_element()
    };
    div()
        .relative()
        .size_full()
        .flex()
        .flex_col()
        .when(!is_skies(cx), |this| this.bg(p.bg))
        .text_color(p.text)
        .child(head)
        .child(div().flex_1().min_h_0().child(app.parts.messages()))
        .child(foot)
        .child(chat::drop_here(cx))
        .id("private")
        .on_drop(cx.listener(|app, dropped: &ExternalPaths, window, cx| {
            files::offer(app, dropped.paths().to_vec(), window, cx);
        }))
}

fn picture(app: &Earlybird, with: Option<&Who>, size: f32, cx: &mut Context<Earlybird>) -> Div {
    let p = palette(cx);
    let behind = if is_skies(cx) { birds::around_sign(cx) } else { p.bg };
    match with {
        Some(who) => face_and_sign(app, who, size, false, behind, cx),
        None => {
            let round = div().flex_none().size(px(size)).rounded_full().flex().items_center().justify_center();
            round.bg(p.hover).child(Icon::new(IconName::Users).size(px(size * 0.45)).text_color(p.bright))
        }
    }
}

/// One of those there are to write to, in a bubble of its own.
fn row(id: impl Into<ElementId>, cx: &App) -> Stateful<Div> {
    let p = palette(cx);
    div()
        .id(id)
        .flex_none()
        .h(px(60.))
        .px(px(12.))
        .flex()
        .items_center()
        .gap(px(12.))
        .rounded(px(if is_skies(cx) { 18. } else { 14. }))
        .bg(p.surface)
        .cursor_pointer()
        .reachable(cx)
        .hover(|s| s.bg(p.hover))
}

fn words(name: SharedString, below: String, strong: bool, cx: &App) -> Div {
    let p = palette(cx);
    let weight = if strong { FontWeight::BOLD } else { FontWeight::MEDIUM };
    let name =
        div().truncate().text_size(px(15.)).line_height(px(20.)).font_weight(weight).text_color(p.bright).child(name);
    let below = div().truncate().text_size(px(13.)).line_height(px(18.)).text_color(p.secondary).child(below);
    div().flex_1().min_w_0().child(name).child(below)
}

/// Everyone there is to write to: those we have written with, the latest first, and then the rest of our friends.
pub fn list(app: &mut Earlybird, cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    let title = div()
        .flex_1()
        .min_w_0()
        .pl(px(8.))
        .truncate()
        .text_size(px(if is_skies(cx) { 21. } else { 19. }))
        .font_weight(FontWeight::BOLD)
        .text_color(p.bright)
        .child("Private");
    let new = tool("aside-new", IconName::Plus, "New message")
        .text_color(p.secondary)
        .on_click(cx.listener(|app, _, window, cx| talks::pick(app, None, window, cx)));

    let lines = talks::all(app);
    let written: Vec<Key> = lines.iter().filter_map(|line| Some(line.with.as_ref()?.key)).collect();
    let mut rows: Vec<AnyElement> = Vec::new();
    for (n, line) in lines.into_iter().enumerate() {
        let id = line.id;
        let picture = picture(app, line.with.as_ref(), FACE, cx);
        let said = side::last_said(app, &id, &id).unwrap_or_else(|| "Nothing said yet".into());
        let row = row(("aside-talk", n), cx)
            .aria_label(format!("Private with {}", line.name))
            .test_support()
            .when(line.quiet, |this| this.opacity(QUIET).hover(|s| s.opacity(1.)))
            .child(picture)
            .child(words(line.name.into(), said, line.new > 0, cx))
            .when(line.tagged, |this| this.child(tag_badge(cx)))
            .when(line.new > 0, |this| this.child(count_badge(line.new, cx)))
            .on_click(cx.listener(move |app, _, window, cx| app.open_aside(id, window, cx)));
        rows.push(menus::on_channel(row, id, id, cx).into_any_element());
    }
    let others: Vec<_> = app.client.node().friends().filter(|one| one.is_friend()).cloned().collect();
    let mut others = friends::sorted(&app.client.node(), others);
    others.retain(|(who, _)| !written.contains(&who.key));
    others.sort_by_key(|(who, _)| !app.client.is_online(&who.key));
    if !rows.is_empty() && !others.is_empty() {
        rows.push(div().flex_none().pt_3().pl_2().child(profile::small_heading("FRIENDS", cx)).into_any_element());
    }
    for (n, (who, _)) in others.into_iter().enumerate() {
        let key = who.key;
        let here = app.client.is_online(&key);
        let about = if here { app.doing(&key).unwrap_or_else(|| "Here now".into()) } else { "Not here now".into() };
        let picture = picture(app, Some(&who), FACE, cx);
        let row = row(("aside-friend", n), cx)
            .aria_label(format!("Write to {}", who.name))
            .test_support()
            .child(picture)
            .child(words(who.name, about, false, cx))
            .on_click(cx.listener(move |app, _, window, cx| app.message_aside(key, window, cx)));
        rows.push(menus::on_person(row, None, key, cx).into_any_element());
    }
    let nobody = rows.is_empty().then(|| {
        let words = "Nobody yet. Add a friend, or write to somebody on one of your servers with the + above.";
        div().p_2().text_size(px(14.)).line_height(px(20.)).text_color(p.secondary).child(words)
    });
    div()
        .size_full()
        .flex()
        .flex_col()
        .when(!is_skies(cx), |this| this.bg(p.bg))
        .text_color(p.text)
        .child(top(cx).child(title).child(new).child(close(cx)))
        .child(
            div()
                .id("aside-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px(px(12.))
                .pb(px(12.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .children(rows)
                .children(nobody),
        )
        .into_any_element()
}
