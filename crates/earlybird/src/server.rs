//! Pages about a server that are not large enough for a file of their own: its name and view, its people and channels,
//! keeping a copy of it, and leaving it.

use std::cmp::Reverse;

use earlybird_core::{ChannelKind, EventId, Rank, ServerId, TalkId, now_ms};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable, Icon, Sizable, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::design::{corner, style};
use crate::ease::Reachable;
use crate::format::moment;
use crate::members::{Banned, everybody, unban};
use crate::model::Who;
use crate::pages::{self, Draft, Inside, Page, Place, boxed, head, note, part, warning};
use crate::profile;
use crate::roles::{self, Tint};
use crate::skies::side;
use crate::skies::sky::{self, Scenery};
use crate::skies::view::View;
use crate::theme::palette;
use crate::{about, channels as places, dialogs, talks};

fn name_of(app: &Earlybird, server: &ServerId) -> String {
    app.client.node().server(server).map(|state| state.name.clone()).unwrap_or_default()
}

/// The name of a server, and the view behind it.
struct Naming {
    app: Entity<Earlybird>,
    server: ServerId,
    name: Entity<InputState>,
    problem: Option<SharedString>,
    draft: Draft,
    _typing: Subscription,
}

pub fn view(app: &Earlybird, server: ServerId, window: &mut Window, cx: &mut Context<Earlybird>) -> Inside {
    let now = name_of(app, &server);
    let (app, draft) = (cx.entity(), Draft::default());
    let kept = draft.clone();
    let naming = cx.new(|cx| {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Its name").default_value(now));
        let typing = cx.subscribe_in(&name, window, |this: &mut Naming, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => this.rename(window, cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        });
        Naming { app, server, name, problem: None, draft: kept, _typing: typing }
    });
    Inside::draft(naming, draft)
}

impl Naming {
    fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (server, name) = (self.server, self.name.read(cx).value().trim().to_owned());
        let result = self.app.update(cx, |app, cx| {
            let result = app.client.act(server, |node| node.rename_server(server, &name));
            app.refresh(window, cx);
            result
        });
        if result.is_ok() {
            self.draft.saved();
        }
        self.problem = result.err().map(|error| format!("That did not work: {error:#}.").into());
        cx.notify();
    }
}

/// A view to choose. A large one has its name on it.
pub fn view_card(
    app: &Earlybird,
    place: (&'static str, usize),
    view: View,
    on: bool,
    large: bool,
    cx: &mut App,
) -> impl StatefulInteractiveElement + IntoElement + use<> {
    let p = palette(cx);
    let (high, round, crop) = if large { (148., 20., sky::CARD) } else { (68., 14., sky::THUMB) };
    let sky = app.parts.skies.show(place, Scenery::Open(view, crop), cx);
    let words = || {
        let name = div().absolute().left(px(16.)).right(px(12.)).bottom(px(11.)).truncate();
        name.font_weight(FontWeight::BOLD).text_color(white()).child(view.name())
    };
    let mark = || {
        let mark = div().absolute().right(px(12.)).top(px(12.)).size(px(34.)).rounded_full().bg(white());
        let tick = Icon::new(IconName::Check).size(px(20.)).text_color(rgb(0x1A1530));
        mark.flex().items_center().justify_center().child(tick)
    };
    // The ring is around it, with some room between them.
    div()
        .id(place)
        .aria_label(format!("{}{}", view.name(), if on { ", chosen" } else { "" }))
        .p(px(3.))
        .rounded(px(round + 5.))
        .border_2()
        .border_color(if on { p.bright } else { transparent_black() })
        .cursor_pointer()
        .reachable(cx)
        .hover(|s| s.opacity(0.92))
        .child(
            div()
                .relative()
                .w_full()
                .h(px(high))
                .rounded(px(round))
                .overflow_hidden()
                .child(sky)
                .children((large && on).then(mark))
                .children(large.then(words)),
        )
        .test_support()
}

impl Render for Naming {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let server = self.server;
        let (now, chosen) = {
            let app = self.app.read(cx);
            let node = app.client.node();
            node.server(&server).map_or((String::new(), View::City), |state| (state.name.clone(), View::of(state)))
        };
        let written = self.name.read(cx).value().trim().to_owned();
        let save = self.draft.button("save-name", "Save name", !written.is_empty() && written != now);
        let save = save.on_click(cx.listener(|this, _, window, cx| this.rename(window, cx)));
        let cards: Vec<_> = self.app.update(cx, |app, cx| {
            let card = |(n, view): (usize, View)| {
                let on = view == chosen;
                let card = view_card(app, ("view", n), view, on, true, cx);
                card.on_click(cx.listener(move |app, _, window, cx| {
                    if !on {
                        let result = app.client.act(server, |node| node.set_view(server, view.number()));
                        app.report(result, window, cx);
                    }
                }))
            };
            View::ALL.into_iter().enumerate().map(card).collect()
        });
        let about = "Everybody here sees the same. The view is behind everything in Skies, one of the two looks.";
        div()
            .max_w(px(980.))
            .child(head("Name and view", about, None, cx))
            .child(
                part("NAME", cx)
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                div()
                                    .id("server-name")
                                    .aria_label("Its name")
                                    .test_support()
                                    .w(px(360.))
                                    .child(Input::new(&self.name)),
                            )
                            .child(save),
                    )
                    .children(warning("name-problem", &self.problem, cx)),
            )
            .child(
                part("VIEW", cx).mt(px(24.)).child(div().mx(px(-5.)).grid().grid_cols(3).gap(px(8.)).children(cards)),
            )
    }
}

/// How wide a column with a role is, in the table of people.
const COLUMN: f32 = 116.;

struct Column {
    id: EventId,
    name: SharedString,
    tint: Tint,
    /// Whether we may give it.
    ours: bool,
}

struct Row {
    who: Who,
    rank: &'static str,
    here: bool,
    /// For each role: whether they have it, and until when.
    held: Vec<Option<Option<u64>>>,
}

/// Everybody, with a column for each role.
pub fn people(server: ServerId, cx: &mut Context<Earlybird>) -> AnyView {
    pages::plain(move |app, cx| table(app, server, cx), cx)
}

fn table(app: &mut Earlybird, server: ServerId, cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    let (columns, rows) = {
        let node = app.client.node();
        let Some(state) = node.server(&server) else { return div().into_any_element() };
        let now = now_ms();
        let columns: Vec<Column> = state
            .roles
            .iter()
            .map(|role| Column {
                id: role.id,
                name: role.info.name.clone().into(),
                tint: (role.info.colour, role.info.second),
                ours: roles::may_handle(&node, app.sight, &server, &role.info),
            })
            .collect();
        let mut members: Vec<_> = state.members.values().collect();
        members.sort_by_cached_key(|m| (Reverse(m.rank), state.name_of(&m.key).to_lowercase()));
        let row = |m: &earlybird_core::Member| Row {
            who: Who::on(state, &m.key),
            rank: match m.rank {
                Rank::Owner => "Owner",
                Rank::Admin => "Admin",
                Rank::Member => "Member",
            },
            here: m.key == node.me() || app.client.is_online(&m.key),
            held: state.roles.iter().map(|r| r.is_held_by(&m.key, now).then(|| r.given[&m.key])).collect(),
        };
        (columns, members.into_iter().map(row).collect::<Vec<_>>())
    };
    let banned = everybody(app, server).map(|(_, banned)| banned).unwrap_or_default();

    let heads = columns.iter().enumerate().map(|(n, column)| {
        let name = column.name.clone();
        div()
            .id(("column", n))
            .flex_none()
            .w(px(COLUMN))
            .px_2()
            .flex()
            .items_center()
            .justify_center()
            .gap_2()
            .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
            .child(roles::dot(column.tint, 12., cx))
            .child(div().min_w_0().truncate().child(column.name.clone()))
    });
    let top = div()
        .h(px(50.))
        .flex()
        .items_center()
        .text_size(px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.secondary)
        .child(div().flex_1().min_w(px(230.)).px(px(18.)).child("Name"))
        .children(heads)
        .child(div().flex_none().w(px(56.)));
    let lines: Vec<_> = rows.into_iter().enumerate().map(|(n, row)| line(app, server, n, row, &columns, cx)).collect();
    let count = lines.len();
    let may_give = columns.iter().any(|column| column.ours);
    let about = match (may_give, columns.is_empty()) {
        (true, _) => "Click a circle to give someone a role, or to take it back. Their name has the rest.",
        (_, true) => "Everybody on this server. Once there are roles, they are shown here too.",
        _ => "Everybody on this server, and the roles they have.",
    };
    let invite = Button::new("invite-more").primary().icon(Icon::new(IconName::UserPlus)).label("Invite people");
    let invite = invite.on_click(cx.listener(move |app, _, window, cx| dialogs::invite(app, server, window, cx)));
    let banned = (!banned.is_empty()).then(|| {
        let rows = banned.into_iter().enumerate().map(|(n, Banned { key, name, why })| {
            let words = div().flex_1().min_w_0().child(div().truncate().text_color(p.bright).child(name));
            let words = words.children(why.map(|why| note(why, cx).truncate()));
            div().min_h(px(62.)).px(px(18.)).flex().items_center().gap_3().child(words).child(unban(server, n, key, cx))
        });
        let rows: Vec<_> = rows.collect();
        part("BANNED", cx).mt(px(24.)).child(boxed(cx).children(rows))
    });
    let title = if count == 1 { "1 person".to_owned() } else { format!("{count} people") };
    div()
        .max_w(px(1100.))
        .child(head(title, about, Some(invite.into_any_element()), cx))
        .child(
            boxed(cx)
                .id("people-table")
                .overflow_x_scroll()
                .child(div().min_w(px(230. + 56. + COLUMN * columns.len() as f32)).child(top).children(lines)),
        )
        .children(banned)
        .into_any_element()
}

/// One person, and a circle for each role.
fn line(
    app: &Earlybird,
    server: ServerId,
    n: usize,
    row: Row,
    columns: &[Column],
    cx: &mut Context<Earlybird>,
) -> AnyElement {
    let p = palette(cx);
    let Row { who, rank, here, held } = row;
    let key = who.key;
    let photo = side::person(app, &who, 42., cx);
    let circles: Vec<_> = columns
        .iter()
        .zip(held)
        .enumerate()
        .map(|(column, (role, held))| {
            let (id, on) = (role.id, held.is_some());
            let until = held.flatten().map(|until| SharedString::from(format!("Until {}", moment(until))));
            let circle = div()
                .size(px(28.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .border_2()
                .border_color(if on { transparent_black() } else { p.strong_border })
                .when(on, |this| {
                    // The colours of roles are light by night and dark by day.
                    let mark = Icon::new(IconName::Check).size(px(17.)).text_color(p.bg);
                    roles::painted(this, role.tint, cx).child(mark)
                });
            let label = if on {
                format!("Take {} from {}", role.name, who.name)
            } else {
                format!("Give {} {}", who.name, role.name)
            };
            div()
                .id(("give-role", n * 1000 + column))
                .aria_label(label)
                .test_support()
                .flex_none()
                .w(px(COLUMN))
                .h(px(48.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(corner(12., cx))
                .when_some(until, |this, until| {
                    this.tooltip(move |window, cx| Tooltip::new(until.clone()).build(window, cx))
                })
                .when(role.ours, |this| {
                    this.cursor_pointer().hover(|s| s.bg(p.hover)).on_click(cx.listener(move |app, _, window, cx| {
                        let result = app.client.act(server, |node| match on {
                            true => node.take_role(server, id, key),
                            false => node.give_role(server, id, key, None),
                        });
                        app.report(result, window, cx);
                    }))
                })
                .when(!role.ours && !on, |this| this.opacity(0.4))
                .child(circle)
        })
        .collect();
    let show = move |app: &mut Earlybird, window: &mut Window, cx: &mut Context<Earlybird>| {
        profile::show(app, key, Some(server), window, cx);
    };
    let line = if here { format!("{rank}, here now") } else { rank.to_owned() };
    div()
        .h(px(62.))
        .flex()
        .items_center()
        .border_t_1()
        .border_color(p.border)
        .child(
            div()
                .id(("person", n))
                .aria_label(format!("Member {}", who.name))
                .test_support()
                .flex_1()
                .min_w(px(230.))
                .h_full()
                .px(px(18.))
                .flex()
                .items_center()
                .gap(px(14.))
                .cursor_pointer()
                .reachable(cx)
                .hover(|s| s.bg(p.hover))
                .child(photo)
                .child(
                    div()
                        .min_w_0()
                        .child(
                            div().truncate().font_weight(FontWeight::BOLD).text_color(p.bright).child(who.name.clone()),
                        )
                        .child(note(line, cx)),
                )
                .on_click(cx.listener(move |app, _, window, cx| show(app, window, cx))),
        )
        .children(circles)
        .child(
            div().flex_none().w(px(56.)).flex().justify_center().child(
                Button::new(("more", n))
                    .ghost()
                    .icon(Icon::new(IconName::Ellipsis))
                    .tooltip("Kick, ban, and more")
                    .accessibility_label(format!("More about {}", who.name))
                    .on_click(cx.listener(move |app, _, window, cx| show(app, window, cx))),
            ),
        )
        .into_any_element()
}

/// A channel for everybody, or a private one, which is a conversation of its own.
#[derive(Clone, Copy, PartialEq, Eq)]
enum At {
    Channel(EventId),
    Locked(TalkId),
}

/// A channel as it is now.
struct Known {
    at: At,
    voice: bool,
    name: String,
    /// The roles it is for, if not for everybody.
    only: Option<String>,
    may: bool,
}

struct Named {
    now: Known,
    input: Entity<InputState>,
    _typing: Subscription,
}

struct Channels {
    app: Entity<Earlybird>,
    server: ServerId,
    list: Vec<Named>,
    problem: Option<SharedString>,
    _changes: Subscription,
}

fn known(app: &Earlybird, server: &ServerId) -> Vec<Known> {
    let node = app.client.node();
    let Some(state) = node.server(server) else { return Vec::new() };
    let lasting = state.channels.iter().filter(|c| c.kind != ChannelKind::Thread && c.gathering.is_none());
    let open = lasting.map(|c| Known {
        at: At::Channel(c.id),
        voice: c.kind == ChannelKind::Voice,
        name: c.name.clone(),
        only: None,
        may: true,
    });
    let locked = talks::channels_beside(&node, server, app.sight).into_iter().filter_map(|id| {
        let talk = node.talk(&id)?;
        let roles = talk.follows().iter().filter_map(|role| Some(state.role(role)?.info.name.clone()));
        let only = Some(roles.collect::<Vec<_>>().join(", "));
        Some(Known { at: At::Locked(id), voice: false, name: talks::title(&node, &id), only, may: node.may_run(talk) })
    });
    open.chain(locked).collect()
}

pub fn channels(app: &Earlybird, server: ServerId, window: &mut Window, cx: &mut Context<Earlybird>) -> AnyView {
    let now = known(app, &server);
    let app = cx.entity();
    let channels = cx.new(|cx| {
        let changes = cx.observe_in(&app, window, |this: &mut Channels, app, window, cx| {
            let now = known(app.read(cx), &this.server);
            this.follow(now, window, cx);
        });
        let mut channels = Channels { app, server, list: Vec::new(), problem: None, _changes: changes };
        channels.follow(now, window, cx);
        channels
    });
    channels.into()
}

impl Channels {
    /// Has a box to write in for every channel there is. What somebody is writing in one stays.
    fn follow(&mut self, now: Vec<Known>, window: &mut Window, cx: &mut Context<Self>) {
        let mut before = std::mem::take(&mut self.list);
        for now in now {
            let at = now.at;
            let Some(place) = before.iter().position(|named| named.now.at == at) else {
                let input = cx.new(|cx| InputState::new(window, cx).default_value(now.name.clone()));
                let typing =
                    cx.subscribe_in(&input, window, move |this: &mut Self, _, event, window, cx| match event {
                        InputEvent::PressEnter { .. } => this.rename(at, window, cx),
                        InputEvent::Change => cx.notify(),
                        _ => {}
                    });
                self.list.push(Named { now, input, _typing: typing });
                continue;
            };
            let mut named = before.swap_remove(place);
            if now.name != named.now.name && !named.is_changed(cx) {
                named.input.update(cx, |input, cx| input.set_value(now.name.clone(), window, cx));
            }
            named.now = now;
            self.list.push(named);
        }
        cx.notify();
    }

    fn rename(&mut self, at: At, window: &mut Window, cx: &mut Context<Self>) {
        let Some(named) = self.list.iter_mut().find(|named| named.now.at == at) else { return };
        let name = places::neat(&named.input.read(cx).value(), named.now.voice);
        if name == named.now.name || name.is_empty() {
            // Such as only the capitals, which names of channels do not have.
            let name = named.now.name.clone();
            named.input.update(cx, |input, cx| input.set_value(name, window, cx));
            return cx.notify();
        }
        named.input.update(cx, |input, cx| input.set_value(name.clone(), window, cx));
        let server = self.server;
        let result = self.app.update(cx, |app, cx| {
            let result = match at {
                At::Channel(channel) => app.client.act(server, |node| node.rename_channel(server, channel, &name)),
                At::Locked(talk) => app.client.arrange(|node| node.rename_group(talk, &name)),
            };
            app.refresh(window, cx);
            result
        });
        self.problem = result.err().map(|error| format!("That did not work: {error:#}.").into());
        cx.notify();
    }

    fn row(&self, n: usize, named: &Named, cx: &mut Context<Self>) -> Div {
        let p = palette(cx);
        let Known { at, voice, name, only, may } = &named.now;
        let (at, server, may) = (*at, self.server, *may);
        let icon = match (at, voice) {
            (At::Locked(_), _) => IconName::Lock,
            (_, true) => IconName::Volume2,
            _ => IconName::Hash,
        };
        let only = only.clone().map(|only| note(format!("only {only}"), cx).flex_none().max_w(px(140.)).truncate());
        let save = named.is_changed(cx).then(|| {
            Button::new(("rename", n))
                .primary()
                .small()
                .label("Rename")
                .on_click(cx.listener(move |this, _, window, cx| this.rename(at, window, cx)))
        });
        let remove = Button::new(("remove-channel", n))
            .ghost()
            .small()
            .icon(Icon::new(IconName::Trash))
            .tooltip("Remove")
            .accessibility_label(format!("Remove {name}"))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.app.update(cx, |_, cx| match at {
                    At::Channel(channel) => places::confirm_removal(server, Some(channel), window, cx),
                    At::Locked(talk) => places::confirm_removal(talk, None, window, cx),
                });
            }));
        boxed(cx)
            .rounded(px(style(cx).corner.max(6.) + 2.))
            .h(px(54.))
            .pl_4()
            .pr_2()
            .flex()
            .items_center()
            .gap_1()
            .child(Icon::new(icon).size(px(18.)).text_color(p.muted))
            .child(
                div()
                    .id(("channel-name", n))
                    .aria_label(format!("Name of {name}"))
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .font_weight(FontWeight::BOLD)
                    .child(Input::new(&named.input).appearance(false).disabled(!may)),
            )
            .children(only)
            .children(save)
            .when(may, |this| this.child(remove))
    }
}

impl Named {
    /// Whether something else is written in the box than the name there is.
    fn is_changed(&self, cx: &App) -> bool {
        self.input.read(cx).value().trim() != self.now.name
    }
}

impl Render for Channels {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shelves = [(true, "VOICE", "Add a voice channel"), (false, "CHAT", "Add a channel")];
        let shelves = shelves.map(|(voice, heading, label)| {
            let rows = self.list.iter().enumerate().filter(|(_, named)| named.now.voice == voice);
            let rows: Vec<_> = rows.map(|(n, named)| self.row(n, named, cx)).collect();
            let id = if voice { "more-voice" } else { "more-chat" };
            let add = Button::new(id).icon(Icon::new(IconName::Plus)).label(label).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.app.update(cx, |app, cx| places::create(app, voice, window, cx));
                },
            ));
            part(heading, cx).flex_1().min_w(px(270.)).children(rows).child(div().flex().child(add))
        });
        let about =
            "Type over a name and press Enter to change it. What was said in a channel stays when it is renamed.";
        div()
            .max_w(px(980.))
            .child(head("Channels", about, None, cx))
            .children(warning("channel-problem", &self.problem, cx).map(|warning| div().mb_3().child(warning)))
            .child(div().flex().flex_wrap().items_start().gap(px(24.)).children(shelves))
    }
}

/// Keeping a server in a file.
pub fn copy(server: ServerId, cx: &mut Context<Earlybird>) -> AnyView {
    pages::plain(
        move |app, cx| {
            let about = format!(
                "Two files: one to bring {} back with, and one in plain text to read. Neither is locked, so keep them \
                 somewhere safe.",
                name_of(app, &server)
            );
            let save = Button::new("save-copy").primary().icon(Icon::new(IconName::Download));
            let save = save.label("Choose where to save it").on_click(cx.listener(move |app, _, window, cx| {
                about::save(app, server, window, cx);
            }));
            div()
                .max_w(px(620.))
                .child(head("Save a copy", about, None, cx))
                .child(div().flex().child(save))
                .into_any_element()
        },
        cx,
    )
}

/// Asks once more, then leaves.
pub fn confirm_leaving(server: ServerId, window: &mut Window, cx: &mut Context<Earlybird>) {
    dialogs::confirm(
        "Leave this server?",
        "You stop receiving its messages. You need a new invite to come back.",
        "Leave",
        move |app, window, cx| app.leave(server, window, cx),
        window,
        cx,
    );
}

/// Whether we may leave: a server keeps its last owner.
pub fn may_leave(app: &Earlybird, server: &ServerId) -> bool {
    let node = app.client.node();
    node.server(server).is_some_and(|state| state.rank_of(&node.me()) != Some(Rank::Owner) || state.owners() > 1)
}

/// Whether we may delete it, which only its owners may.
pub fn may_delete(app: &Earlybird, server: &ServerId) -> bool {
    roles::my_rank(&app.client.node(), app.sight, server) == Some(Rank::Owner)
}

/// Asks for a server's name before it is deleted for everyone.
struct Deleting {
    app: Entity<Earlybird>,
    server: ServerId,
    name: String,
    people: usize,
    typed: Entity<InputState>,
    _typing: Subscription,
}

pub fn confirm_deleting(app: &Earlybird, server: ServerId, window: &mut Window, cx: &mut Context<Earlybird>) {
    let state = app.client.node().server(&server).map(|state| (state.name.clone(), state.members.len()));
    let Some((name, people)) = state.filter(|_| may_delete(app, &server)) else { return };
    let app = cx.entity();
    let title = format!("Delete {name}?");
    let form = cx.new(|cx| {
        let typed = cx.new(|cx| InputState::new(window, cx).placeholder(name.clone()));
        dialogs::focus_later(&typed, window, cx);
        let typing = cx.subscribe_in(&typed, window, |this: &mut Deleting, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => this.delete(window, cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        });
        Deleting { app, server, name, people, typed, _typing: typing }
    });
    window.open_dialog(cx, move |dialog, _, _| {
        // Enter only counts where the name is typed.
        dialog.title(title.clone()).w(px(520.)).child(form.clone()).on_ok(|_, _, _| false)
    });
}

impl Deleting {
    /// Whether the name was typed. How it is spaced, and what is a capital, does not matter.
    fn is_sure(&self, cx: &App) -> bool {
        let plain = |name: &str| name.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
        plain(&self.typed.read(cx).value()) == plain(&self.name)
    }

    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_sure(cx) {
            return;
        }
        window.close_dialog(cx);
        let server = self.server;
        self.app.update(cx, |app, cx| app.delete_server(server, window, cx));
    }
}

impl Render for Deleting {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let whom = match self.people {
            0 | 1 => "It goes away".to_owned(),
            2 => "It goes away for both of you".to_owned(),
            people => format!("It goes away for all {people} people on it"),
        };
        let server = self.server;
        let save = Button::new("save-first").ghost().icon(Icon::new(IconName::Archive)).label("Save a copy first");
        let save = save.on_click(cx.listener(move |this, _, window, cx| {
            this.app.update(cx, |app, cx| about::save(app, server, window, cx));
        }));
        let delete =
            Button::new("delete-server").danger().icon(Icon::new(IconName::Trash)).label("Delete for everyone");
        let delete = delete.disabled(!self.is_sure(cx));
        let delete = delete.on_click(cx.listener(|this, _, window, cx| this.delete(window, cx)));
        let cancel = Button::new("cancel").ghost().label("Cancel").on_click(|_, window, cx| window.close_dialog(cx));
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(div().text_color(p.secondary).child(format!(
                "{whom}, with its channels and all that was said there. This cannot be undone, not even by you."
            )))
            .child(div().text_color(p.secondary).child(
                "Friends who are away lose it when they are next online. One who still has version 0.3.0 or an \
                     older one keeps seeing it until they update.",
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().text_color(p.text).child(format!("Type “{}” to be sure:", self.name)))
                    .child(Input::new(&self.typed)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(save)
                    .child(div().flex_1())
                    .child(cancel)
                    .child(delete),
            )
    }
}

/// The page to delete it from.
pub fn delete(server: ServerId, cx: &mut Context<Earlybird>) -> AnyView {
    pages::plain(
        move |app, cx| {
            let delete = Button::new("ask-delete").danger().icon(Icon::new(IconName::Trash)).label("Delete the server");
            let delete =
                delete.on_click(cx.listener(move |app, _, window, cx| confirm_deleting(app, server, window, cx)));
            let about = "It goes away for everyone, with all that was said there. You are asked once more, and can save \
                         a copy first.";
            div()
                .max_w(px(620.))
                .child(head(format!("Delete {}", name_of(app, &server)), about, None, cx))
                .child(div().flex().child(delete))
                .into_any_element()
        },
        cx,
    )
}

pub fn leave(server: ServerId, cx: &mut Context<Earlybird>) -> AnyView {
    pages::plain(
        move |app, cx| {
            let name = name_of(app, &server);
            let (about, button) = if may_leave(app, &server) {
                let leave = Button::new("leave-server").danger().icon(Icon::new(IconName::LogOut)).label("Leave");
                let leave = leave.on_click(cx.listener(move |_, _, window, cx| confirm_leaving(server, window, cx)));
                ("You stop receiving its messages, and you need a new invite to come back. What you said stays.", leave)
            } else {
                let pick = Button::new("pick-owner").primary().icon(Icon::new(IconName::Crown)).label("Pick an owner");
                let pick = pick.on_click(cx.listener(move |app, _, window, cx| {
                    app.open_page(Place::Server(server, Page::People), window, cx);
                }));
                let about = "You are its only owner. Make someone else an owner first, so that it keeps one. If nobody \
                             needs it any more, you can delete it instead.";
                (about, pick)
            };
            div()
                .max_w(px(620.))
                .child(head(format!("Leave {name}"), about, None, cx))
                .child(div().flex().child(button))
                .into_any_element()
        },
        cx,
    )
}
