//! What a right click offers: on a server, a channel, a voice channel, somebody, a message, our own microphone, or
//! nothing in particular. The same things are in the same places as in other apps for talking, and all of it can be
//! done elsewhere too.

use std::cell::Cell;
use std::rc::Rc;

use earlybird_core::{EventId, Key, Power, ServerId, Standing, now_ms};
use earlybird_voice::Noise;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{ContextMenu, ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, Side};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::{Earlybird, unread};
use crate::chat::QUICK_REACTIONS;
use crate::design::{Design, corner};
use crate::hush::{self, SPANS, Tell};
use crate::pages::{Page, Place};
use crate::server::{confirm_deleting, confirm_leaving, may_delete, may_leave};
use crate::settings::Section;
use crate::theme::palette;
use crate::voice::{self, INPUT, OUTPUT};
use crate::{
    ToggleDeafen, ToggleMute, channels, dialogs, emoji, friends, profile, reading, roles, seen, talks, volume, you,
};

const WIDE: f32 = 220.;
/// How wide a list of microphones may be, and how high.
const DEVICES: (f32, f32) = (340., 320.);

type Filling<'a> = Context<'a, PopupMenu>;

/// A picture in a menu, clear of the words beside it.
pub fn roomy(icon: IconName) -> Icon {
    Icon::new(icon).size(px(16.)).mr(px(5.))
}

fn item(
    app: &Entity<Earlybird>,
    label: impl Into<SharedString>,
    act: impl Fn(&mut Earlybird, &mut Window, &mut Context<Earlybird>) + 'static,
) -> PopupMenuItem {
    let app = app.clone();
    PopupMenuItem::new(label).on_click(move |_, window, cx| app.update(cx, |app, cx| act(app, window, cx)))
}

/// The same, with a picture at the end.
fn drawn(
    app: &Entity<Earlybird>,
    icon: IconName,
    label: &'static str,
    danger: bool,
    act: impl Fn(&mut Earlybird, &mut Window, &mut Context<Earlybird>) + 'static,
) -> PopupMenuItem {
    let app = app.clone();
    let words = move |_: &mut Window, cx: &mut App| {
        let line = div().flex_1().flex().items_center().justify_between().gap_6().child(label);
        let line = if danger { line.text_color(palette(cx).danger) } else { line };
        line.child(Icon::new(icon).size(px(16.)))
    };
    PopupMenuItem::element(words)
        .accessibility_label(label)
        .on_click(move |_, window, cx| app.update(cx, |app, cx| act(app, window, cx)))
}

/// A menu made at the moment it opens, from what is so by then.
fn menu<E: InteractiveElement + ParentElement + Styled>(
    on: E,
    fill: impl Fn(PopupMenu, &Entity<Earlybird>, &mut Window, &mut Filling) -> PopupMenu + 'static,
    cx: &Context<Earlybird>,
) -> ContextMenu<E> {
    let app = cx.entity();
    on.context_menu(move |menu, window, cx| fill(plain(menu), &app, window, cx))
}

fn plain(menu: PopupMenu) -> PopupMenu {
    menu.min_w(px(WIDE)).check_side(Side::Right)
}

/// Muting a server, channel or conversation, and which of its messages are worth a notification. `beside`: what holds
/// for it unless something else is chosen.
fn about_quiet(
    menu: PopupMenu,
    app: &Entity<Earlybird>,
    place: [u8; 32],
    what: &str,
    beside: &'static str,
    window: &mut Window,
    cx: &mut Filling,
) -> PopupMenu {
    let hushed = hush::is_hushed(&app.read(cx).client.node(), &place);
    let menu = menu.separator();
    let menu = if hushed {
        menu.item(item(app, format!("Unmute {what}"), move |app, window, cx| app.unhush(place, window, cx)))
    } else {
        let app = app.clone();
        menu.submenu(format!("Mute {what}"), window, cx, move |menu, _, _| {
            SPANS.into_iter().fold(plain(menu), |menu, (minutes, label)| {
                menu.item(item(&app, label, move |app, window, cx| app.hush(place, minutes, window, cx)))
            })
        })
    };
    let app = app.clone();
    menu.submenu("Notification settings", window, cx, move |menu, _, cx| {
        let now = hush::told(&app.read(cx).client.node(), &place);
        let choices = std::iter::once((None, beside)).chain(Tell::ALL.map(|(tell, label)| (Some(tell), label)));
        choices.fold(plain(menu), |menu, (tell, label)| {
            let choose = item(&app, label, move |app, window, cx| app.choose_tell(place, tell, window, cx));
            menu.item(choose.checked(tell == now))
        })
    })
}

/// Adding channels, for those who may.
fn adding(menu: PopupMenu, app: &Entity<Earlybird>, server: ServerId) -> PopupMenu {
    [("Create channel", false), ("Create voice channel", true)].into_iter().fold(menu, |menu, (label, voice)| {
        menu.item(item(app, label, move |app, window, cx| {
            if app.beside() != Some(server) {
                app.select_server(server, window, cx);
            }
            channels::create(app, voice, window, cx);
        }))
    })
}

fn invite(app: &Entity<Earlybird>, server: ServerId) -> PopupMenuItem {
    item(app, "Invite people", move |app, window, cx| dialogs::invite(app, server, window, cx))
}

fn may(app: &Earlybird, server: &ServerId, power: Power) -> bool {
    roles::may(&app.client.node(), app.sight, server, power)
}

pub fn on_server<E: InteractiveElement + ParentElement + Styled>(
    on: E,
    server: ServerId,
    cx: &Context<Earlybird>,
) -> ContextMenu<E> {
    menu(
        on,
        move |menu, app, window, cx| {
            let this = app.read(cx);
            if !this.client.node().my_servers().contains(&server) {
                return menu;
            }
            let new = reading::anything_on(this, &server);
            let channels = may(this, &server, Power::Channels);
            let (leave, delete) = (may_leave(this, &server), may_delete(this, &server));
            let read = item(app, "Mark as read", move |app, window, cx| app.read_server(server, window, cx));
            let menu = menu.item(read.disabled(!new)).separator().item(invite(app, server));
            let menu = about_quiet(menu, app, server, "server", "As chosen for everything", window, cx);
            let menu = menu.separator().item(item(app, "Server settings", move |app, window, cx| {
                app.open_server_settings(server, window, cx);
            }));
            let menu = if channels { adding(menu, app, server) } else { menu };
            menu.item(item(app, "Events", move |app, window, cx| {
                app.open_page(Place::Server(server, Page::Events), window, cx);
            }))
            .when(leave || delete, PopupMenu::separator)
            .when(leave, |menu| {
                let leave = item(app, "Leave server", move |_, window, cx| confirm_leaving(server, window, cx));
                menu.item(leave.danger())
            })
            .when(delete, |menu| {
                let delete =
                    item(app, "Delete server", move |app, window, cx| confirm_deleting(app, server, window, cx));
                menu.item(delete.danger())
            })
        },
        cx,
    )
}

/// The room around the channels of a server.
pub fn beside_channels<E: InteractiveElement + ParentElement + Styled>(
    on: E,
    server: ServerId,
    cx: &Context<Earlybird>,
) -> ContextMenu<E> {
    menu(
        on,
        move |menu, app, _, cx| {
            let this = app.read(cx);
            if !this.client.node().my_servers().contains(&server) {
                return menu;
            }
            let menu = if may(this, &server, Power::Channels) { adding(menu, app, server).separator() } else { menu };
            menu.item(invite(app, server)).item(item(app, "Server settings", move |app, window, cx| {
                app.open_server_settings(server, window, cx);
            }))
        },
        cx,
    )
}

/// The way home, from where everything can be marked as read.
pub fn on_home<E: InteractiveElement + ParentElement + Styled>(on: E, cx: &Context<Earlybird>) -> ContextMenu<E> {
    menu(
        on,
        |menu, app, _, cx| {
            let new = reading::anything(app.read(cx));
            let read = item(app, "Mark everything as read", Earlybird::read_everything);
            menu.item(item(app, "Home", Earlybird::go_home)).item(read.disabled(!new))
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
        move |menu, app, window, cx| {
            let (new, looks_after, with, home, talking) = {
                let this = app.read(cx);
                let node = this.client.node();
                let talk = node.talk(&server);
                let looks_after = match talk {
                    Some(talk) => talk.is_channel() && node.may_run(talk),
                    None => roles::may(&node, this.sight, &server, Power::Channels),
                };
                let new = unread(&node, &server, &channel) > 0;
                let with = talks::other(&node, &server).map(|who| who.key);
                let talking = talk.is_some_and(|talk| !talk.is_channel());
                let home = if talk.is_some() { talks::home_of(&node, &server) } else { Some(server) };
                (new, looks_after, with, home, talking)
            };
            // Side by side is how Simple shows more than one.
            let plain_design = app.read(cx).design == Design::Simple;
            let read = item(app, "Mark as read", move |app, window, cx| {
                app.read_places(&[(server, channel)], window, cx);
            });
            let menu = menu
                .item(read.disabled(!new))
                .separator()
                .when_some(with, |menu, key| {
                    menu.item(item(app, "Profile", move |app, window, cx| profile::show(app, key, None, window, cx)))
                })
                .when(plain_design, |menu| {
                    menu.item(item(app, "Open beside", move |app, window, cx| {
                        app.open_beside(server, channel, window, cx);
                    }))
                })
                .item(item(app, "Open in its own window", move |app, window, cx| {
                    app.open_channel(server, channel, window, cx);
                    app.pop_out(window, cx);
                }));
            let menu = if server == channel { menu } else { menu.item(invite(app, server)) };
            let (what, beside) = match (talking, home) {
                (true, _) | (_, None) => ("conversation", "As chosen for everything"),
                _ => ("channel", "Same as the server"),
            };
            let menu = about_quiet(menu, app, channel, what, beside, window, cx);
            if looks_after { looking_after(menu.separator(), app, server, channel, false) } else { menu }
        },
        cx,
    )
}

/// Renaming, adding and removing.
fn looking_after(
    menu: PopupMenu,
    app: &Entity<Earlybird>,
    server: ServerId,
    channel: EventId,
    voice: bool,
) -> PopupMenu {
    let own = (server != channel).then_some(channel);
    let menu = menu.item(item(app, "Rename channel", move |app, window, cx| {
        channels::rename(app, server, own, window, cx);
    }));
    let menu = if own.is_some() {
        let label = if voice { "Create voice channel" } else { "Create channel" };
        menu.item(item(app, label, move |app, window, cx| channels::create(app, voice, window, cx)))
    } else {
        menu
    };
    let remove = item(app, "Remove channel", move |_, window, cx| {
        channels::confirm_removal(server, own, window, cx);
    });
    menu.separator().item(remove.danger())
}

pub fn on_room<E: InteractiveElement + ParentElement + Styled>(
    on: E,
    server: ServerId,
    room: EventId,
    cx: &Context<Earlybird>,
) -> ContextMenu<E> {
    menu(
        on,
        move |menu, app, window, cx| {
            let (here, looks_after) = {
                let this = app.read(cx);
                let here = this.client.voice().is_some_and(|spot| (spot.server, spot.channel) == (server, room));
                (here, may(this, &server, Power::Channels))
            };
            let menu = if here {
                menu.item(item(app, "Leave the call", |app, window, cx| app.leave_voice(window, cx)))
            } else {
                menu.item(item(app, "Join the call", move |app, window, cx| app.join_voice(server, room, window, cx)))
            };
            let menu = menu.item(invite(app, server));
            let menu = about_quiet(menu, app, room, "channel", "Same as the server", window, cx);
            let menu = our_sound(menu.separator(), app, cx);
            let sound = app.clone();
            let menu = menu.submenu("Voice settings", window, cx, move |menu, window, cx| {
                voice_settings(plain(menu), &sound, window, cx)
            });
            if looks_after { looking_after(menu.separator(), app, server, room, true) } else { menu }
        },
        cx,
    )
}

/// Our microphone, and whether we hear the others.
fn our_sound(menu: PopupMenu, app: &Entity<Earlybird>, cx: &App) -> PopupMenu {
    let (muted, deafened) = {
        let this = app.read(cx);
        (this.muted || this.deafened, this.deafened)
    };
    let mute = item(app, "Mute my microphone", |app, _, cx| app.toggle_mute(cx));
    let deafen = item(app, "Deafen", |app, _, cx| app.toggle_deafen(cx));
    menu.item(mute.action(Box::new(ToggleMute)).checked(muted))
        .item(deafen.action(Box::new(ToggleDeafen)).checked(deafened))
}

/// What a call uses, for now and the next ones.
fn voice_settings(menu: PopupMenu, app: &Entity<Earlybird>, window: &mut Window, cx: &mut Filling) -> PopupMenu {
    let menu = devices(menu, app, INPUT, "Microphone", window, cx);
    let menu = devices(menu, app, OUTPUT, "Headphones or speakers", window, cx);
    let noise = app.clone();
    menu.submenu("Noise cancelling", window, cx, move |menu, _, cx| {
        let now = voice::noise(&noise.read(cx).client.node());
        let choices = [(Noise::Off, "Off"), (Noise::Standard, "Standard"), (Noise::Strong, "Strong")];
        choices.into_iter().fold(plain(menu), |menu, (one, label)| {
            let choose = item(&noise, label, move |app, window, cx| app.choose_noise(one, window, cx));
            menu.item(choose.checked(one == now))
        })
    })
    .separator()
    .item(item(app, "All voice settings", |app, window, cx| {
        app.open_page(Place::App(Section::Voice), window, cx);
    }))
}

/// Every microphone, or all one can listen with. Windows takes a moment to say which there are, so the menu does not
/// wait for that.
fn devices(
    menu: PopupMenu,
    app: &Entity<Earlybird>,
    which: &'static str,
    label: &'static str,
    window: &mut Window,
    cx: &mut Filling,
) -> PopupMenu {
    let app = app.clone();
    menu.submenu(label, window, cx, move |menu, window, cx| {
        let app = app.clone();
        let looking = cx.background_executor().spawn(async move { voice::devices(which) });
        cx.spawn_in(window, async move |menu, cx| {
            let found = looking.await;
            let _ = menu.update_in(cx, |menu, window, cx| {
                menu.rebuild(window, cx, |menu, _, cx| {
                    let chosen = app.read(cx).client.node().setting(which).unwrap_or_default();
                    let all = found.into_iter().map(|device| (device.id, device.name));
                    let all = std::iter::once((String::new(), "System default".to_owned())).chain(all);
                    all.fold(menu, |menu, (id, name)| {
                        let on = id == chosen;
                        let choose = item(&app, name, move |app, window, cx| app.choose_device(which, &id, window, cx));
                        menu.item(choose.checked(on))
                    })
                });
            });
        })
        .detach();
        let (wide, high) = DEVICES;
        plain(menu).max_w(px(wide)).max_h(px(high)).scrollable(true).item(PopupMenuItem::label("Looking…"))
    })
}

/// Our microphone's button, or the bar of the call.
pub fn on_our_sound<E: InteractiveElement + ParentElement + Styled>(on: E, cx: &Context<Earlybird>) -> ContextMenu<E> {
    menu(
        on,
        |menu, app, window, cx| {
            let menu = our_sound(menu, app, cx).separator();
            let menu = voice_settings(menu, app, window, cx);
            let called = app.read(cx).call.is_some();
            menu.when(called, |menu| {
                let leave = item(app, "Leave the call", |app, window, cx| app.leave_voice(window, cx));
                menu.separator().item(leave.danger())
            })
        },
        cx,
    )
}

/// What there is to know about somebody before a menu about them is made.
struct About {
    me: bool,
    name: SharedString,
    /// Whether we can write to them.
    in_touch: bool,
    standing: Option<Standing>,
    /// The server they are a member of, if we look at them there.
    server: Option<ServerId>,
    /// Whether they could be tagged where we are writing now.
    here: bool,
    may_give: bool,
    may_remove: bool,
    may_put_out: bool,
}

fn about(app: &Earlybird, server: Option<ServerId>, key: Key) -> Option<About> {
    // It looks at the same things as we do below, one after the other.
    let may_put_out = app.client.may_put_out(&key);
    let node = app.client.node();
    let who = profile::known(&app.client, &node, server, &key)?;
    let state = server.and_then(|id| node.server(&id)).filter(|state| state.members.contains_key(&key));
    let may = |power| state.is_some_and(|state| roles::may(&node, app.sight, &state.id, power));
    Some(About {
        me: node.me() == key,
        name: who.name,
        in_touch: node.people().contains(&key),
        standing: node.friend(&key).map(|friend| friend.standing.clone()),
        server: state.filter(|state| node.talk(&state.id).is_none()).map(|state| state.id),
        here: app.reading().is_some() && state.is_some() && app.server == server,
        may_give: may(Power::Roles) && state.is_some_and(|state| !state.roles.is_empty()),
        may_remove: may(Power::People) && state.is_some_and(|state| state.may_remove(&node.me(), &key, now_ms())),
        may_put_out,
    })
}

/// Somebody, wherever they are shown. `server` is where that is, if it is on one.
pub fn on_person<E: InteractiveElement + ParentElement + Styled>(
    on: E,
    server: Option<ServerId>,
    key: Key,
    cx: &Context<Earlybird>,
) -> ContextMenu<E> {
    menu(
        on,
        move |menu, app, window, cx| match about(app.read(cx), server, key) {
            Some(who) if who.me => with_us(menu, app, server, key, cx),
            Some(who) => with_person(menu, app, who, server, key, window, cx),
            None => menu,
        },
        cx,
    )
}

fn with_us(
    menu: PopupMenu,
    app: &Entity<Earlybird>,
    server: Option<ServerId>,
    key: Key,
    cx: &mut Filling,
) -> PopupMenu {
    let called = app.read(cx).call.is_some();
    let menu = menu
        .item(item(app, "Profile", move |app, window, cx| profile::show(app, key, server, window, cx)))
        .item(item(app, "Edit profile", |app, window, cx| you::open(app, false, window, cx)))
        .item(item(app, "Set status", |app, window, cx| you::open(app, true, window, cx)))
        .item(item(app, "Notes to self", move |app, window, cx| app.message(key, window, cx)));
    if called { our_sound(menu.separator(), app, cx) } else { menu }
}

fn with_person(
    menu: PopupMenu,
    app: &Entity<Earlybird>,
    who: About,
    shown_on: Option<ServerId>,
    key: Key,
    window: &mut Window,
    cx: &mut Filling,
) -> PopupMenu {
    let About { name, in_touch, standing, server, here, may_give, may_remove, may_put_out, .. } = who;
    let menu = menu
        .item(item(app, "Profile", move |app, window, cx| profile::show(app, key, shown_on, window, cx)))
        .when(here, |menu| {
            menu.item(item(app, "Tag", move |app, window, cx| {
                let name = app.server.and_then(|id| Some(app.client.node().server(&id)?.name_of(&key)));
                if let Some(name) = name {
                    app.write_in(&format!("@{name} "), window, cx);
                }
            }))
        })
        .when(in_touch, |menu| {
            menu.item(item(app, "Message", move |app, window, cx| app.message_from_here(key, window, cx)))
        });

    // How loud they are, while we hear them.
    let panel = app.update(cx, |app, cx| volume::in_menu(app, key, &name, cx));
    let menu = match panel {
        Some(panel) => {
            let muted = panel.read(cx).is_mute(cx);
            let (shown, held) = (panel.clone(), panel);
            // A click on it is for the slider, and leaves the menu open.
            let slider = PopupMenuItem::element(move |_, _| div().flex_1().py_1().child(shown.clone())).disabled(true);
            let mute = PopupMenuItem::new("Mute for me").checked(muted);
            let mute = mute.on_click(move |_, window, cx| held.update(cx, |panel, cx| panel.toggle(0, window, cx)));
            menu.separator().item(slider).item(mute)
        }
        None => menu,
    };

    let menu = match server.filter(|_| may_give) {
        Some(server) => {
            let app = app.clone();
            menu.separator().submenu("Roles", window, cx, move |menu, _, cx| {
                let all = roles::held(app.read(cx), server, &key);
                let menu = all.into_iter().fold(plain(menu), |menu, one| {
                    let (id, on) = (one.id, one.on);
                    let give = item(&app, one.name, move |app, window, cx| {
                        let result = roles::set(app, server, id, key, !on, None);
                        app.report(result, window, cx);
                    });
                    menu.item(give.checked(on).disabled(!one.ours))
                });
                menu.separator().item(item(&app, "For a while, or a new one", move |_, window, cx| {
                    roles::give(server, key, window, cx);
                }))
            })
        }
        None => menu,
    };

    let befriend = (in_touch || standing.is_some()).then(|| match standing {
        None => item(app, "Add friend", move |app, window, cx| app.ask_member(key, window, cx)),
        Some(Standing::Asked { .. }) => {
            item(app, "Cancel friend request", move |app, window, cx| app.end_friendship(key, window, cx))
        }
        Some(Standing::Asking | Standing::Ignored) => {
            item(app, "Accept as friend", move |app, window, cx| app.answer_friend(key, true, window, cx))
        }
        Some(_) => item(app, "Remove friend", move |_, window, cx| friends::confirm_ending(key, window, cx)),
    });
    let menu = menu.when_some(befriend, |menu, befriend| menu.separator().item(befriend));

    let menu = menu.when(may_remove || may_put_out, PopupMenu::separator).when(may_put_out, |menu| {
        let out = item(app, "Put out of the call", move |app, window, cx| {
            let result = app.client.put_out(&key);
            app.report(result, window, cx);
        });
        menu.item(out.danger())
    });
    match server.filter(|_| may_remove) {
        Some(server) => [(false, "Kick"), (true, "Ban")].into_iter().fold(menu, |menu, (ban, word)| {
            let remove = item(app, format!("{word} {name}"), move |_, window, cx| {
                profile::ask_to_remove(server, key, ban, window, cx);
            });
            menu.item(remove.danger())
        }),
        None => menu,
    }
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
    /// Whether somebody else wrote it, so that it can be new again.
    pub theirs: bool,
    /// Whether others say that they have read it.
    pub readers: bool,
}

pub fn on_message<E: InteractiveElement + ParentElement + Styled>(
    on: E,
    said: Said,
    cx: &Context<Earlybird>,
) -> ContextMenu<E> {
    menu(on, move |menu, app, _, _| with_message(menu, app, said.clone()), cx)
}

/// What people answer with most, in a row. Enter on it looks for another.
fn quick(app: &Entity<Earlybird>, id: EventId) -> PopupMenuItem {
    let clicked = Rc::new(Cell::new(false));
    let (each, any) = (app.clone(), app.clone());
    let was = clicked.clone();
    let row = move |_: &mut Window, cx: &mut App| {
        let (p, round) = (palette(cx), corner(8., cx));
        let one = |(n, emoji): (usize, &'static str)| {
            let (app, clicked) = (each.clone(), clicked.clone());
            div()
                .id(("react", n))
                .aria_label(format!("React with {emoji}"))
                .test_support()
                .flex_1()
                .h(px(36.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(round)
                .bg(p.row)
                .cursor_pointer()
                .hover(|s| s.bg(p.active))
                .text_size(px(19.))
                .child(emoji)
                // The row hears of it next, and closes the menu.
                .on_click(move |_, window, cx| {
                    clicked.set(true);
                    app.update(cx, |app, cx| app.react(id, emoji, window, cx));
                })
        };
        div().flex_1().py_1().flex().gap_2().children(QUICK_REACTIONS.into_iter().enumerate().map(one))
    };
    PopupMenuItem::element(row).accessibility_label("React").on_click(move |_, window, cx| {
        if !was.replace(false) {
            any.update(cx, |app, cx| emoji::pick(app, emoji::Use::React(id), false, window, cx));
        }
    })
}

fn with_message(menu: PopupMenu, app: &Entity<Earlybird>, said: Said) -> PopupMenu {
    let Said { id, text, pinned, thread, may_pin, may_start_thread, may_edit, may_delete, theirs, readers } = said;
    menu.item(quick(app, id))
        .item(drawn(app, IconName::FaceSlightlySmilingPlus, "Add reaction", false, move |app, window, cx| {
            emoji::pick(app, emoji::Use::React(id), false, window, cx);
        }))
        .separator()
        .when(may_edit, |menu| {
            menu.item(drawn(app, IconName::Pencil, "Edit message", false, move |app, window, cx| {
                app.start_edit(id, window, cx);
            }))
        })
        .item(drawn(app, IconName::Reply, "Reply", false, move |app, window, cx| app.start_reply(id, window, cx)))
        .when(may_start_thread, |menu| {
            let label = if thread { "Open thread" } else { "Create thread" };
            menu.item(drawn(app, IconName::MessagesSquare, label, false, move |app, window, cx| {
                channels::thread_from(app, id, window, cx);
            }))
        })
        .separator()
        .when(!text.trim().is_empty(), |menu| {
            menu.item(drawn(app, IconName::Copy, "Copy text", false, move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
            }))
        })
        .when(may_pin, |menu| {
            let (icon, label) =
                if pinned { (IconName::PinOff, "Unpin message") } else { (IconName::Pin, "Pin message") };
            menu.item(drawn(app, icon, label, false, move |app, window, cx| app.pin(id, !pinned, window, cx)))
        })
        .when(readers, |menu| {
            menu.item(drawn(app, IconName::CheckCheck, "Seen by", false, move |app, window, cx| {
                seen::show(app, id, window, cx);
            }))
        })
        .when(theirs, |menu| {
            menu.item(drawn(app, IconName::Mail, "Mark unread", false, move |app, window, cx| {
                app.mark_unread(id, window, cx);
            }))
        })
        .when(may_delete, |menu| {
            menu.separator().item(drawn(app, IconName::Trash, "Delete message", true, move |_, window, cx| {
                crate::chat::confirm_deleting(id, window, cx);
            }))
        })
}

/// All of that behind a button on the message. While it is open, the button stays, wherever the pointer goes.
pub fn more_of_message(button: Button, said: Said, cx: &Context<Earlybird>) -> impl IntoElement + use<> {
    let (app, held, id) = (cx.entity(), cx.entity(), said.id);
    button
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| with_message(plain(menu), &app, said.clone()))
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
        looking_after(plain(menu), &app, server, channel, false)
    })
}
