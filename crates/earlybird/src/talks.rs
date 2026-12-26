//! Private messages: the list of conversations, starting one, and looking after a group.

use std::collections::BTreeSet;

use earlybird_core::{Delivery, Key, MAX_PEOPLE, Node, ServerId, TalkId};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Icon, Selectable, Sizable, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::{Earlybird, tagged};
use crate::design::{corner, letters};
use crate::ease::Reachable;
use crate::model::Who;
use crate::profile::{face, face_and_sign, small_heading};
use crate::roles::Sight;
use crate::sidebar::{QUIET, count_badge, tag_badge, tool};
use crate::theme::palette;
use crate::{dialogs, hush, menus};

/// The server a group is shown with, if we are on it.
pub fn home_of(node: &Node, talk: &TalkId) -> Option<ServerId> {
    node.talk(talk)?.home().filter(|home| node.my_servers().contains(home))
}

/// The one other person, in a conversation of two.
pub fn other(node: &Node, id: &TalkId) -> Option<Who> {
    let talk = node.talk(id).filter(|talk| talk.is_pair())?;
    let key = talk.people().iter().find(|key| **key != node.me())?;
    Some(Who::on(node.server(id)?, key))
}

/// Our own notes, which have a place of their own in the list.
pub fn is_notes(node: &Node, id: &TalkId) -> bool {
    node.talk(id).is_some_and(|talk| talk.is_pair() && talk.people().len() == 1)
}

/// What a conversation is called.
pub fn title(node: &Node, id: &TalkId) -> String {
    let (Some(talk), Some(state)) = (node.talk(id), node.server(id)) else { return String::new() };
    if let Some(name) = talk.name() {
        return name.to_owned();
    }
    let others: Vec<String> =
        talk.people().iter().filter(|key| **key != node.me()).map(|key| state.name_of(key)).collect();
    match others.len() {
        0 if talk.is_pair() => "Notes to self".into(),
        0 => "Only you".into(),
        _ => others.join(", "),
    }
}

/// The hint in the message box.
pub fn hint(node: &Node, id: &TalkId) -> String {
    let title = title(node, id);
    match node.talk(id) {
        Some(talk) if talk.is_pair() && talk.people().len() == 1 => "Write a note only you can read".into(),
        Some(talk) if talk.is_pair() => format!("Message @{title}"),
        Some(talk) if talk.is_channel() => format!("Message #{title}"),
        _ => format!("Message {title}"),
    }
}

/// Who a conversation is with, in a sentence for its beginning.
pub fn beginning(node: &Node, id: &TalkId) -> &'static str {
    match node.talk(id) {
        Some(talk) if talk.is_pair() && talk.people().len() == 1 => {
            "These notes stay on this computer. Nobody else gets them, not even locked."
        }
        Some(talk) if talk.is_pair() => {
            "Only the two of you can read this. While one is away, people you both share a server with may hold a \
             locked copy."
        }
        Some(talk) if talk.is_channel() => {
            "Only admins, and people with a role this channel is for, can read it. Whoever gets the role later sees \
             what is said from then on."
        }
        _ => "Only the people in this group can read it. Whoever joins later sees what is said from then on.",
    }
}

/// What is on its way to the mailbox needs us a little longer.
pub const NOT_LEFT_YET: &str = "Not in the mailbox yet. Keep Earlybird open.";

/// What is left to happen to what we said. `takes_for` says whether the mailbox is there for someone.
pub fn progress(node: &Node, id: &TalkId, takes_for: impl Fn(&Key) -> bool) -> Option<String> {
    let Delivery { waiting, mailed, holders } = node.delivery(id);
    let state = node.server(id)?;
    let who = |people: &[&Key]| match people.len() {
        1..=3 => people.iter().map(|key| state.name_of(key)).collect::<Vec<_>>().join(", "),
        more => format!("{more} people"),
    };
    let rest: Vec<&Key> = waiting.iter().filter(|key| !mailed.contains(key)).collect();
    if waiting.is_empty() {
        return None;
    }
    if rest.is_empty() {
        let who = who(&waiting.iter().collect::<Vec<_>>());
        return Some(format!("Waiting for {who} in the mailbox. You can close Earlybird."));
    }
    if node.leaves_mail() && rest.iter().all(|key| takes_for(key)) {
        return Some(NOT_LEFT_YET.into());
    }
    let who = who(&rest);
    Some(match holders {
        0 => format!("Not yet with {who}: sent when you are both here"),
        1 => format!("Not yet with {who}: 1 friend holds a locked copy"),
        n => format!("Not yet with {who}: {n} friends hold a locked copy"),
    })
}

pub fn unread_at_home(node: &Node) -> usize {
    node.talks().iter().filter(|id| home_of(node, id).is_none()).map(|id| hush::news(node, id, id)).sum()
}

pub fn unread_beside(node: &Node, server: &ServerId) -> usize {
    node.talks().iter().filter(|id| home_of(node, id) == Some(*server)).map(|id| hush::news(node, id, id)).sum()
}

/// The private channels of a server, by name. Seen as a role, those that are for it.
pub fn channels_beside(node: &Node, server: &ServerId, sight: Sight) -> Vec<TalkId> {
    let role = sight.filter(|(place, _)| place == server).map(|(_, role)| role);
    let ours = |id: &TalkId| {
        let talk = node.talk(id).filter(|talk| talk.is_channel());
        talk.is_some_and(|talk| talk.home() == Some(*server) && role.is_none_or(|role| talk.follows().contains(&role)))
    };
    let mut ids: Vec<TalkId> = node.talks().into_iter().filter(ours).collect();
    ids.sort_by_cached_key(|id| title(node, id).to_lowercase());
    ids
}

/// A conversation, as listed.
pub struct Line {
    pub id: TalkId,
    pub name: String,
    /// The one other person, in a conversation of two.
    pub with: Option<Who>,
    pub people: usize,
    pub new: usize,
    pub tagged: bool,
    /// Whether it is muted.
    pub quiet: bool,
}

/// The conversations shown with a server, or with none.
pub fn lines(app: &Earlybird, beside: Option<ServerId>) -> Vec<Line> {
    lines_of(app, |home| home == beside)
}

/// All there are, those where something was said last first.
pub fn all(app: &Earlybird) -> Vec<Line> {
    let mut lines = lines_of(app, |_| true);
    let node = app.client.node();
    let last = |id: &TalkId| node.server(id).and_then(|state| state.messages(id).last()).map_or(0, |last| last.ts);
    lines.sort_by_key(|line| std::cmp::Reverse(last(&line.id)));
    lines
}

fn lines_of(app: &Earlybird, wanted: impl Fn(Option<ServerId>) -> bool) -> Vec<Line> {
    let node = app.client.node();
    let empty = |id: &TalkId| node.server(id).is_none_or(|s| s.messages(id).is_empty());
    let shown = |id: &TalkId| {
        // Someone who only looked at us has not written to us.
        let looked = node.talk(id).is_some_and(|talk| talk.is_pair()) && empty(id) && app.server != Some(*id);
        let channel = node.talk(id).is_some_and(|talk| talk.is_channel());
        wanted(home_of(&node, id)) && !looked && !channel && !is_notes(&node, id)
    };
    let line = |id: TalkId| Line {
        id,
        name: title(&node, &id),
        with: other(&node, &id),
        people: node.talk(&id).map_or(0, |talk| talk.people().len()),
        new: hush::news(&node, &id, &id),
        tagged: tagged(&node, &id, &id),
        quiet: hush::is_quiet(&node, &id, &id),
    };
    node.talks().into_iter().filter(shown).map(line).collect()
}

pub fn list(app: &Earlybird, beside: Option<ServerId>, cx: &mut Context<Earlybird>) -> Vec<AnyElement> {
    lines(app, beside).into_iter().enumerate().map(|(n, one)| line(app, n, one, cx)).collect()
}

fn line(app: &Earlybird, n: usize, line: Line, cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    let Line { id, name, with, people, new, tagged, quiet } = line;
    let open = app.server == Some(id) && !app.on_stage();
    let round = |icon: IconName| {
        let round = div().flex_none().size(px(32.)).rounded_full().flex().items_center().justify_center();
        round.bg(p.accent).child(Icon::new(icon).size(px(18.)).text_color(p.on_accent))
    };
    let picture = match &with {
        Some(who) => face_and_sign(app, who, 32., false, p.sidebar, cx),
        None if people == 1 => round(IconName::Pencil),
        None => round(IconName::Users),
    };
    let below = (people > 2).then(|| {
        div().text_size(letters(12., cx)).line_height(px(15.)).text_color(p.muted).child(format!("{people} people"))
    });
    let row = div()
        .id(("talk", n))
        .aria_label(format!("Conversation {name}"))
        .test_support()
        .flex_none()
        .mx_2()
        .px_2()
        .h(px(42.))
        .flex()
        .items_center()
        .gap_3()
        .rounded(corner(4., cx))
        .cursor_pointer()
        .reachable(cx)
        .text_size(px(15.))
        .font_weight(if new > 0 { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
        .text_color(if open || new > 0 { p.bright } else { p.secondary })
        .when(open, |this| this.bg(p.active))
        .when(quiet && !open, |this| this.opacity(QUIET))
        .hover(|s| s.bg(p.hover).text_color(p.bright).opacity(1.))
        .on_click(cx.listener(move |app, event: &ClickEvent, window, cx| {
            app.go_or_beside(id, id, event, window, cx);
        }))
        .child(picture)
        .child(div().flex_1().min_w_0().child(div().truncate().line_height(px(18.)).child(name)).children(below))
        .when(tagged, |this| this.child(tag_badge(cx)))
        .when(new > 0, |this| this.child(count_badge(new, cx)));
    menus::on_channel(row, id, id, cx).into_any_element()
}

/// What can be done with an open group, for the bar above it.
pub fn tools(app: &Earlybird, id: TalkId, cx: &mut Context<Earlybird>) -> Vec<Button> {
    // Who is in a private channel goes by their roles.
    if app.client.node().talk(&id).is_none_or(|talk| talk.is_pair() || talk.is_channel()) {
        return Vec::new();
    }
    vec![
        tool("add-people", IconName::UserPlus, "Add people")
            .on_click(cx.listener(move |app, _, window, cx| pick(app, Some(id), window, cx))),
        tool("rename-group", IconName::Pencil, "Rename the group").on_click(cx.listener(move |_, _, window, cx| {
            dialogs::form(
                "Rename the group",
                "Everyone in it sees the new name. Leave it empty to go by the names of the people.",
                "Name",
                "Rename",
                move |app, name, window, cx| {
                    let result = app.client.arrange(|node| node.rename_group(id, name));
                    app.report(result, window, cx)
                },
                window,
                cx,
            );
        })),
        tool("leave-group", IconName::LogOut, "Leave the group").on_click(cx.listener(move |_, _, window, cx| {
            dialogs::confirm(
                "Leave this group?",
                "You no longer get what is said in it. Someone in it can add you again.",
                "Leave",
                move |app, window, cx| {
                    let result = app.client.arrange(|node| node.leave_group(id));
                    app.report(result, window, cx);
                },
                window,
                cx,
            );
        })),
    ]
}

impl Earlybird {
    /// Opens the conversation with someone, or our own notes.
    pub fn message(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        match self.client.arrange(|node| node.open_talk(key)) {
            Ok(talk) => self.select_server(talk, window, cx),
            Err(error) => {
                self.report(Err(error), window, cx);
            }
        }
    }
}

/// Picking people to write to, or to add to a group.
struct Picker {
    app: Entity<Earlybird>,
    /// The group they are added to.
    group: Option<TalkId>,
    people: Vec<Who>,
    chosen: BTreeSet<Key>,
    name: Entity<InputState>,
    servers: Vec<(ServerId, String)>,
    home: Option<ServerId>,
    problem: Option<SharedString>,
}

pub fn pick(app: &mut Earlybird, group: Option<TalkId>, window: &mut Window, cx: &mut Context<Earlybird>) {
    let (people, servers) = {
        let node = app.client.node();
        let there = group.and_then(|id| node.talk(&id)).map(|talk| talk.people().clone()).unwrap_or_default();
        let known = node.people().into_iter().filter(|key| !there.contains(key));
        let mut people: Vec<Who> = known.filter_map(|key| Who::find(&node, None, &key)).collect();
        people.sort_by_key(|who| who.name.to_lowercase());
        let servers = node.my_servers().into_iter().filter_map(|id| Some((id, node.server(&id)?.name.clone())));
        (people, servers.collect())
    };
    let entity = cx.entity();
    let picker = cx.new(|cx| Picker {
        app: entity,
        group,
        people,
        chosen: BTreeSet::new(),
        name: cx.new(|cx| InputState::new(window, cx).placeholder("Name of the group, if you like")),
        servers,
        home: None,
        problem: None,
    });
    let title = if group.is_some() { "Add people" } else { "New message" };
    window.open_dialog(cx, move |dialog, _, _| dialog.title(title).w(px(440.)).child(picker.clone()));
}

impl Picker {
    fn go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen: Vec<Key> = self.chosen.iter().copied().collect();
        let (group, name, home) = (self.group, self.name.read(cx).value().to_string(), self.home);
        let result = self.app.read(cx).client.clone().arrange(|node| match (group, &chosen[..]) {
            (Some(group), more) => node.add_to_group(group, more).map(|()| group),
            (None, [one]) => node.open_talk(*one),
            (None, many) => node.start_group(&name, many, home),
        });
        match result {
            Ok(talk) => {
                window.close_dialog(cx);
                self.app.update(cx, |app, cx| {
                    // Picked beside a server, it opens there as well.
                    let aside = app.aside_shown() && group.is_none();
                    if aside { app.open_aside(talk, window, cx) } else { app.select_server(talk, window, cx) }
                });
            }
            Err(error) => {
                self.problem = Some(format!("That did not work: {error:#}.").into());
                cx.notify();
            }
        }
    }
}

impl Render for Picker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let many = self.group.is_none() && self.chosen.len() > 1;
        let faces: Vec<Div> = {
            let people = self.people.clone();
            self.app.update(cx, |app, cx| people.iter().map(|who| face(app, who, 32., false, cx)).collect())
        };
        let rows: Vec<_> = self
            .people
            .iter()
            .zip(faces)
            .enumerate()
            .map(|(n, (who, face))| {
                let (key, on) = (who.key, self.chosen.contains(&who.key));
                let tick =
                    div().flex_none().size(px(20.)).rounded(corner(4., cx)).border_1().border_color(p.strong_border);
                let tick = tick.flex().items_center().justify_center().when(on, |this| {
                    this.bg(p.accent).child(Icon::new(IconName::Check).size(px(14.)).text_color(p.on_accent))
                });
                div()
                    .id(("pick", n))
                    .aria_label(format!("Pick {}", who.name))
                    .test_support()
                    .flex_none()
                    .px_2()
                    .h(px(44.))
                    .flex()
                    .items_center()
                    .gap_3()
                    .rounded(corner(4., cx))
                    .cursor_pointer()
                    .reachable(cx)
                    .hover(|s| s.bg(p.hover))
                    .child(face)
                    .child(div().flex_1().min_w_0().truncate().text_color(p.bright).child(who.name.clone()))
                    .child(tick)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.chosen.remove(&key) {
                            this.chosen.insert(key);
                        }
                        cx.notify();
                    }))
            })
            .collect();
        let about = match (self.group, self.people.is_empty()) {
            (_, true) => {
                "There is nobody else here yet. You can write to friends, and to people on your servers.".to_owned()
            }
            (Some(_), _) => "They can read what is said from now on, not what was said before.".to_owned(),
            (None, _) => format!("Pick one person, or several for a group of up to {MAX_PEOPLE}."),
        };
        let homes = std::iter::once((None, "Home".to_owned()))
            .chain(self.servers.iter().map(|(id, name)| (Some(*id), name.clone())))
            .enumerate()
            .map(|(n, (home, name))| {
                let on = self.home == home;
                Button::new(("home", n))
                    .small()
                    .accessibility_label(format!("Show it in {name}"))
                    .label(name)
                    .selected(on)
                    .when(on, |this| this.primary())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.home = home;
                        cx.notify();
                    }))
            })
            .collect::<Vec<_>>();
        let label = match (self.group.is_some(), many) {
            (true, _) => "Add them",
            (_, true) => "Start the group",
            _ => "Open",
        };
        let height = px(320.).min(window.viewport_size().height - px(360.)).max(px(100.));
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_color(p.secondary).child(about))
            .child(div().id("people-to-pick").max_h(height).overflow_y_scroll().flex().flex_col().children(rows))
            .when(many, |this| {
                this.child(Input::new(&self.name)).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(small_heading("SHOW IT IN", cx))
                        .child(div().flex().flex_wrap().gap_2().children(homes)),
                )
            })
            .children(self.problem.clone().map(|problem| div().text_color(p.danger).child(problem)))
            .when(!self.chosen.is_empty(), |this| {
                this.child(
                    div().flex().justify_end().child(
                        Button::new("go")
                            .primary()
                            .label(label)
                            .on_click(cx.listener(|this, _, window, cx| this.go(window, cx))),
                    ),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use earlybird_core::{Node, ParcelKey};

    use super::progress;

    #[test]
    fn what_we_said_says_where_it_is() {
        let folders = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
        let [mut ada, mut bo] = folders.each_ref().map(|folder| Node::open(folder.path()).unwrap());
        ada.set_display_name("Ada").unwrap();
        bo.set_display_name("Bo").unwrap();
        let (server, _) = ada.create_server("Friends").unwrap();
        bo.join(ada.invite(server, 60_000).unwrap()).unwrap();
        for _ in 0..2 {
            let missing = ada.missing_for(&server, &bo.vector(&server));
            bo.ingest(server, earlybird_core::Checked::all(missing), true).unwrap();
            std::mem::swap(&mut ada, &mut bo);
        }
        let talk = ada.open_talk(bo.me()).unwrap();
        assert_eq!(progress(&ada, &talk, |_| true), None);
        ada.post(talk, talk, "hello", None).unwrap();
        let old = "Not yet with Bo: sent when you are both here";
        assert_eq!(progress(&ada, &talk, |_| false).unwrap(), old);
        assert_eq!(progress(&ada, &talk, |_| true).unwrap(), "Not in the mailbox yet. Keep Earlybird open.");
        let now = earlybird_core::now_ms();
        for one in ada.pack(ada.lacking(now)) {
            ada.was_left(ParcelKey::lock(&one.load).unwrap().0.id, one, now).unwrap();
        }
        let left = "Waiting for Bo in the mailbox. You can close Earlybird.";
        assert_eq!(progress(&ada, &talk, |_| true).unwrap(), left);
        // Nothing more is left there once that is turned off.
        ada.set_leaves_mail(false).unwrap();
        ada.post(talk, talk, "and this", None).unwrap();
        assert_eq!(progress(&ada, &talk, |_| true).unwrap(), old);
    }
}
