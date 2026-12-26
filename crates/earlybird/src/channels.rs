//! Looking after channels: adding, renaming and removing them, private ones for some roles, threads, and channels that
//! open for an event.

use std::collections::BTreeSet;

use earlybird_core::{Channel, ChannelKind, EventId, Node, Power, ServerId, ServerState, now_ms};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Icon, Selectable, Sizable, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::{Earlybird, tagged, unread};
use crate::design::{corner, letters};
use crate::dialogs;
use crate::ease::Reachable;
use crate::format::moment;
use crate::hush;
use crate::menus;
use crate::profile::small_heading;
use crate::roles;
use crate::sidebar::{count_badge, tag_badge, tool};
use crate::theme::palette;

/// Channel names are written like this everywhere.
pub fn neat(name: &str, voice: bool) -> String {
    if voice { name.trim().to_owned() } else { name.trim().to_lowercase().replace(' ', "-") }
}

/// What stands before a channel's name.
pub fn icon_of(channel: &Channel) -> IconName {
    match (channel.kind, channel.gathering) {
        (ChannelKind::Thread, _) => IconName::MessagesSquare,
        (_, Some(_)) => IconName::CalendarClock,
        (ChannelKind::Voice, _) => IconName::Volume2,
        (ChannelKind::Text, _) => IconName::Hash,
    }
}

/// How long a channel that was for an event stays in the list, for a last look.
const AFTER_MS: u64 = 24 * 60 * 60 * 1000;

/// The channels to write in that are shown beside a server, each followed by its threads that matter now. The rest
/// are a search away.
pub fn listed<'a>(node: &Node, state: &'a ServerState, open: Option<EventId>) -> Vec<&'a Channel> {
    let now = now_ms();
    let current = |channel: &Channel| {
        let hours = state.hours_of(channel);
        hours.is_none_or(|(from, to)| (from..to.saturating_add(AFTER_MS)).contains(&now)) || open == Some(channel.id)
    };
    let lively = |thread: &Channel| {
        let newest = state.messages(&thread.id).last().map(|m| m.ts);
        let newest = newest.or_else(|| Some(state.message(&thread.from?.1)?.ts)).unwrap_or(0);
        open == Some(thread.id) || newest + AFTER_MS > now || unread(node, &state.id, &thread.id) > 0
    };
    let threads_in = |channel: EventId| {
        let threads = state.channels_of(ChannelKind::Thread);
        threads.filter(move |t| t.from.is_some_and(|(from, _)| from == channel)).filter(|t| lively(t))
    };
    let channels = state.channels_of(ChannelKind::Text).filter(|c| current(c));
    channels.flat_map(|c| std::iter::once(c).chain(threads_in(c.id))).collect()
}

/// The voice channels shown beside a server. One for an event stays while anyone is in it.
pub fn rooms(state: &ServerState, occupied: impl Fn(&EventId) -> bool) -> Vec<&Channel> {
    let now = now_ms();
    state.channels_of(ChannelKind::Voice).filter(|c| state.is_open(c, now) || occupied(&c.id)).collect()
}

/// The voice channels made for an event that someone is in.
pub fn rooms_in_use(app: &Earlybird, server: ServerId) -> Vec<EventId> {
    let rooms: Vec<EventId> = {
        let node = app.client.node();
        let state = node.server(&server);
        let rooms = |s: &ServerState| {
            s.channels_of(ChannelKind::Voice).filter(|c| c.gathering.is_some()).map(|c| c.id).collect()
        };
        state.map_or_else(Vec::new, rooms)
    };
    let ours = app.client.voice().filter(|v| v.server == server).map(|v| v.channel);
    rooms.into_iter().filter(|id| ours == Some(*id) || !app.client.voice_members(server, *id).is_empty()).collect()
}

/// How much is new on a server, in what is listed.
pub fn news(node: &Node, state: &ServerState) -> usize {
    listed(node, state, None).into_iter().map(|c| hush::news(node, &state.id, &c.id)).sum()
}

/// Why nobody can write in a channel now, if that is so.
pub fn closed(state: &ServerState, channel: &Channel) -> Option<String> {
    let now = now_ms();
    let (from, _) = state.hours_of(channel).filter(|_| !state.is_open(channel, now))?;
    let planned = state.scheduled.iter().find(|one| Some(one.id) == channel.gathering);
    Some(match planned {
        Some(one) if from > now => {
            format!("This opens {}, a little before {} starts.", moment(from), one.plan.name)
        }
        Some(one) => format!("{} is over. What was said stays.", one.plan.name),
        None => "The event this was for is off. What was said stays.".into(),
    })
}

struct NewChannel {
    app: Entity<Earlybird>,
    server: ServerId,
    name: Entity<InputState>,
    voice: bool,
    /// Who can see it. Nobody in particular: everyone.
    roles: BTreeSet<EventId>,
    problem: Option<SharedString>,
    _enter: Subscription,
}

/// Asks what channel to add to the server on screen.
pub fn create(app: &Earlybird, voice: bool, window: &mut Window, cx: &mut Context<Earlybird>) {
    // A group shown with a server may be what is open.
    let Some(server) = app.beside() else { return };
    let app = cx.entity();
    let form = cx.new(|cx| {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("channel-name"));
        dialogs::focus_later(&name, window, cx);
        let enter = cx.subscribe_in(&name, window, |this: &mut NewChannel, _, event, window, cx| {
            if let InputEvent::PressEnter { .. } = event {
                this.add(window, cx);
            }
        });
        NewChannel { app, server, name, voice, roles: BTreeSet::new(), problem: None, _enter: enter }
    });
    window.open_dialog(cx, move |dialog, _, _| dialog.title("Add a channel").w(px(460.)).child(form.clone()));
}

impl NewChannel {
    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = neat(&self.name.read(cx).value(), self.voice);
        let (server, voice) = (self.server, self.voice);
        let roles: Vec<EventId> = self.roles.iter().copied().filter(|_| !voice).collect();
        let client = self.app.read(cx).client.clone();
        let result = if roles.is_empty() {
            let mut made = None;
            let result = client.act(server, |node| {
                let event =
                    if voice { node.create_voice_channel(server, &name) } else { node.create_channel(server, &name) }?;
                made = Some(event.id());
                Ok(event)
            });
            result.map(|()| (server, made.filter(|_| !voice)))
        } else {
            client.arrange(|node| node.start_channel(server, &name, roles)).map(|id| (id, None))
        };
        match result {
            Ok((place, channel)) => {
                window.close_dialog(cx);
                self.app.update(cx, |app, cx| match channel {
                    // Among the settings one stays there.
                    _ if app.pages.is_some() => app.refresh(window, cx),
                    Some(channel) => app.open_channel(place, channel, window, cx),
                    None => app.select_server(place, window, cx),
                });
            }
            Err(error) => self.problem = Some(format!("That did not work: {error:#}.").into()),
        }
        cx.notify();
    }
}

impl Render for NewChannel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let roles: Vec<(EventId, String)> = {
            let app = self.app.read(cx);
            let node = app.client.node();
            let state = node.server(&self.server);
            state.map_or_else(Vec::new, |s| s.roles.iter().map(|r| (r.id, r.info.name.clone())).collect())
        };
        let part = |heading: &'static str, cx: &App| div().flex().flex_col().gap_2().child(small_heading(heading, cx));
        let kinds =
            [(false, "Text", IconName::Hash), (true, "Voice", IconName::Volume2)].map(|(voice, label, icon)| {
                let on = self.voice == voice;
                let button = Button::new(label).small().icon(Icon::new(icon)).label(label).selected(on);
                button.when(on, |this| this.primary()).on_click(cx.listener(move |this, _, _, cx| {
                    this.voice = voice;
                    cx.notify();
                }))
            });
        let everyone = self.roles.is_empty();
        let all = Button::new("everyone").small().label("Everyone").selected(everyone);
        let all = all.when(everyone, |this| this.primary()).on_click(cx.listener(|this, _, _, cx| {
            this.roles.clear();
            cx.notify();
        }));
        let chips: Vec<_> = roles
            .iter()
            .enumerate()
            .map(|(n, (id, name))| {
                let (id, on) = (*id, self.roles.contains(id));
                let button = Button::new(("for", n)).small().label(name.clone()).selected(on);
                button.accessibility_label(format!("For {name}")).when(on, |this| this.primary()).on_click(cx.listener(
                    move |this, _, _, cx| {
                        if !this.roles.remove(&id) {
                            this.roles.insert(id);
                        }
                        cx.notify();
                    },
                ))
            })
            .collect();
        let about = match (roles.is_empty(), everyone) {
            (true, _) => "Make a role first, from the server's menu, to have a channel for some people only.",
            (_, true) => "Everyone in the server can read and write in it.",
            _ => {
                "Only people with one of these roles, and admins, can read it: for the others it is locked, not just \
                 hidden. Someone who gets the role later sees what is said from then on."
            }
        };
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(part("KIND", cx).child(div().flex().gap_2().children(kinds)))
            .child(part("NAME", cx).child(Input::new(&self.name)))
            .when(!self.voice, |this| {
                this.child(
                    part("WHO IT IS FOR", cx)
                        .child(div().flex().flex_wrap().gap_2().child(all).children(chips))
                        .child(div().text_size(letters(12., cx)).text_color(p.muted).child(about)),
                )
            })
            .children(self.problem.clone().map(|problem| div().text_color(p.danger).child(problem)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("cancel").ghost().label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("add-channel")
                            .primary()
                            .label("Add channel")
                            .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
                    ),
            )
    }
}

/// What can be done with the open channel, for the bar above it.
pub fn tools(app: &Earlybird, server: ServerId, cx: &mut Context<Earlybird>) -> Vec<AnyElement> {
    let (private, may, voice_free, threads) = {
        let node = app.client.node();
        match node.talk(&server) {
            Some(talk) => (true, talk.is_channel() && node.may_run(talk), false, false),
            None => {
                let may = roles::may(&node, app.sight, &server, Power::Channels);
                let threads = node.server(&server).is_some_and(|s| s.channels_of(ChannelKind::Thread).next().is_some());
                (false, may, true, threads)
            }
        }
    };
    let mut tools = Vec::new();
    if voice_free && threads {
        let threads = tool("threads", IconName::MessagesSquare, "Threads");
        let threads = threads.on_click(cx.listener(move |_, _, window, cx| list_threads(server, window, cx)));
        tools.push(threads.into_any_element());
    }
    if let Some(channel) = app.channel.filter(|_| may) {
        let more = tool("more-of-channel", IconName::Ellipsis, "Rename or remove the channel");
        // A private channel is a conversation of its own, by the same name.
        let channel = if private { server } else { channel };
        tools.push(menus::more_of_channel(more, server, channel, cx).into_any_element());
    }
    tools
}

/// Asks for another name. Without a channel, `server` is a private channel itself.
pub fn rename(
    app: &Earlybird,
    server: ServerId,
    channel: Option<EventId>,
    window: &mut Window,
    cx: &mut Context<Earlybird>,
) {
    let kind = channel.and_then(|id| Some(app.client.node().server(&server)?.channel(&id)?.kind));
    let voice = kind == Some(ChannelKind::Voice);
    dialogs::form(
        "Rename the channel",
        "Everyone sees the new name.",
        if voice { "Channel name" } else { "channel-name" },
        "Rename",
        move |app, name, window, cx| {
            let name = neat(name, voice);
            let result = match channel {
                Some(channel) => app.client.act(server, |node| node.rename_channel(server, channel, &name)),
                None => app.client.arrange(|node| node.rename_group(server, &name)),
            };
            app.report(result, window, cx)
        },
        window,
        cx,
    );
}

/// Asks once more, then removes a channel of a server. Without one, `server` is a private channel itself.
pub fn confirm_removal(server: ServerId, channel: Option<EventId>, window: &mut Window, cx: &mut Context<Earlybird>) {
    dialogs::confirm(
        "Remove this channel?",
        "It goes away for everyone, with what was said in it and its threads. This cannot be undone.",
        "Remove",
        move |app, window, cx| {
            let result = match channel {
                Some(channel) => app.client.act(server, |node| node.remove_channel(server, channel)),
                None => app.client.arrange(|node| node.close_channel(server)),
            };
            app.report(result, window, cx);
        },
        window,
        cx,
    );
}

/// Starts a thread from a message, or opens the one there is.
pub fn thread_from(app: &mut Earlybird, message: EventId, window: &mut Window, cx: &mut Context<Earlybird>) {
    let Some(server) = app.server else { return };
    let there = app.client.node().server(&server).and_then(|s| s.thread_of(&message)).map(|thread| thread.id);
    if let Some(thread) = there {
        return app.select_channel(thread, window, cx);
    }
    dialogs::form(
        "Start a thread",
        "What follows from this message goes there, out of the way of the rest. Everyone in the server can join in.",
        "What it is about",
        "Start",
        move |app, name, window, cx| {
            let mut made = None;
            let result = app.client.act(server, |node| {
                node.open_thread(server, message, name.trim()).inspect(|event| made = Some(event.id()))
            });
            let worked = app.report(result, window, cx);
            if let Some(thread) = made {
                app.select_channel(thread, window, cx);
            }
            worked
        },
        window,
        cx,
    );
}

/// Every thread on a server, the one with the latest news first.
fn list_threads(server: ServerId, window: &mut Window, cx: &mut Context<Earlybird>) {
    struct Line {
        id: EventId,
        name: String,
        about: String,
        new: usize,
        tagged: bool,
        latest: u64,
    }
    let app = cx.entity();
    window.open_dialog(cx, move |dialog, window, cx| {
        let p = palette(cx);
        let mut lines: Vec<Line> = {
            let node = app.read(cx).client.node();
            let state = node.server(&server);
            let line = |state: &ServerState, thread: &Channel| {
                let said = state.messages(&thread.id);
                let place = thread.from.and_then(|(from, _)| state.channel(&from)).map_or("", |c| c.name.as_str());
                let start = thread.from.and_then(|(_, message)| state.message(&message)).map_or(0, |m| m.ts);
                let latest = said.last().map_or(start, |m| m.ts);
                let count = if said.len() == 1 { "1 message".into() } else { format!("{} messages", said.len()) };
                let about = format!("in #{place} · {count} · {}", moment(latest));
                let new = unread(&node, &server, &thread.id);
                let tagged = tagged(&node, &server, &thread.id);
                Line { id: thread.id, name: thread.name.clone(), about, new, tagged, latest }
            };
            let threads = |s: &ServerState| s.channels_of(ChannelKind::Thread).map(|t| line(s, t)).collect();
            state.map_or_else(Vec::new, threads)
        };
        lines.sort_by_key(|line| std::cmp::Reverse(line.latest));
        let none = lines.is_empty().then(|| div().py_4().text_color(p.muted).child("There are no threads."));
        let rows = lines.into_iter().enumerate().map(|(n, line)| {
            let (app, id) = (app.clone(), line.id);
            div()
                .id(("thread", n))
                .aria_label(format!("Thread {}", line.name))
                .test_support()
                .p_2()
                .flex()
                .items_center()
                .gap_3()
                .rounded(corner(6., cx))
                .cursor_pointer()
                .reachable(cx)
                .hover(|s| s.bg(p.hover))
                .child(Icon::new(IconName::MessagesSquare).size(px(18.)).text_color(p.muted))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().font_weight(FontWeight::SEMIBOLD).text_color(p.bright).child(line.name))
                        .child(div().truncate().text_size(letters(12., cx)).text_color(p.muted).child(line.about)),
                )
                .when(line.tagged, |this| this.child(tag_badge(cx)))
                .when(line.new > 0, |this| this.child(count_badge(line.new, cx)))
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    app.update(cx, |app, cx| {
                        app.open_channel(server, id, window, cx);
                    });
                })
        });
        let height = px(420.).min(window.viewport_size().height - px(200.));
        let list = div().id("thread-list").max_h(height).overflow_y_scroll().children(none).children(rows);
        dialog.title("Threads").w(px(480.)).child(list)
    });
}
