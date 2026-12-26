//! What a right click offers: on a server, a channel, a voice channel, somebody or a message. All of it can be done
//! elsewhere too.

use earlybird_core::{EventId, Key, Power, ServerId};
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{ContextMenu, ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::pages::{Page, Place};
use crate::server::{confirm_deleting, confirm_leaving, may_delete, may_leave};
use crate::{channels, dialogs, emoji, profile, reading, roles};

const WIDE: f32 = 210.;

/// A picture in a menu, clear of the words beside it.
pub fn roomy(icon: IconName) -> Icon {
    Icon::new(icon).size(px(16.)).mr(px(5.))
}

fn item(
    app: &Entity<Earlybird>,
    icon: IconName,
    label: impl Into<SharedString>,
    act: impl Fn(&mut Earlybird, &mut Window, &mut Context<Earlybird>) + 'static,
) -> PopupMenuItem {
    let app = app.clone();
    PopupMenuItem::new(label)
        .icon(roomy(icon))
        .on_click(move |_, window, cx| app.update(cx, |app, cx| act(app, window, cx)))
}

/// A menu made at the moment it opens, from what is so by then.
fn menu<E: InteractiveElement + ParentElement + Styled>(
    on: E,
    fill: impl Fn(PopupMenu, &Entity<Earlybird>, &App) -> PopupMenu + 'static,
    cx: &Context<Earlybird>,
) -> ContextMenu<E> {
    let app = cx.entity();
    on.context_menu(move |menu, _, cx| fill(menu.min_w(px(WIDE)), &app, cx))
}

pub fn on_server<E: InteractiveElement + ParentElement + Styled>(
    on: E,
    server: ServerId,
    cx: &Context<Earlybird>,
) -> ContextMenu<E> {
    menu(
        on,
        move |menu, app, cx| {
            let (there, new) = {
                let this = app.read(cx);
                let there = this.client.node().my_servers().contains(&server);
                (there, reading::news_on(this, &server) > 0)
            };
            if !there {
                return menu;
            }
            let (leave, delete) = (may_leave(app.read(cx), &server), may_delete(app.read(cx), &server));
            let read = item(app, IconName::CheckCheck, "Mark as read", move |app, window, cx| {
                app.read_server(server, window, cx);
            });
            menu.item(item(app, IconName::ArrowRight, "Open", move |app, window, cx| {
                app.select_server(server, window, cx);
            }))
            .item(read.disabled(!new))
            .separator()
            .item(item(app, IconName::UserPlus, "Invite people", move |app, window, cx| {
                dialogs::invite(app, server, window, cx);
            }))
            .item(item(app, IconName::Calendar, "Events", move |app, window, cx| {
                app.open_page(Place::Server(server, Page::Events), window, cx);
            }))
            .item(item(app, IconName::SlidersHorizontal, "Server settings", move |app, window, cx| {
                app.open_server_settings(server, window, cx);
            }))
            .when(leave || delete, PopupMenu::separator)
            .when(leave, |menu| {
                let leave = item(app, IconName::LogOut, "Leave server", move |_, window, cx| {
                    confirm_leaving(server, window, cx);
                });
                menu.item(leave.danger())
            })
            .when(delete, |menu| {
                let delete = item(app, IconName::Trash, "Delete server", move |app, window, cx| {
                    confirm_deleting(app, server, window, cx);
                });
                menu.item(delete.danger())
            })
        },
        cx,
    )
}

/// The way home, from where everything can be marked as read.
pub fn on_home<E: InteractiveElement + ParentElement + Styled>(on: E, cx: &Context<Earlybird>) -> ContextMenu<E> {
    menu(
        on,
        |menu, app, cx| {
            let new = reading::places(app.read(cx)).iter().any(|place| place.new > 0);
            let read = item(app, IconName::CheckCheck, "Mark everything as read", |app, window, cx| {
                app.read_everything(window, cx);
            });
            menu.item(item(app, IconName::House, "Home", Earlybird::go_home)).item(read.disabled(!new))
        },
        cx,
    )
}

/// A channel to write in, or a conversation: then `server` and `channel` are the same.
pub fn on_channel<E: InteractiveElement + ParentElement + Styled>(
    on: E,
    server: ServerId,
    channel: EventId,
    cx: &Context<Earlybird>,
) -> ContextMenu<E> {
    menu(
        on,
        move |menu, app, cx| {
            let (new, may) = {
                let this = app.read(cx);
                let node = this.client.node();
                let may = match node.talk(&server) {
                    Some(talk) => talk.is_channel() && node.may_run(talk),
                    None => roles::may(&node, this.sight, &server, Power::Channels),
                };
                (crate::app::unread(&node, &server, &channel) > 0, may)
            };
            let read = item(app, IconName::CheckCheck, "Mark as read", move |app, window, cx| {
                app.read_places(&[(server, channel)], window, cx);
            });
            let menu = menu
                .item(item(app, IconName::ArrowRight, "Open", move |app, window, cx| {
                    app.open_channel(server, channel, window, cx);
                }))
                .item(item(app, IconName::PictureInPicture2, "Open in its own window", move |app, window, cx| {
                    app.open_channel(server, channel, window, cx);
                    app.pop_out(window, cx);
                }))
                .item(read.disabled(!new));
            if may { looking_after(menu.separator(), app, server, channel) } else { menu }
        },
        cx,
    )
}

/// Renaming and removing.
fn looking_after(menu: PopupMenu, app: &Entity<Earlybird>, server: ServerId, channel: EventId) -> PopupMenu {
    let own = (server != channel).then_some(channel);
    menu.item(item(app, IconName::Pencil, "Rename", move |app, window, cx| {
        channels::rename(app, server, own, window, cx);
    }))
    .item(
        item(app, IconName::Trash, "Remove", move |_, window, cx| {
            channels::confirm_removal(server, own, window, cx);
        })
        .danger(),
    )
}

pub fn on_room<E: InteractiveElement + ParentElement + Styled>(
    on: E,
    server: ServerId,
    room: EventId,
    cx: &Context<Earlybird>,
) -> ContextMenu<E> {
    menu(
        on,
        move |menu, app, cx| {
            let (here, may) = {
                let this = app.read(cx);
                let here = this.client.voice().is_some_and(|spot| (spot.server, spot.channel) == (server, room));
                (here, roles::may(&this.client.node(), this.sight, &server, Power::Channels))
            };
            let menu = if here {
                menu.item(item(app, IconName::PhoneOff, "Leave the call", |app, window, cx| {
                    app.leave_voice(window, cx)
                }))
            } else {
                menu.item(item(app, IconName::Volume2, "Join", move |app, window, cx| {
                    app.join_voice(server, room, window, cx);
                }))
            };
            if may { looking_after(menu.separator(), app, server, room) } else { menu }
        },
        cx,
    )
}

pub fn on_person<E: InteractiveElement + ParentElement + Styled>(
    on: E,
    server: ServerId,
    key: Key,
    cx: &Context<Earlybird>,
) -> ContextMenu<E> {
    menu(
        on,
        move |menu, app, cx| {
            let this = app.read(cx);
            let me = this.client.node().me() == key;
            // Only where they would read it.
            let here = this.reading().is_some() && this.server == Some(server);
            menu.item(item(app, IconName::User, "Profile", move |app, window, cx| {
                profile::show(app, key, Some(server), window, cx);
            }))
            .item(item(
                app,
                IconName::MessageCircle,
                if me { "Notes to self" } else { "Write to them" },
                move |app, window, cx| app.message(key, window, cx),
            ))
            .when(here && !me, |menu| {
                menu.item(item(app, IconName::AtSign, "Tag them here", move |app, window, cx| {
                    let name = app.client.node().server(&server).map(|state| state.name_of(&key));
                    if let Some(name) = name {
                        app.write_in(&format!("@{name} "), window, cx);
                    }
                }))
            })
        },
        cx,
    )
}

/// What can be done with a message, which its row knows.
#[derive(Clone)]
pub struct Said {
    pub id: EventId,
    pub text: SharedString,
    pub pinned: bool,
    pub thread: bool,
    pub may_pin: bool,
    pub may_start_thread: bool,
    pub may_edit: bool,
    pub may_delete: bool,
}

pub fn on_message<E: InteractiveElement + ParentElement + Styled>(
    on: E,
    said: Said,
    cx: &Context<Earlybird>,
) -> ContextMenu<E> {
    menu(on, move |menu, app, _| with_message(menu, app, said.clone()), cx)
}

fn with_message(menu: PopupMenu, app: &Entity<Earlybird>, said: Said) -> PopupMenu {
    let Said { id, text, pinned, thread, may_pin, may_start_thread, may_edit, may_delete } = said;
    menu.item(item(app, IconName::Reply, "Reply", move |app, window, cx| app.start_reply(id, window, cx)))
        .item(item(app, IconName::FaceSlightlySmilingPlus, "React", move |app, window, cx| {
            emoji::pick(app, emoji::Use::React(id), false, window, cx);
        }))
        .when(may_start_thread, |menu| {
            let label = if thread { "Open the thread" } else { "Start a thread" };
            menu.item(item(app, IconName::MessagesSquare, label, move |app, window, cx| {
                channels::thread_from(app, id, window, cx);
            }))
        })
        .when(!text.trim().is_empty(), |menu| {
            menu.item(item(app, IconName::Copy, "Copy text", move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
            }))
        })
        .when(may_pin, |menu| {
            let (icon, label) = if pinned { (IconName::PinOff, "Unpin") } else { (IconName::Pin, "Pin for everyone") };
            menu.item(item(app, icon, label, move |app, window, cx| app.pin(id, !pinned, window, cx)))
        })
        .when(may_edit, |menu| {
            menu.item(item(app, IconName::Pencil, "Edit", move |app, window, cx| app.start_edit(id, window, cx)))
        })
        .when(may_delete, |menu| {
            let delete = item(app, IconName::Trash, "Delete", move |_, window, cx| {
                crate::chat::confirm_deleting(id, window, cx);
            });
            menu.separator().item(delete.danger())
        })
}

/// All of that behind a button on the message. While it is open, the button stays, wherever the pointer goes.
pub fn more_of_message(button: Button, said: Said, cx: &Context<Earlybird>) -> impl IntoElement + use<> {
    let (app, held, id) = (cx.entity(), cx.entity(), said.id);
    button
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            with_message(menu.min_w(px(WIDE)), &app, said.clone())
        })
        .on_open_change(move |open, _, cx| {
            let now = open.then_some(id);
            held.update(cx, |app, cx| {
                app.held = now;
                cx.notify();
            });
        })
}

/// Renaming and removing the channel that is open, behind a button above it.
pub fn more_of_channel(
    button: Button,
    server: ServerId,
    channel: EventId,
    cx: &Context<Earlybird>,
) -> impl IntoElement + use<> {
    let app = cx.entity();
    button.dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
        looking_after(menu.min_w(px(WIDE)), &app, server, channel)
    })
}
