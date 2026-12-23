//! The welcome screens and every pop-up.

use std::cell::RefCell;
use std::rc::Rc;

use earlybird_core::{ChannelKind, Key, Role, ServerId};
use earlybird_net::Reach;
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::{Icon, Sizable, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::format::hex;
use crate::model::badge;
use crate::theme::palette;
use crate::voice;

/// What a dialog's button does, shared with its Enter key. `bool`: close the dialog.
type Submit = Rc<dyn Fn(&mut Window, &mut App) -> bool>;
type Confirm = Rc<dyn Fn(&mut Window, &mut App)>;

fn card(cx: &App) -> Div {
    let p = palette(cx);
    div().w(px(440.)).p_6().flex().flex_col().gap_3().rounded(px(10.)).border_1().border_color(p.border).bg(p.surface)
}

fn title(text: &'static str) -> Div {
    div().text_size(px(22.)).font_weight(FontWeight::BOLD).child(text)
}

fn centered(content: Div) -> AnyElement {
    div().flex_1().flex().items_center().justify_center().child(content).into_any_element()
}

/// First run: all we need is a name.
pub fn welcome(app: &Earlybird, cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    centered(
        card(cx)
            .child(title("Welcome to Earlybird"))
            .child(div().text_color(p.secondary).child(
                "Pick the name your friends will see. There is no account and no password: \
                 who you are is a key kept on this computer.",
            ))
            .child(Input::new(&app.name_input))
            .child(
                Button::new("continue")
                    .primary()
                    .label("Continue")
                    .on_click(cx.listener(|app, _, window, cx| app.save_first_name(window, cx))),
            ),
    )
}

/// Shown when there are no servers yet.
pub fn start_here(cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    centered(
        card(cx)
            .child(title("Start a server, or join one"))
            .child(div().text_color(p.secondary).child(
                "A server is a place for you and your friends. It lives on your computers: \
                 everyone keeps a copy, and there is no company or host in the middle.",
            ))
            .child(
                Button::new("create")
                    .primary()
                    .label("Create a server")
                    .on_click(cx.listener(|_, _, window, cx| create_server(window, cx))),
            )
            .child(
                Button::new("join")
                    .label("Join with an invite")
                    .on_click(cx.listener(|_, _, window, cx| join(window, cx))),
            ),
    )
}

/// The rail's button: create or join.
pub fn add(window: &mut Window, cx: &mut Context<Earlybird>) {
    let app = cx.entity();
    window.open_dialog(cx, move |dialog, _, _| {
        let (first, second) = (app.clone(), app.clone());
        dialog.title("Add a server").w(px(380.)).child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(Button::new("create").primary().label("Create a server").on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    first.update(cx, |_, cx| create_server(window, cx));
                }))
                .child(Button::new("join").label("Join with an invite").on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    second.update(cx, |_, cx| join(window, cx));
                })),
        )
    });
}

fn focus_later(input: &Entity<InputState>, window: &mut Window, cx: &mut App) {
    let input = input.clone();
    window.defer(cx, move |window, cx| input.update(cx, |s, cx| s.focus(window, cx)));
}

/// A pop-up with one text box. `submit` returns whether to close it.
fn form(
    heading: &'static str,
    description: &'static str,
    placeholder: &'static str,
    button: &'static str,
    submit: impl Fn(&mut Earlybird, &str, &mut Window, &mut Context<Earlybird>) -> bool + 'static,
    window: &mut Window,
    cx: &mut Context<Earlybird>,
) {
    let app = cx.entity();
    let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
    focus_later(&input, window, cx);
    let submit = Rc::new(submit);
    window.open_dialog(cx, move |dialog, _, cx| {
        let p = palette(cx);
        let run: Submit = Rc::new({
            let (app, input, submit) = (app.clone(), input.clone(), submit.clone());
            move |window, cx| {
                let value = input.read(cx).value().to_string();
                app.update(cx, |app, cx| submit(app, &value, window, cx))
            }
        });
        let on_enter = run.clone();
        dialog
            .title(heading)
            .w(px(460.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(div().text_color(p.secondary).child(description))
                    .child(Input::new(&input)),
            )
            .footer(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(Button::new("cancel").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
                    .child(Button::new("ok").primary().label(button).on_click(move |_, window, cx| {
                        if run(window, cx) {
                            window.close_dialog(cx);
                        }
                    })),
            )
            .on_ok(move |_, window, cx| on_enter(window, cx))
    });
}

pub fn create_server(window: &mut Window, cx: &mut Context<Earlybird>) {
    form(
        "Create a server",
        "You will be its owner, with a #general channel and a voice channel to start.",
        "Server name",
        "Create",
        |app, name, window, cx| app.create_server(name, window, cx),
        window,
        cx,
    );
}

pub fn join(window: &mut Window, cx: &mut Context<Earlybird>) {
    form(
        "Join a server",
        "Paste the invite a friend sent you. It starts with \"earlybird:\".",
        "earlybird:…",
        "Join",
        |app, code, window, cx| app.join(code, window, cx),
        window,
        cx,
    );
}

pub fn create_channel(window: &mut Window, cx: &mut Context<Earlybird>) {
    form(
        "Add a channel",
        "Everyone in the server can read and write in it.",
        "channel-name",
        "Add",
        |app, name, window, cx| app.create_channel(name, window, cx),
        window,
        cx,
    );
}

pub fn create_voice_channel(window: &mut Window, cx: &mut Context<Earlybird>) {
    form(
        "Add a voice channel",
        "Everyone in the server can join it and talk.",
        "Channel name",
        "Add",
        |app, name, window, cx| app.create_voice_channel(name, window, cx),
        window,
        cx,
    );
}

/// Choosing the microphone and speakers.
pub fn devices(app: &mut Earlybird, window: &mut Window, cx: &mut Context<Earlybird>) {
    let entity = cx.entity();
    let chosen = {
        let node = app.client.node();
        [voice::INPUT, voice::OUTPUT].map(|key| node.setting(key).unwrap_or_default())
    };
    let chosen = Rc::new(RefCell::new(chosen));
    let found = Rc::new([earlybird_voice::input_devices(), earlybird_voice::output_devices()]);
    window.open_dialog(cx, move |dialog, _, cx| {
        let p = palette(cx);
        let mut content = div().id("devices-list").max_h(px(380.)).overflow_y_scroll().flex().flex_col().gap_1();
        for (kind, (heading, key)) in
            [("MICROPHONE", voice::INPUT), ("SPEAKERS", voice::OUTPUT)].into_iter().enumerate()
        {
            content = content.child(
                div().pt_2().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(p.muted).child(heading),
            );
            let current = chosen.borrow()[kind].clone();
            let choices = std::iter::once((String::new(), "System default".to_owned()))
                .chain(found[kind].iter().map(|d| (d.id.clone(), d.name.clone())));
            for (n, (id, name)) in choices.enumerate() {
                let (entity, chosen) = (entity.clone(), chosen.clone());
                content = content.child(
                    Button::new((heading, n)).label(name).small().when(id == current, |this| this.primary()).on_click(
                        move |_, window, cx| {
                            chosen.borrow_mut()[kind] = id.clone();
                            entity.update(cx, |app, cx| app.choose_device(key, &id, window, cx));
                            window.refresh();
                        },
                    ),
                );
            }
        }
        dialog.title("Microphone and speakers").w(px(440.)).child(content)
    });
}

pub fn invite(app: &mut Earlybird, server: ServerId, window: &mut Window, cx: &mut Context<Earlybird>) {
    let code = match app.client.invite_code(server) {
        Ok(code) => code,
        Err(error) => {
            app.report(Err(error), window, cx);
            return;
        }
    };
    // Broken into lines so it fits; joining ignores the line breaks.
    let lines: Vec<String> = code.as_bytes().chunks(52).map(|c| String::from_utf8_lossy(c).into_owned()).collect();
    window.open_dialog(cx, move |dialog, _, cx| {
        let p = palette(cx);
        let code = code.clone();
        dialog
            .title("Invite people")
            .w(px(480.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(div().text_color(p.secondary).child(
                        "Send this to friends. It works for 7 days, for anyone who has it. \
                         Keep Earlybird open so they can reach you the first time.",
                    ))
                    .child(
                        div()
                            .id("invite-code")
                            .aria_label(code.clone())
                            .test_support()
                            .p_3()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(p.border)
                            .bg(p.bg)
                            .font_family("Consolas")
                            .text_size(px(11.))
                            .flex()
                            .flex_col()
                            .children(lines.iter().map(|l| div().child(l.clone()))),
                    ),
            )
            .footer(div().flex().justify_end().child(
                Button::new("copy").primary().icon(Icon::new(IconName::Copy)).label("Copy invite").on_click(
                    move |_, window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
                        window.push_notification((NotificationType::Success, SharedString::from("Invite copied")), cx);
                        window.close_dialog(cx);
                    },
                ),
            ))
    });
}

/// An "are you sure" pop-up.
pub fn confirm(
    heading: &'static str,
    description: &'static str,
    button: &'static str,
    action: impl Fn(&mut Earlybird, &mut Window, &mut Context<Earlybird>) + 'static,
    window: &mut Window,
    cx: &mut Context<Earlybird>,
) {
    let app = cx.entity();
    let action = Rc::new(action);
    window.open_dialog(cx, move |dialog, _, cx| {
        let p = palette(cx);
        let (app, action) = (app.clone(), action.clone());
        let run: Confirm = Rc::new(move |window, cx| {
            app.update(cx, |app, cx| action(app, window, cx));
        });
        let on_enter = run.clone();
        dialog
            .title(heading)
            .w(px(420.))
            .child(div().text_color(p.secondary).child(description))
            .footer(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(Button::new("cancel").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
                    .child(Button::new("ok").danger().label(button).on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        run(window, cx);
                    })),
            )
            .on_ok(move |_, window, cx| {
                on_enter(window, cx);
                true
            })
    });
}

/// What an admin can do about someone.
pub fn member(app: &mut Earlybird, server: ServerId, key: Key, window: &mut Window, cx: &mut Context<Earlybird>) {
    let (name, role, my_role) = {
        let node = app.client.node();
        let Some(state) = node.server(&server) else { return };
        (state.name_of(&key), state.role_of(&key), state.role_of(&node.me()))
    };
    let entity = cx.entity();
    let fingerprint = hex(&key[..16]);
    window.open_dialog(cx, move |dialog, _, cx| {
        let p = palette(cx);
        let mut actions = div().flex().flex_wrap().gap_2();
        if my_role == Some(Role::Owner) {
            let make = role != Some(Role::Admin);
            let entity = entity.clone();
            actions =
                actions.child(Button::new("admin").label(if make { "Make admin" } else { "Remove admin" }).on_click(
                    move |_, window, cx| {
                        window.close_dialog(cx);
                        entity.update(cx, |app, cx| app.set_admin(server, key, make, window, cx));
                    },
                ));
        }
        if my_role >= Some(Role::Admin) && role < my_role {
            for (id, label, ban, question, explanation) in [
                ("kick", "Kick", false, "Kick this member?", "They can come back with a new invite."),
                ("ban", "Ban", true, "Ban this member?", "They cannot come back unless an admin unbans them."),
            ] {
                let entity = entity.clone();
                actions = actions.child(Button::new(id).danger().label(label).on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    entity.update(cx, |_, cx| {
                        confirm(
                            question,
                            explanation,
                            label,
                            move |app, window, cx| app.remove_member(server, key, ban, window, cx),
                            window,
                            cx,
                        );
                    });
                }));
            }
        }
        dialog.title(name.clone()).w(px(400.)).child(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(div().text_color(p.secondary).child(badge(role).unwrap_or("Member")))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child("Names can be copied. This key fingerprint cannot:")
                        .child(div().font_family("Consolas").child(fingerprint.clone())),
                )
                .child(actions),
        )
    });
}

pub fn settings(app: &mut Earlybird, window: &mut Window, cx: &mut Context<Earlybird>) {
    let entity = cx.entity();
    let (name, me, leavable) = {
        let node = app.client.node();
        let me = node.me();
        let leavable = app.server.and_then(|id| {
            let state = node.server(&id)?;
            matches!(state.role_of(&me), Some(Role::Member | Role::Admin)).then(|| (id, state.name.clone()))
        });
        (node.display_name().unwrap_or_default(), me, leavable)
    };
    let input = cx.new(|cx| InputState::new(window, cx).default_value(name).placeholder("Your name"));
    let network = match app.reach {
        Reach::Internet => {
            "Public relays and address lookup run by the makers of iroh help computers find each other. \
             Messages are encrypted between computers: a relay sees who connects and when, not what is said. \
             People you connect to can see your IP address."
        }
        Reach::ThisComputer => "Local test mode: only copies on this computer can connect.",
    };
    let folder = app.data_dir.display().to_string();
    window.open_dialog(cx, move |dialog, _, cx| {
        let p = palette(cx);
        let section = |label: &'static str| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(p.muted).child(label))
        };
        let note = |text: String| div().text_size(px(12.)).text_color(p.secondary).child(text);
        let save = {
            let (entity, input) = (entity.clone(), input.clone());
            Button::new("save-name").label("Save").on_click(move |_, window, cx| {
                let name = input.read(cx).value().to_string();
                if entity.update(cx, |app, cx| app.save_name(&name, window, cx)) {
                    window.push_notification((NotificationType::Success, SharedString::from("Name saved")), cx);
                }
            })
        };
        let mut content = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(section("YOUR NAME").child(div().flex().gap_2().child(Input::new(&input).flex_1()).child(save)))
            .child(section("YOUR IDENTITY").child(note(format!(
                "Key fingerprint {}. The key is kept in your data folder. Anyone who copies it can act as you; \
                 if you lose it, nobody can give it back.",
                hex(&me[..16])
            ))))
            .child(section("DATA FOLDER").child(note(format!("{folder} (not encrypted on disk)"))))
            .child(
                section("VOICE AND SCREEN SHARING")
                    .child(note(
                        "Sound and shared screens go straight to the people in a channel, encrypted on the way. \
                 Nothing is recorded."
                            .to_owned(),
                    ))
                    .child(div().flex().child({
                        let entity = entity.clone();
                        Button::new("choose-devices").small().label("Choose microphone and speakers").on_click(
                            move |_, window, cx| {
                                window.close_dialog(cx);
                                entity.update(cx, |app, cx| devices(app, window, cx));
                            },
                        )
                    })),
            )
            .child(section("NETWORK").child(note(network.to_owned())));
        if let Some((server, server_name)) = &leavable {
            let (entity, server) = (entity.clone(), *server);
            content = content.child(div().flex().child(
                Button::new("leave").danger().small().label(format!("Leave {server_name}")).on_click(
                    move |_, window, cx| {
                        window.close_dialog(cx);
                        entity.update(cx, |_, cx| {
                            confirm(
                                "Leave this server?",
                                "You stop receiving its messages. You need a new invite to come back.",
                                "Leave",
                                move |app, window, cx| app.leave(server, window, cx),
                                window,
                                cx,
                            );
                        });
                    },
                ),
            ));
        }
        dialog.title("Settings").w(px(500.)).child(content)
    });
}

/// Ctrl+K: type part of a server or channel name and jump there.
pub fn quick_switch(app: &mut Earlybird, window: &mut Window, cx: &mut Context<Earlybird>) {
    let places: Vec<_> = {
        let node = app.client.node();
        node.my_servers()
            .into_iter()
            .filter_map(|id| Some((id, node.server(&id)?)))
            .flat_map(|(id, state)| {
                state.channels.iter().map(move |c| {
                    let voice = c.kind == ChannelKind::Voice;
                    let label = if voice {
                        format!("{} › {} (voice)", state.name, c.name)
                    } else {
                        format!("{} › #{}", state.name, c.name)
                    };
                    (id, c.id, voice, label)
                })
            })
            .collect()
    };
    let entity = cx.entity();
    let input = cx.new(|cx| InputState::new(window, cx).placeholder("Jump to a server or channel"));
    focus_later(&input, window, cx);
    let places = Rc::new(places);
    window.open_dialog(cx, move |dialog, _, cx| {
        let p = palette(cx);
        let query = input.read(cx).value().to_lowercase();
        let found: Vec<_> =
            places.iter().filter(|(_, _, _, label)| label.to_lowercase().contains(&query)).take(8).collect();
        let go = |entity: Entity<Earlybird>, server: ServerId, channel, voice: bool| {
            move |window: &mut Window, cx: &mut App| {
                entity.update(cx, |app, cx| {
                    app.select_server(server, window, cx);
                    if voice {
                        app.join_voice(server, channel, window, cx);
                    } else {
                        app.select_channel(channel, window, cx);
                    }
                });
            }
        };
        let first = found.first().map(|(s, c, v, _)| go(entity.clone(), *s, *c, *v));
        let mut list = div().flex().flex_col().gap(px(1.));
        for (i, (server, channel, voice, label)) in found.iter().enumerate() {
            let go = go(entity.clone(), *server, *channel, *voice);
            list = list.child(
                div()
                    .id(("place", i))
                    .px_2()
                    .py_1()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .when(i == 0, |this| this.bg(p.active))
                    .hover(|s| s.bg(p.hover))
                    .child(label.clone())
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        go(window, cx);
                    }),
            );
        }
        dialog
            .title("Jump to")
            .w(px(440.))
            .child(div().flex().flex_col().gap_2().child(Input::new(&input)).child(list))
            .on_ok(move |_, window, cx| {
                if let Some(first) = &first {
                    first(window, cx);
                }
                true
            })
    });
}
