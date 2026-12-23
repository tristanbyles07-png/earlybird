//! The window's state and what the person can do in it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use anyhow::Result;
use earlybird_core::{ChannelKind, EventId, Key, Node, ServerId, now_ms};
use earlybird_net::{Client, Reach, Update};
use gpui_kit::component::WindowExt;
use gpui_kit::component::input::{Escape, InputEvent, InputState, MoveUp, Position, TextareaState};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::format::hex;
use crate::model::{self, Row};
use crate::voice::Call;
use crate::{
    NextChannel, OpenSettings, PreviousChannel, QuickSwitch, ToggleDeafen, ToggleMembers, ToggleMute, ToggleShare,
};
use crate::{chat, dialogs, members, sidebar, theme};

/// Messages loaded at first, and added by "Show earlier messages".
const PAGE: usize = 300;

pub struct Earlybird {
    pub client: Rc<Client>,
    pub data_dir: PathBuf,
    pub reach: Reach,
    /// What is on screen.
    pub server: Option<ServerId>,
    pub channel: Option<EventId>,
    last_channel: HashMap<ServerId, EventId>,
    /// Servers we were in when the screen was last drawn, so losing one can be said out loud.
    member_of: HashMap<ServerId, String>,
    pub rows: Vec<Row>,
    pub list: ListState,
    limit: usize,
    pub composer: Entity<TextareaState>,
    pub name_input: Entity<InputState>,
    pub editing: Option<EventId>,
    pub replying: Option<EventId>,
    pub show_members: bool,
    pub dark: bool,
    /// The voice call we are in, if any.
    pub call: Option<Call>,
    /// Kept from one call to the next.
    pub muted: bool,
    pub deafened: bool,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
    _listen: Task<()>,
}

/// When we last saw a channel, so later messages count as unread.
fn read_up_to(node: &Node, server: &ServerId, channel: &EventId) -> u64 {
    let stored = |key: String| node.setting(&key).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    stored(format!("read/{}", hex(channel))).max(stored(format!("joined/{}", hex(server))))
}

pub fn unread(node: &Node, server: &ServerId, channel: &EventId) -> usize {
    let after = read_up_to(node, server, channel);
    let me = node.me();
    node.server(server)
        .map_or(0, |s| s.messages(channel).iter().rev().take_while(|m| m.ts > after).filter(|m| m.author != me).count())
}

impl Earlybird {
    pub fn new(client: Client, data_dir: PathBuf, reach: Reach, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let client = Rc::new(client);
        let dark = client.node().setting("theme").as_deref() != Some("light");
        theme::apply(dark, cx);
        let composer =
            cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 8).submit_on_enter(true).placeholder("Message"));
        let name_input = cx.new(|cx| InputState::new(window, cx).placeholder("Your name"));
        let subscriptions = vec![
            cx.subscribe_in(&composer, window, |this, _, event, window, cx| {
                if let InputEvent::PressEnter { shift: false, .. } = event {
                    this.submit(window, cx);
                }
            }),
            cx.subscribe_in(&name_input, window, |this, _, event, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.save_first_name(window, cx);
                }
            }),
            cx.observe_window_activation(window, |this, window, cx| this.refresh(window, cx)),
        ];
        let updates = client.updates();
        let listen = cx.spawn_in(window, async move |this, cx| {
            while let Ok(first) = updates.recv().await {
                // Take everything waiting, then redraw once.
                let mut joined = Vec::new();
                let mut next = Some(first);
                while let Some(update) = next {
                    if let Update::Joined(server) = update {
                        joined.push(server);
                    }
                    next = updates.try_recv().ok();
                }
                if this.update_in(cx, |this, window, cx| this.on_updates(joined, window, cx)).is_err() {
                    break;
                }
            }
        });
        let list = ListState::new(0, ListAlignment::Bottom, px(600.));
        list.set_follow_mode(FollowMode::Tail);
        let mut this = Self {
            client,
            data_dir,
            reach,
            server: None,
            channel: None,
            last_channel: HashMap::new(),
            member_of: HashMap::new(),
            rows: Vec::new(),
            list,
            limit: PAGE,
            composer,
            name_input,
            editing: None,
            replying: None,
            show_members: true,
            dark,
            call: None,
            muted: false,
            deafened: false,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
            _listen: listen,
        };
        this.refresh(window, cx);
        if this.client.node().display_name().is_none() {
            this.name_input.update(cx, |s, cx| s.focus(window, cx));
        } else {
            this.focus_composer(window, cx);
        }
        this
    }

    fn on_updates(&mut self, joined: Vec<ServerId>, window: &mut Window, cx: &mut Context<Self>) {
        for server in joined {
            let name = {
                let node = self.client.node();
                let _ = node.set_setting(&format!("joined/{}", hex(&server)), &now_ms().to_string());
                node.server(&server).map(|s| s.name.clone()).unwrap_or_default()
            };
            window.push_notification((NotificationType::Success, SharedString::from(format!("You joined {name}"))), cx);
            self.select_server(server, window, cx);
        }
        self.refresh(window, cx);
    }

    /// Brings the screen up to date with our copy.
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let lost: Vec<String>;
        {
            let node = client.node();
            let mine = node.my_servers();
            lost = self.member_of.iter().filter(|(id, _)| !mine.contains(id)).map(|(_, name)| name.clone()).collect();
            self.member_of = mine.iter().filter_map(|id| Some((*id, node.server(id)?.name.clone()))).collect();
            let waiting: Vec<_> =
                node.pending_invites().iter().map(|i| i.server).filter(|s| !mine.contains(s)).collect();
            if !self.server.is_some_and(|s| mine.contains(&s) || waiting.contains(&s)) {
                self.server = mine.first().or_else(|| waiting.first()).copied();
                self.channel = None;
            }
            // Only text channels can be on screen; voice is joined, not opened.
            let channels: Vec<EventId> = self
                .server
                .and_then(|s| node.server(&s))
                .map_or_else(Vec::new, |s| s.channels_of(ChannelKind::Text).map(|c| c.id).collect());
            if !self.channel.is_some_and(|c| channels.contains(&c)) {
                let remembered = self.server.and_then(|s| self.last_channel.get(&s).copied());
                self.channel = remembered.filter(|c| channels.contains(c)).or_else(|| channels.first().copied());
                self.editing = None;
                self.replying = None;
                self.rows.clear();
                self.list.reset(0);
                self.list.set_follow_mode(FollowMode::Tail);
            }
        }
        for name in lost {
            let message = format!("You are no longer a member of {name}");
            window.push_notification((NotificationType::Warning, SharedString::from(message)), cx);
        }
        self.rebuild_rows();
        self.mark_read(window);
        let name = self
            .server
            .zip(self.channel)
            .and_then(|(s, c)| client.node().server(&s)?.channels.iter().find(|x| x.id == c).map(|x| x.name.clone()));
        let placeholder = name.map_or_else(|| "Message".to_owned(), |n| format!("Message #{n}"));
        self.composer.update(cx, |s, cx| s.set_placeholder(placeholder, window, cx));
        cx.notify();
    }

    fn rebuild_rows(&mut self) {
        let rows = match self.server.zip(self.channel) {
            Some((server, channel)) => {
                let node = self.client.node();
                node.server(&server).map_or_else(Vec::new, |state| model::rows(state, &channel, &node.me(), self.limit))
            }
            None => Vec::new(),
        };
        // Re-measure only what changed, so the scroll position holds.
        let start = self.rows.iter().zip(&rows).take_while(|(a, b)| a == b).count();
        let end = self.rows[start..].iter().rev().zip(rows[start..].iter().rev()).take_while(|(a, b)| a == b).count();
        self.list.splice(start..self.rows.len() - end, rows.len() - start - end);
        self.rows = rows;
    }

    fn mark_read(&self, window: &Window) {
        let Some((server, channel)) = self.server.zip(self.channel) else { return };
        if !window.is_window_active() {
            return;
        }
        let node = self.client.node();
        let latest = node.server(&server).and_then(|s| s.messages(&channel).last()).map_or(0, |m| m.ts);
        if latest > read_up_to(&node, &server, &channel) {
            let _ = node.set_setting(&format!("read/{}", hex(&channel)), &latest.to_string());
        }
    }

    pub fn focus_composer(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.channel.is_some() {
            self.composer.update(cx, |s, cx| s.focus(window, cx));
        } else {
            window.focus(&self.focus, cx);
        }
    }

    fn set_composer(&self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.to_owned();
        self.composer.update(cx, |s, cx| s.set_value(text, window, cx));
    }

    pub fn select_server(&mut self, server: ServerId, window: &mut Window, cx: &mut Context<Self>) {
        if self.server != Some(server) {
            self.server = Some(server);
            self.channel = None;
            self.limit = PAGE;
            self.set_composer("", window, cx);
        }
        self.refresh(window, cx);
        self.focus_composer(window, cx);
    }

    pub fn select_channel(&mut self, channel: EventId, window: &mut Window, cx: &mut Context<Self>) {
        if self.channel != Some(channel) {
            self.channel = Some(channel);
            if let Some(server) = self.server {
                self.last_channel.insert(server, channel);
            }
            self.limit = PAGE;
            self.editing = None;
            self.replying = None;
            self.set_composer("", window, cx);
            self.rows.clear();
            self.list.reset(0);
            self.list.set_follow_mode(FollowMode::Tail);
        }
        self.refresh(window, cx);
        self.focus_composer(window, cx);
    }

    /// Moves to the channel above or below.
    fn step_channel(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(server) = self.server else { return };
        let next = {
            let node = self.client.node();
            let Some(state) = node.server(&server) else { return };
            let channels: Vec<EventId> = state.channels_of(ChannelKind::Text).map(|c| c.id).collect();
            let count = channels.len() as isize;
            let at = channels.iter().position(|c| Some(*c) == self.channel).unwrap_or(0) as isize;
            (count > 0).then(|| channels[(at + by).rem_euclid(count) as usize])
        };
        if let Some(channel) = next {
            self.select_channel(channel, window, cx);
        }
    }

    /// Shows a failure to the person. Returns whether it worked.
    pub fn report(&mut self, result: Result<()>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let worked = result.is_ok();
        if let Err(error) = result {
            window.push_notification((NotificationType::Error, SharedString::from(format!("{error:#}"))), cx);
        }
        self.refresh(window, cx);
        worked
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).value().trim().to_owned();
        let Some((server, channel)) = self.server.zip(self.channel) else { return };
        if text.is_empty() {
            return;
        }
        let (editing, replying) = (self.editing, self.replying);
        let result = self.client.act(server, |node| match editing {
            Some(target) => node.edit(server, target, &text),
            None => node.post(server, channel, &text, replying),
        });
        if result.is_ok() {
            self.editing = None;
            self.replying = None;
            self.set_composer("", window, cx);
        }
        if self.report(result, window, cx) && editing.is_none() {
            self.list.scroll_to_end();
        }
    }

    pub fn start_edit(&mut self, id: EventId, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.server.and_then(|s| Some(self.client.node().server(&s)?.message(&id)?.text.clone()));
        if let Some(text) = text {
            self.editing = Some(id);
            self.replying = None;
            self.set_composer(&text, window, cx);
            // A multi-line box puts the caret at the start; edit from the end instead.
            let end = Position::new(text.matches('\n').count() as u32, u32::MAX);
            self.composer.update(cx, |s, cx| s.set_cursor_position(end, window, cx));
            self.focus_composer(window, cx);
            cx.notify();
        }
    }

    pub fn start_reply(&mut self, id: EventId, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.take().is_some() {
            self.set_composer("", window, cx);
        }
        self.replying = Some(id);
        self.focus_composer(window, cx);
        cx.notify();
    }

    /// Leaves editing or replying. False if we were doing neither.
    pub fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let was_editing = self.editing.take().is_some();
        if was_editing {
            self.set_composer("", window, cx);
        }
        let was_replying = self.replying.take().is_some();
        cx.notify();
        was_editing || was_replying
    }

    /// Up in an empty box edits your newest message.
    pub fn on_up(&mut self, _: &MoveUp, window: &mut Window, cx: &mut Context<Self>) {
        if !self.composer.read(cx).value().is_empty() {
            return;
        }
        let mine = self.rows.iter().rev().find_map(|row| match row {
            Row::Message(m) if m.mine => Some(m.id),
            _ => None,
        });
        if let Some(id) = mine {
            self.start_edit(id, window, cx);
            cx.stop_propagation();
        }
    }

    pub fn on_escape(&mut self, _: &Escape, window: &mut Window, cx: &mut Context<Self>) {
        if self.cancel(window, cx) {
            cx.stop_propagation();
        }
    }

    pub fn react(&mut self, id: EventId, emoji: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(server) = self.server else { return };
        let result = self.client.act(server, |node| node.toggle_reaction(server, id, emoji));
        self.report(result, window, cx);
    }

    pub fn delete(&mut self, id: EventId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(server) = self.server else { return };
        let result = self.client.act(server, |node| node.delete(server, id));
        self.report(result, window, cx);
    }

    pub fn load_earlier(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.limit += PAGE;
        self.refresh(window, cx);
    }

    pub fn save_name(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let result = self.client.set_display_name(name);
        self.report(result, window, cx)
    }

    pub fn save_first_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name_input.read(cx).value().to_string();
        if self.save_name(&name, window, cx) {
            window.focus(&self.focus, cx);
        }
    }

    pub fn create_server(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let result = self.client.create_server(name);
        match result {
            Ok(server) => {
                self.select_server(server, window, cx);
                true
            }
            Err(error) => self.report(Err(error), window, cx),
        }
    }

    pub fn join(&mut self, code: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let result = self.client.join(code);
        match result {
            Ok(server) => {
                self.select_server(server, window, cx);
                true
            }
            Err(error) => self.report(Err(error), window, cx),
        }
    }

    pub fn cancel_join(&mut self, server: ServerId, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.client.node().cancel_join(server);
        self.report(result, window, cx);
    }

    pub fn create_channel(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(server) = self.server else { return false };
        let name = name.trim().to_lowercase().replace(' ', "-");
        let mut made = None;
        let result = self.client.act(server, |node| {
            let event = node.create_channel(server, &name)?;
            made = Some(event.id());
            Ok(event)
        });
        let worked = self.report(result, window, cx);
        if let Some(channel) = made {
            self.select_channel(channel, window, cx);
        }
        worked
    }

    pub fn remove_member(
        &mut self,
        server: ServerId,
        member: Key,
        ban: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = self.client.act(server, |node| node.remove_member(server, member, ban));
        self.report(result, window, cx);
    }

    pub fn unban(&mut self, server: ServerId, member: Key, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.client.act(server, |node| node.unban(server, member));
        self.report(result, window, cx);
    }

    pub fn set_admin(
        &mut self,
        server: ServerId,
        member: Key,
        admin: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = self.client.act(server, |node| node.set_admin(server, member, admin));
        self.report(result, window, cx);
    }

    pub fn leave(&mut self, server: ServerId, window: &mut Window, cx: &mut Context<Self>) {
        // Leaving on purpose needs no warning.
        self.member_of.remove(&server);
        let result = self.client.act(server, |node| node.leave(server));
        self.report(result, window, cx);
    }

    pub fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dark = !self.dark;
        theme::apply(self.dark, cx);
        let result = self.client.node().set_setting("theme", if self.dark { "dark" } else { "light" });
        self.report(result, window, cx);
    }

    pub fn toggle_members(&mut self, cx: &mut Context<Self>) {
        self.show_members = !self.show_members;
        cx.notify();
    }
}

impl Render for Earlybird {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        let named = self.client.node().display_name().is_some();
        let body = if named {
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .child(sidebar::rail(self, cx))
                .when_some(self.server, |this, server| this.child(sidebar::channels(self, server, cx)))
                .child(chat::view(self, cx))
                .when_some(self.server.filter(|_| self.show_members), |this, server| {
                    this.child(members::panel(self, server, cx))
                })
                .into_any_element()
        } else {
            dialogs::welcome(self, cx)
        };
        div()
            .key_context("Earlybird")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &QuickSwitch, window, cx| dialogs::quick_switch(this, window, cx)))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| dialogs::settings(this, window, cx)))
            .on_action(cx.listener(|this, _: &ToggleMembers, _, cx| this.toggle_members(cx)))
            .on_action(cx.listener(|this, _: &NextChannel, window, cx| this.step_channel(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousChannel, window, cx| this.step_channel(-1, window, cx)))
            .on_action(cx.listener(|this, _: &ToggleMute, _, cx| this.toggle_mute(cx)))
            .on_action(cx.listener(|this, _: &ToggleDeafen, _, cx| this.toggle_deafen(cx)))
            .on_action(cx.listener(|this, _: &ToggleShare, window, cx| this.toggle_share(window, cx)))
            .size_full()
            .flex()
            .flex_col()
            .bg(p.bg)
            .text_color(p.text)
            .text_size(px(14.))
            .child(sidebar::top_bar(self, cx))
            .child(body)
    }
}
