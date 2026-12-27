//! Several conversations side by side, each in the colours of its server. The first is that of the window itself. Each of
//! the others is an `Earlybird` of its own, as in a window of its own, so what is written in one stays there.

use earlybird_core::{ChannelKind, EventId, ServerId};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Icon, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::line::{self, Shape};
use crate::app::Earlybird;
use crate::binds::{Does, hint};
use crate::design::Design;
use crate::ease::Reachable;
use crate::format::{hex, unhex};
use crate::popout::Main;
use crate::sidebar::{self, tool};
use crate::skies::wire::{Seat, Wire, wire};
use crate::theme::{coloured, palette, within};
use crate::{dialogs, menus, talks, voice};

/// The setting with those beside the first.
const BESIDE: &str = "simple/beside";
/// How many there can be, with the first.
const MOST: usize = 6;
/// How narrow a column may get. With more of them than fit, they scroll sideways.
const NARROW: f32 = 320.;
/// How wide the column with the voice channel is, and how large its birds are.
const VOICE: f32 = 156.;
const BIRD: f32 = 76.;
/// Tells its birds apart from others.
const HERE: usize = 40_000;

pub type Place = (ServerId, EventId);

/// One beside the first.
pub struct Column {
    pub place: Place,
    pub app: Entity<Earlybird>,
}

/// Lists everything there is to open beside what is open.
pub fn pick(app: &mut Earlybird, window: &mut Window, cx: &mut Context<Earlybird>) {
    if app.design == Design::Simple && app.server.is_some() {
        dialogs::find_beside(app, window, cx);
    }
}

impl Earlybird {
    /// Whether this is one of those beside the first.
    pub fn is_column(&self) -> bool {
        self.main.as_ref().is_some_and(Main::is_column)
    }

    /// Whether this is in the main window, beside what that shows itself.
    pub fn is_inside(&self) -> bool {
        self.main.as_ref().is_some_and(Main::is_inside)
    }

    pub fn is_side_by_side(&self) -> bool {
        self.design == Design::Simple && self.main.is_none() && self.server.is_some() && !self.simple.columns.is_empty()
    }

    /// Whether they are on screen now.
    fn columns_shown(&self) -> bool {
        self.is_side_by_side() && !self.hidden && self.pages.is_none() && !self.on_stage()
    }

    /// The conversations beside the first and at the edge, if they are on screen.
    pub fn read_beside(&self) -> Vec<Place> {
        let shown = self.columns_shown();
        let columns = self.simple.columns.iter().filter(|_| shown).map(|column| column.place);
        columns.chain(self.read_aside()).collect()
    }

    /// Goes to a conversation, or opens it beside this one if Ctrl is held.
    pub fn go_or_beside(
        &mut self,
        server: ServerId,
        channel: EventId,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.modifiers().control && self.design == Design::Simple {
            self.open_beside(server, channel, window, cx);
        } else {
            self.open_channel(server, channel, window, cx);
        }
    }

    /// Opens a conversation beside those that are open. Goes to it if it is one of them.
    pub fn open_beside(&mut self, server: ServerId, channel: EventId, window: &mut Window, cx: &mut Context<Self>) {
        if self.in_main(cx, move |app, window, cx| app.open_beside(server, channel, window, cx)) {
            return;
        }
        self.simple.open = false;
        if self.server.is_none() || self.design != Design::Simple || !crate::chat::is_ours(self, &server) {
            return self.open_channel(server, channel, window, cx);
        }
        self.leave_page(None, window, cx);
        self.clear_stage();
        if self.go_to_column((server, channel), window, cx) {
            return cx.notify();
        }
        if self.simple.columns.len() + 1 >= MOST {
            let words = format!("{MOST} are as many as can be side by side. Close one first.");
            return window.push_notification(Notification::info(words), cx);
        }
        self.add_column((server, channel), window, cx);
        self.note_columns();
        self.refresh(window, cx);
        let last = self.simple.columns.len();
        self.simple.across.scroll_to_item(last);
        self.go_to_column((server, channel), window, cx);
    }

    fn add_column(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        let main = Main::column(cx.weak_entity(), window.window_handle());
        let (client, data_dir, reach) = (self.client.clone(), self.data_dir.clone(), self.reach);
        let app = cx.new(|cx| Self::beside_main(client, data_dir, reach, main, place, window, cx));
        self.simple.columns.push(Column { place, app });
    }

    /// Takes the keyboard to where one writes in one that is open. False if it is not.
    pub fn go_to_column(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.server.is_none() {
            return false;
        }
        if self.server.zip(self.channel) == Some(place) {
            self.focus_composer(window, cx);
            return true;
        }
        let Some(at) = self.simple.columns.iter().position(|column| column.place == place) else { return false };
        if !self.is_side_by_side() {
            return false;
        }
        self.simple.across.scroll_to_item(at + 1);
        let app = self.simple.columns[at].app.clone();
        // Not now: this may come from something in it.
        window.defer(cx, move |window, cx| app.update(cx, |app, cx| app.focus_composer(window, cx)));
        true
    }

    /// Closes the column that this is. The first one makes way for the next.
    pub fn close_column(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_column() {
            let Some(place) = self.server.zip(self.channel) else { return };
            self.keep_half_written(cx);
            self.tell_main(cx, move |app, window, cx| {
                app.simple.columns.retain(|column| column.place != place);
                app.note_columns();
                app.refresh(window, cx);
                app.focus_composer(window, cx);
            });
            return;
        }
        if self.simple.columns.is_empty() {
            return;
        }
        let next = self.simple.columns.remove(0);
        next.app.update(cx, |app, cx| app.keep_half_written(cx));
        self.note_columns();
        self.open_channel(next.place.0, next.place.1, window, cx);
    }

    /// Forgets those that are gone, or that are open as the first now.
    pub fn keep_columns(&mut self, cx: &mut Context<Self>) {
        let first = self.server.zip(self.channel);
        let before = self.simple.columns.len();
        let client = self.client.clone();
        self.simple.columns.retain(|column| {
            let gone = !crate::popout::is_there(&client.node(), &column.place);
            if !gone && Some(column.place) == first {
                column.app.update(cx, |app, cx| app.keep_half_written(cx));
            }
            !gone && Some(column.place) != first
        });
        if self.simple.columns.len() != before {
            self.note_columns();
        }
        let shown = self.columns_shown();
        for column in &self.simple.columns {
            column.app.update(cx, |app, _| app.hidden = !shown);
        }
    }

    fn note_columns(&self) {
        let places =
            self.simple.columns.iter().map(|Column { place, .. }| format!("{}/{}", hex(&place.0), hex(&place.1)));
        let _ = self.client.node().set_setting(BESIDE, &places.collect::<Vec<_>>().join(" "));
    }

    /// Opens those that were open when Earlybird was closed.
    pub fn restore_columns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let kept = self.client.node().setting(BESIDE).unwrap_or_default();
        let places = kept.split(' ').filter_map(|place| {
            let (server, channel) = place.split_once('/')?;
            Some((unhex(server)?, unhex(channel)?))
        });
        for place in places.take(MOST - 1).collect::<Vec<_>>() {
            let there = crate::popout::is_there(&self.client.node(), &place);
            if there && self.server.zip(self.channel) != Some(place) {
                self.add_column(place, window, cx);
            }
        }
        if !self.simple.columns.is_empty() {
            self.keep_columns(cx);
        }
    }

    /// Takes the keyboard on from a column, or from the first of them, to the one beside it. False if there is none.
    pub fn leave_column(
        &mut self,
        from: Option<Place>,
        back: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.is_side_by_side() {
            return false;
        }
        let at = from.and_then(|from| self.simple.columns.iter().position(|column| column.place == from));
        let next = match (at, back) {
            (None, false) => Some(0),
            (None, true) => return false,
            (Some(at), false) => Some(at + 1),
            (Some(at), true) => at.checked_sub(1),
        };
        match next.map(|next| self.simple.columns.get(next)) {
            Some(Some(column)) => {
                let place = column.place;
                self.go_to_column(place, window, cx)
            }
            // Past the last one is the list, or whatever is first.
            Some(None) => {
                window.focus(&self.regions.members, cx);
                self.next_part(false, window, cx);
                true
            }
            None => {
                self.focus_composer(window, cx);
                true
            }
        }
    }

    /// One of those beside the first, in the window they share.
    pub fn as_column(&self, server: ServerId, cx: &mut Context<Self>) -> AnyElement {
        line::talk(self, server, Shape::Column, cx)
    }
}

/// The voice channel that matters most here: the one we are in, or the one with the most people.
fn voice_column(app: &Earlybird, server: ServerId, cx: &mut Context<Earlybird>) -> Option<AnyElement> {
    let home = |node: &earlybird_core::Node, id: ServerId| {
        if node.talk(&id).is_some() { talks::home_of(node, &id) } else { Some(id) }
    };
    let ours = app.client.voice().filter(|_| app.client.visiting().is_none());
    let rooms: Vec<(ServerId, EventId, String, String)> = {
        let node = app.client.node();
        let mut servers: Vec<ServerId> = Vec::new();
        let open = std::iter::once(server).chain(app.simple.columns.iter().map(|column| column.place.0));
        for id in ours.iter().map(|spot| spot.server).chain(open.filter_map(|id| home(&node, id))) {
            if !servers.contains(&id) {
                servers.push(id);
            }
        }
        let states = servers.iter().filter_map(|id| node.server(id));
        let rooms = states.flat_map(|state| {
            state.channels_of(ChannelKind::Voice).map(|room| (state.id, room.id, room.name.clone(), state.name.clone()))
        });
        rooms.collect()
    };
    let here = |room: &EventId| ours.as_ref().is_some_and(|spot| spot.channel == *room);
    let people =
        |(server, room, ..): &(ServerId, EventId, String, String)| app.client.voice_members(*server, *room).len();
    let (server, room, name, on) =
        rooms.into_iter().rev().max_by_key(|one| (here(&one.1), people(one))).filter(|one| people(one) > 0)?;
    let here = here(&room);
    let seats: Vec<_> = voice::occupants(app, server, &[(room, name.clone())]).into_iter().flatten().collect();
    let colours = app.page_colours(&server, cx);
    let column = within(colours, || {
        let p = palette(cx);
        let hang = Wire {
            size: BIRD,
            step: VOICE,
            sag: 5.,
            wide: VOICE,
            start: None,
            names: true,
            ink: p.bright,
            sun: 0xFFE9B8,
            gold: p.gold,
            plates: false,
        };
        let birds = seats
            .into_iter()
            .enumerate()
            .map(|(n, person)| wire(app, hang, vec![Seat::in_voice(person)], HERE + n, cx).into_any_element());
        let birds: Vec<_> = birds.collect();
        let label = if here { "Leave" } else { "Join" };
        let button =
            div()
                .id("column-voice")
                .aria_label(format!("{label} {name}"))
                .test_support()
                .flex_none()
                .m_3()
                .h(px(42.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(13.))
                .cursor_pointer()
                .reachable(cx)
                .text_size(px(15.))
                .font_weight(FontWeight::BOLD)
                .map(|this| {
                    if here { this.bg(p.field).text_color(p.bright) } else { this.bg(p.accent).text_color(p.on_accent) }
                })
                .hover(|s| s.opacity(0.9))
                .child(label)
                .on_click(cx.listener(move |app, _, window, cx| {
                    if here { app.leave_voice(window, cx) } else { app.join_voice(server, room, window, cx) }
                }));
        let head = div()
            .id("column-room")
            .flex_none()
            .px_4()
            .py(px(10.))
            .child(
                div()
                    .truncate()
                    .text_size(px(21.))
                    .line_height(px(28.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(p.bright)
                    .child(name.clone()),
            )
            .child(div().truncate().text_size(px(13.)).text_color(p.secondary).child(on));
        div()
            .flex_none()
            .w(px(VOICE))
            .h_full()
            .flex()
            .flex_col()
            .bg(p.sidebar)
            .child(menus::on_room(head, server, room, cx))
            .child(div().id("column-birds").flex_1().min_h_0().overflow_y_scroll().pt_2().children(birds))
            .child(button)
    });
    Some(coloured(colours, column).into_any_element())
}

/// Servers and people down the side, where the list does not stay.
fn rail(app: &Earlybird, cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    let list = tool("all-places", IconName::Menu, hint("All places", Does::Places, cx))
        .text_color(p.secondary)
        .on_click(cx.listener(|app, _, window, cx| app.toggle_list(window, cx)));
    let own = sidebar::own_face(app, cx);
    div()
        .flex_none()
        .w(px(sidebar::RAIL))
        .h_full()
        .flex()
        .flex_col()
        .items_center()
        .bg(p.rail)
        .child(div().flex_none().py_1().child(list))
        .child(div().flex_1().min_h_0().child(app.parts.rail(&app.regions, cx)))
        .child(div().flex_none().py_3().child(own))
        .into_any_element()
}

/// All of them, with the servers on one side unless the list stays there.
pub fn view(app: &Earlybird, server: ServerId, cx: &mut Context<Earlybird>) -> Div {
    let p = palette(cx);
    let rail = (!app.list_stays()).then(|| rail(app, cx));
    let column = |inside: AnyElement| {
        div().h_full().flex().flex_grow(1.).flex_shrink_0().flex_basis(px(NARROW)).min_w(px(NARROW)).child(inside)
    };
    let first = column(line::talk(app, server, Shape::Column, cx));
    let others = app.simple.columns.iter().map(|one| column(one.app.clone().into_any_element()));
    let columns = div()
        .id("columns")
        .test_support()
        .flex_1()
        .min_h_0()
        .flex()
        .gap(px(2.))
        .overflow_x_scroll()
        .track_scroll(&app.simple.across)
        .child(first)
        .children(others);
    let strip = app.is_bare().then(|| voice::strip(app, cx)).flatten();
    let strip = strip.map(|strip| div().flex_none().p_2().child(strip));
    let empty = Icon::new(IconName::Plus).size(px(18.)).text_color(p.muted);
    let more = div()
        .id("another-column")
        .aria_label("Open another beside these")
        .test_support()
        .flex_none()
        .w(px(34.))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .reachable(cx)
        .hover(|s| s.bg(p.hover))
        .child(empty)
        .on_click(cx.listener(|app, _, window, cx| pick(app, window, cx)));
    let right = div().flex_1().min_h_0().flex().gap(px(2.)).children(voice_column(app, server, cx));
    let right = right.child(div().flex_1().min_w_0().h_full().flex().child(columns)).child(more);
    div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .bg(p.rail)
        .children(rail)
        .child(div().flex_1().min_w_0().h_full().flex().flex_col().child(right).children(strip))
}
