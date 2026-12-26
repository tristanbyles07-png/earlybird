//! What opens from a server's name: its view with whoever is here, the way to its settings, and to your other servers.

use earlybird_core::{Power, ServerId};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::sky::{self, Scenery};
use super::view::View;
use super::wire::{Seat, Wire, wire};
use super::{GOLD, Ink, Kind, below, button, count, frame, moves, view_here};
use crate::app::Earlybird;
use crate::design::style;
use crate::ease::Reachable;
use crate::friends::Tab;
use crate::model::Who;
use crate::pages::{Page, Place};
use crate::server::{confirm_deleting, confirm_leaving, may_delete, may_leave};
use crate::theme::palette;
use crate::{channels, dialogs, events, friends, reading, roles, talks};

const WIDE: f32 = 408.;
const FROM_TOP: f32 = 6.;
/// The veil over everything else.
const VEIL: (u32, u32) = (0x0505166B, 0x1B1C3B3D);

type Act = fn(&mut Earlybird, &mut Window, &mut Context<Earlybird>);

fn close(app: &mut Earlybird, cx: &mut Context<Earlybird>) {
    app.menu_open = false;
    cx.notify();
}

/// Opens a page about the server that is open.
fn go(app: &mut Earlybird, page: Page, window: &mut Window, cx: &mut Context<Earlybird>) {
    if let Some(server) = app.beside() {
        app.open_page(Place::Server(server, page), window, cx);
    }
}

/// One thing to do.
fn row(
    id: &'static str,
    icon: IconName,
    label: &'static str,
    aside: Option<String>,
    act: Act,
    cx: &mut Context<Earlybird>,
) -> impl IntoElement + Styled + use<> {
    let p = palette(cx);
    div()
        .id(id)
        .aria_label(label)
        .test_support()
        .h(px(48.))
        .px_2()
        .flex()
        .items_center()
        .gap(px(14.))
        .rounded(px(14.))
        .cursor_pointer()
        .reachable(cx)
        .hover(|s| s.bg(p.hover))
        .text_size(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.bright)
        .child(Icon::new(icon).size(px(20.)))
        .child(div().flex_none().child(label))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_right()
                .truncate()
                .text_size(px(14.))
                .font_weight(FontWeight::NORMAL)
                .text_color(p.secondary)
                .children(aside),
        )
        .on_click(cx.listener(move |app, _, window, cx| {
            close(app, cx);
            act(app, window, cx);
        }))
}

/// Another place to go to, with its view.
#[allow(clippy::too_many_arguments)]
fn tile(
    app: &Earlybird,
    n: usize,
    name: String,
    label: String,
    view: View,
    new: usize,
    to: Option<ServerId>,
    cx: &mut Context<Earlybird>,
) -> AnyElement {
    let sky = app.parts.skies.show(("tile", n), Scenery::Open(view, sky::TILE), cx);
    div()
        .id(("tile", n))
        .aria_label(label)
        .test_support()
        .relative()
        .w(px((WIDE - 32. - 20.) / 3.))
        .h(px(92.))
        .rounded(px(20.))
        .overflow_hidden()
        .cursor_pointer()
        .reachable(cx)
        .hover(|s| s.opacity(0.9))
        .text_color(white())
        .child(sky)
        .child(
            div()
                .absolute()
                .top(px(10.))
                .left(px(14.))
                .right(px(10.))
                .max_h(px(36.))
                .overflow_hidden()
                .text_size(px(14.))
                .line_height(px(18.))
                .font_weight(FontWeight::BOLD)
                .child(name),
        )
        .when(new > 0, |this| this.child(div().absolute().right(px(10.)).bottom(px(10.)).child(count(new, cx))))
        .on_click(cx.listener(move |app, _, window, cx| {
            close(app, cx);
            match to {
                Some(server) => app.select_server(server, window, cx),
                None => friends::go(app, window, cx),
            }
        }))
        .into_any_element()
}

pub fn menu(app: &mut Earlybird, cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    let night = style(cx).night;
    let server = app.beside();
    let (name, line) = frame::title(app);
    let low = app.room.height.as_f32() < 700.;
    let sky_high = if low { 150. } else { 196. };
    let view = view_here(app);
    let sky = moves::sunrise(view, sky::TOP);

    let mut here: Vec<Who> = {
        let node = app.client.node();
        let state = server.and_then(|id| node.server(&id));
        let on = |key: &&earlybird_core::Key| **key != node.me() && app.client.is_online(key);
        match state {
            Some(state) => state.members.keys().filter(on).map(|key| Who::on(state, key)).collect(),
            None => node
                .friends()
                .filter(|f| f.is_friend() && app.client.is_online(&f.key))
                .map(|f| Who::befriended(&node, f))
                .collect(),
        }
    };
    here.sort_by_key(|who| who.name.to_lowercase());
    let hang = Wire {
        size: 46.,
        step: 58.,
        sag: 9.,
        wide: WIDE,
        start: None,
        names: false,
        ink: rgb(view.colours().open.near).into(),
        sun: view.colours().sun,
        gold: rgb(GOLD).into(),
        plates: false,
    };
    let wire = wire(app, hang, here.into_iter().map(|who| Seat::here(who, server)).collect(), 20_000, cx);

    let head = div()
        .id("close-menu")
        .aria_label("Close the menu")
        .test_support()
        .absolute()
        .top_0()
        .left_0()
        .w_full()
        .px(px(22.))
        .pt(px(12.))
        .flex()
        .items_center()
        .gap_3()
        .cursor_pointer()
        .reachable(cx)
        .text_color(white())
        .child(
            div()
                .min_w_0()
                .child(crate::design::heading(23., cx).text_color(white()).truncate().child(name))
                .child(below(line, Ink::on_view())),
        )
        .child(Icon::new(IconName::ChevronUp).size(px(20.)).text_color(white()))
        .on_click(cx.listener(|app, _, _, cx| close(app, cx)));
    let top = div()
        .flex_none()
        .relative()
        .h(px(sky_high))
        .child(sky)
        .child(div().absolute().left_0().top(px(if low { 58. } else { 76. })).child(wire))
        .child(head);

    let mut rows = Vec::new();
    let large = |id: &'static str, kind: Kind, icon: IconName, label: &'static str, cx: &App| {
        button(id, kind, cx).h(px(52.)).flex_1().rounded(px(16.)).icon(Icon::new(icon)).label(label)
    };
    let main = if let Some(server) = server {
        let (may_add, next) = {
            let node = app.client.node();
            (roles::may(&node, app.sight, &server, Power::Channels), events::next(&node, &server))
        };
        if reading::anything_on(app, &server) {
            rows.push(
                row(
                    "menu-read",
                    IconName::CheckCheck,
                    "Mark as read",
                    None,
                    |app, window, cx| {
                        if let Some(server) = app.beside() {
                            app.read_server(server, window, cx);
                        }
                    },
                    cx,
                )
                .into_any_element(),
            );
        }
        rows.push(
            row(
                "menu-events",
                IconName::Calendar,
                "Events",
                next,
                |app, window, cx| {
                    go(app, Page::Events, window, cx);
                },
                cx,
            )
            .into_any_element(),
        );
        if may_add {
            rows.push(
                row(
                    "menu-channel",
                    IconName::Plus,
                    "Add a channel",
                    None,
                    |app, window, cx| {
                        channels::create(app, false, window, cx);
                    },
                    cx,
                )
                .into_any_element(),
            );
        }
        rows.push(
            row(
                "menu-extras",
                IconName::FaceSlightlySmiling,
                "Emoji, stickers and sounds",
                None,
                |app, window, cx| {
                    go(app, Page::Extras, window, cx);
                },
                cx,
            )
            .into_any_element(),
        );
        rows.push(
            row(
                "menu-about",
                IconName::BookOpen,
                "About and rules",
                None,
                |app, window, cx| {
                    go(app, Page::About, window, cx);
                },
                cx,
            )
            .into_any_element(),
        );
        if may_leave(app, &server) {
            let leave: Act = |app, window, cx| {
                if let Some(server) = app.beside() {
                    confirm_leaving(server, window, cx);
                }
            };
            rows.push(
                row("menu-leave", IconName::LogOut, "Leave server", None, leave, cx)
                    .text_color(p.danger)
                    .into_any_element(),
            );
        }
        if may_delete(app, &server) {
            let delete: Act = |app, window, cx| {
                if let Some(server) = app.beside() {
                    confirm_deleting(app, server, window, cx);
                }
            };
            rows.push(
                row("menu-delete", IconName::Trash, "Delete server", None, delete, cx)
                    .text_color(p.danger)
                    .into_any_element(),
            );
        }
        div()
            .flex()
            .gap(px(10.))
            .child(
                large("invite", Kind::Main, IconName::UserPlus, "Invite friends", cx)
                    .accessibility_label("Invite people")
                    .on_click(cx.listener(move |app, _, window, cx| {
                        close(app, cx);
                        dialogs::invite(app, server, window, cx);
                    })),
            )
            .child(
                large("server-settings", Kind::Quiet, IconName::SlidersHorizontal, "Server settings", cx)
                    .bg(p.button)
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.open_server_settings(server, window, cx);
                    })),
            )
    } else {
        div()
            .flex()
            .gap(px(10.))
            .child(large("menu-message", Kind::Main, IconName::MessageCircle, "New message", cx).on_click(cx.listener(
                |app, _, window, cx| {
                    close(app, cx);
                    talks::pick(app, None, window, cx);
                },
            )))
            .child(large("menu-befriend", Kind::Quiet, IconName::UserPlus, "Add a friend", cx).bg(p.button).on_click(
                cx.listener(|app, _, window, cx| {
                    close(app, cx);
                    app.open_friends(Tab::Add, window, cx);
                }),
            ))
    };

    let places: Vec<_> = {
        let node = app.client.node();
        let servers = node.my_servers().into_iter().filter(|id| Some(*id) != server);
        let mut places: Vec<_> = servers
            .filter_map(|id| {
                let state = node.server(&id)?;
                let new = channels::news(&node, state) + talks::unread_beside(&node, &id);
                Some((state.name.clone(), format!("Server {}", state.name), View::of(state), new, Some(id)))
            })
            .collect();
        if server.is_some() {
            let new = talks::unread_at_home(&node) + friends::waiting(&node);
            places.push(("Private".into(), "Private".into(), View::City, new, None));
        }
        places
    };
    let tiles: Vec<AnyElement> = places
        .into_iter()
        .enumerate()
        .map(|(n, (name, label, view, new, to))| tile(app, n, name, label, view, new, to, cx))
        .collect();
    let go = (!tiles.is_empty()).then(|| {
        div()
            .child(
                div()
                    .px_2()
                    .pt_2()
                    .pb_2()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.secondary)
                    .child("Go to"),
            )
            .child(div().flex().flex_wrap().gap(px(10.)).children(tiles))
    });

    let most = app.room.height.as_f32() - 12.;
    let panel = div()
        .id("server-menu-panel")
        .absolute()
        .left(px(74.))
        .top(px(FROM_TOP))
        .w(px(WIDE))
        .max_h(px(most))
        .rounded(px(28.))
        .overflow_hidden()
        .flex()
        .flex_col()
        .bg(p.panel)
        .shadow_xl()
        .occlude()
        .child(top)
        .child(
            div()
                .id("menu-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p(px(16.))
                .flex()
                .flex_col()
                .child(div().flex_none().pb_2().child(main))
                .children(rows)
                .children(go),
        );
    let veil = rgba(if night { VEIL.0 } else { VEIL.1 });
    let over = div()
        .id("veil")
        .absolute()
        .inset_0()
        .occlude()
        .bg(veil)
        .on_mouse_down(MouseButton::Left, cx.listener(|app, _, _, cx| close(app, cx)))
        .child(moves::opening(panel.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()), FROM_TOP));
    deferred(over).with_priority(1).into_any_element()
}
