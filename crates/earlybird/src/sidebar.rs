//! The top bar, the list of servers and the list of channels.

use earlybird_core::{ChannelKind, Role, ServerId};
use earlybird_net::Reach;
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, Sizable, TitleBar};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::{Earlybird, unread};
use crate::chat::avatar;
use crate::dialogs;
use crate::format::{colour, initials};
use crate::theme::palette;
use crate::voice;

pub fn tag(text: &'static str, cx: &App) -> Div {
    let p = palette(cx);
    div()
        .px_1()
        .rounded(px(3.))
        .border_1()
        .border_color(p.border)
        .bg(p.surface)
        .text_size(px(10.))
        .text_color(p.secondary)
        .child(text)
}

pub fn dot(online: bool, cx: &App) -> Div {
    let p = palette(cx);
    div().flex_none().size(px(8.)).rounded_full().bg(if online { p.online } else { p.muted })
}

fn count_badge(count: usize, cx: &App) -> Div {
    let p = palette(cx);
    div()
        .flex_none()
        .min_w(px(18.))
        .px_1()
        .rounded_full()
        .flex()
        .justify_center()
        .bg(p.accent)
        .text_color(p.on_accent)
        .text_size(px(11.))
        .font_weight(FontWeight::BOLD)
        .child(if count > 99 { "99+".to_owned() } else { count.to_string() })
}

fn heading(text: &'static str, cx: &App) -> Div {
    div().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(palette(cx).muted).child(text)
}

pub fn top_bar(app: &Earlybird, cx: &mut Context<Earlybird>) -> impl IntoElement + use<> {
    let p = palette(cx);
    let online = app.client.node().known_members().iter().filter(|k| app.client.is_online(k)).count();
    let status = match (app.reach, online) {
        (Reach::ThisComputer, n) => format!("Local test mode · {n} connected"),
        (Reach::Internet, 0) => "No one else is connected".to_owned(),
        (Reach::Internet, 1) => "1 person connected".to_owned(),
        (Reach::Internet, n) => format!("{n} people connected"),
    };
    let theme_icon = if app.dark { IconName::Sun } else { IconName::Moon };
    let named = app.client.node().display_name().is_some();

    TitleBar::new().child(
        div()
            .flex_1()
            .flex()
            .items_center()
            .gap_3()
            .pr_2()
            .child(div().font_weight(FontWeight::BOLD).child("Earlybird"))
            .child(dot(online > 0, cx))
            .child(div().text_size(px(12.)).text_color(p.muted).child(status))
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    // Windows treats the whole bar as a drag handle. Unless the press
                    // is claimed here it moves the window and no button ever clicks.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .when(named, |this| {
                        this.child(
                            Button::new("jump")
                                .icon(Icon::new(IconName::Search))
                                .label("Jump to…   Ctrl K")
                                .small()
                                .on_click(cx.listener(|app, _, window, cx| dialogs::quick_switch(app, window, cx))),
                        )
                    })
                    .child(
                        Button::new("theme")
                            .icon(Icon::new(theme_icon))
                            .tooltip("Light or dark")
                            .ghost()
                            .small()
                            .on_click(cx.listener(|app, _, window, cx| app.toggle_theme(window, cx))),
                    )
                    .when(named && app.server.is_some(), |this| {
                        this.child(
                            Button::new("members")
                                .icon(Icon::new(IconName::Users))
                                .tooltip("Members (Ctrl+U)")
                                .ghost()
                                .small()
                                .on_click(cx.listener(|app, _, _, cx| app.toggle_members(cx))),
                        )
                    }),
            ),
    )
}

pub fn rail(app: &Earlybird, cx: &mut Context<Earlybird>) -> impl IntoElement + use<> {
    let p = palette(cx);
    let (servers, waiting) = {
        let node = app.client.node();
        let mine = node.my_servers();
        let servers: Vec<(ServerId, String, usize)> = mine
            .iter()
            .filter_map(|id| {
                let state = node.server(id)?;
                let new = state.channels_of(ChannelKind::Text).map(|c| unread(&node, id, &c.id)).sum();
                Some((*id, state.name.clone(), new))
            })
            .collect();
        let waiting: Vec<ServerId> =
            node.pending_invites().iter().map(|i| i.server).filter(|s| !mine.contains(s)).collect();
        (servers, waiting)
    };

    let entry = |index: usize, id: ServerId, cx: &mut Context<Earlybird>| {
        let active = app.server == Some(id);
        div()
            .id(("server", index))
            .mx_2()
            .px_2()
            .py_1()
            .flex()
            .items_center()
            .gap_2()
            .rounded(px(6.))
            .border_1()
            .border_color(if active { p.strong_border } else { transparent_black() })
            .when(active, |this| this.bg(p.active))
            .cursor_pointer()
            .hover(|s| s.bg(p.hover))
            .on_click(cx.listener(move |app, _, window, cx| app.select_server(id, window, cx)))
    };
    let square = || div().flex_none().size(px(34.)).rounded(px(6.)).flex().items_center().justify_center();

    let mut list = div().id("servers").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().gap_1();
    for (index, (id, name, new)) in servers.iter().enumerate() {
        list = list.child(
            entry(index, *id, cx)
                .aria_label(format!("Server {name}"))
                .test_support()
                .child(
                    square()
                        .bg(colour(id))
                        .text_color(rgb(0xFFFFFF))
                        .font_weight(FontWeight::BOLD)
                        .child(initials(name)),
                )
                .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                .when(*new > 0, |this| this.child(count_badge(*new, cx))),
        );
    }
    for (index, id) in waiting.iter().enumerate() {
        list = list.child(
            entry(servers.len() + index, *id, cx)
                .child(square().bg(p.surface).child(Icon::new(IconName::Hourglass).text_color(p.muted)))
                .child(div().flex_1().text_color(p.muted).child("Joining…")),
        );
    }

    div()
        .w(px(212.))
        .flex_none()
        .flex()
        .flex_col()
        .bg(p.rail)
        .border_r_1()
        .border_color(p.border)
        .child(div().px_4().py_3().child(heading("SERVERS", cx)))
        .child(list)
        .child(
            div().p_2().border_t_1().border_color(p.border).child(
                Button::new("add")
                    .icon(Icon::new(IconName::Plus))
                    .label("Create or join")
                    .ghost()
                    .w_full()
                    .on_click(cx.listener(|_, _, window, cx| dialogs::add(window, cx))),
            ),
        )
}

pub fn channels(app: &Earlybird, server: ServerId, cx: &mut Context<Earlybird>) -> impl IntoElement + use<> {
    let p = palette(cx);
    // Built first: it reads our copy too, and only one reader fits at a time.
    let call = voice::panel(app, cx);
    let node = app.client.node();
    let column = div().w(px(232.)).flex_none().flex().flex_col().bg(p.sidebar).border_r_1().border_color(p.border);
    let me = node.me();
    let Some(state) = node.server(&server).filter(|s| s.members.contains_key(&me)) else {
        return column.child(div().flex_1()).children(call);
    };
    let admin = state.role_of(&me) >= Some(Role::Admin);
    let members = state.members.len();
    let title = state.name.clone();
    let my_name = state.name_of(&me);
    let rows: Vec<_> =
        state.channels_of(ChannelKind::Text).map(|c| (c.id, c.name.clone(), unread(&node, &server, &c.id))).collect();
    let rooms: Vec<_> = state.channels_of(ChannelKind::Voice).map(|c| (c.id, c.name.clone())).collect();
    drop(node);

    let mut list = div().id("channels").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().gap(px(1.));
    for (index, (id, name, new)) in rows.into_iter().enumerate() {
        let active = app.channel == Some(id);
        list = list.child(
            div()
                .id(("channel", index))
                .aria_label(format!("Channel {name}"))
                .test_support()
                .mx_2()
                .px_2()
                .py(px(5.))
                .flex()
                .items_center()
                .gap_2()
                .rounded(px(4.))
                .cursor_pointer()
                .text_color(if active || new > 0 { p.text } else { p.secondary })
                .when(new > 0, |this| this.font_weight(FontWeight::BOLD))
                .when(active, |this| this.bg(p.active))
                .hover(|s| s.bg(p.hover))
                .on_click(cx.listener(move |app, _, window, cx| app.select_channel(id, window, cx)))
                .child(div().text_color(p.muted).child("#"))
                .child(div().flex_1().min_w_0().truncate().child(name))
                .when(new > 0, |this| this.child(count_badge(new, cx))),
        );
    }
    // Admins see the heading even with no voice channel, so they can add one.
    if admin || !rooms.is_empty() {
        list = list.child(
            div().px_4().pt_3().pb_1().flex().items_center().justify_between().child(heading("VOICE", cx)).when(
                admin,
                |this| {
                    this.child(
                        Button::new("new-voice-channel")
                            .icon(Icon::new(IconName::Plus))
                            .tooltip("Add a voice channel")
                            .accessibility_label("Add a voice channel")
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(|_, _, window, cx| dialogs::create_voice_channel(window, cx))),
                    )
                },
            ),
        );
        list = list.children(voice::channel_rows(app, server, rooms, cx));
    }

    column
        .child(
            div()
                .h(px(56.))
                .flex_none()
                .px_4()
                .flex()
                .flex_col()
                .justify_center()
                .border_b_1()
                .border_color(p.border)
                .child(div().font_weight(FontWeight::SEMIBOLD).truncate().child(title))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child(format!("Peer to peer · {members} {}", if members == 1 { "member" } else { "members" })),
                ),
        )
        .child(div().px_4().py_2().flex().items_center().justify_between().child(heading("CHANNELS", cx)).when(
            admin,
            |this| {
                this.child(
                    Button::new("new-channel")
                        .icon(Icon::new(IconName::Plus))
                        .tooltip("Add a channel")
                        .ghost()
                        .xsmall()
                        .on_click(cx.listener(|_, _, window, cx| dialogs::create_channel(window, cx))),
                )
            },
        ))
        .child(list)
        .child(
            div().px_2().pb_2().child(
                Button::new("invite")
                    .icon(Icon::new(IconName::UserPlus))
                    .label("Invite people")
                    .w_full()
                    .on_click(cx.listener(move |app, _, window, cx| dialogs::invite(app, server, window, cx))),
            ),
        )
        .children(call)
        .child(
            div()
                .p_2()
                .flex()
                .items_center()
                .gap_2()
                .border_t_1()
                .border_color(p.border)
                .child(avatar(&me, &my_name, 30.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(my_name.clone()))
                        .child(div().text_size(px(11.)).text_color(p.muted).child("You")),
                )
                .child(
                    Button::new("settings")
                        .icon(Icon::new(IconName::Settings))
                        .tooltip("Settings (Ctrl+,)")
                        .ghost()
                        .small()
                        .on_click(cx.listener(|app, _, window, cx| dialogs::settings(app, window, cx))),
                ),
        )
}
