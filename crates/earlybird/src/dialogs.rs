//! The pop-ups that ask for something.

use std::rc::Rc;

use earlybird_core::{ChannelKind, EventId, Key, MIN_PASSPHRASE_CHARS, ServerId, Ticket, now_ms};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable, Icon, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::{BACKED_UP, Earlybird};
use crate::design::{Design, corner, is_skies, letters};
use crate::home::way;
use crate::model::Who;
use crate::pages::{Page, Place};
use crate::settings::Section;
use crate::skies::start;
use crate::theme::palette;
use crate::{about, channels, hush, sidebar, talks};

/// What a dialog's button does, shared with its Enter key. `bool`: close the dialog.
type Submit = Rc<dyn Fn(&mut Window, &mut App) -> bool>;
type Confirm = Rc<dyn Fn(&mut Window, &mut App)>;

/// The rail's button: create or join.
pub fn add(window: &mut Window, cx: &mut Context<Earlybird>) {
    let app = cx.entity();
    window.open_dialog(cx, move |dialog, _, cx| {
        let (first, second, third) = (app.clone(), app.clone(), app.clone());
        let create = way("add-create", IconName::Plus, "Create a server", "A new place, with you in charge.", cx)
            .test_support()
            .on_click(move |_, window, cx| {
                window.close_dialog(cx);
                first.update(cx, |app, cx| create_server(app, window, cx));
            });
        let join = way("add-join", IconName::Mail, "Join with an invite", "Paste what a friend sent you.", cx)
            .test_support()
            .on_click(move |_, window, cx| {
                window.close_dialog(cx);
                second.update(cx, |_, cx| self::join("", window, cx));
            });
        let back = way("add-saved", IconName::ArchiveRestore, "Open a saved server", "From a file you kept.", cx)
            .test_support()
            .on_click(move |_, window, cx| {
                window.close_dialog(cx);
                third.update(cx, |_, cx| about::bring_back(window, cx));
            });
        let ways = div().flex().flex_col().gap_3().child(create).child(join).child(back);
        dialog.title("Add a server").w(px(440.)).child(ways)
    });
}

/// Moves the keyboard to a pop-up's text box once it is open. Any earlier, and the pop-up would later give the keyboard
/// back to its own box, which is gone by then.
pub fn focus_later(input: &Entity<InputState>, window: &mut Window, cx: &mut App) {
    let input = input.clone();
    window.defer(cx, move |window, cx| input.update(cx, |s, cx| s.focus(window, cx)));
}

/// A pop-up with one text box. `submit` returns whether to close it.
pub fn form(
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
                    .child(
                        Button::new("cancel").ghost().label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(Button::new("ok").primary().label(button).on_click(move |_, window, cx| {
                        if run(window, cx) {
                            window.close_dialog(cx);
                        }
                    })),
            )
            .on_ok(move |_, window, cx| on_enter(window, cx))
    });
}

pub fn create_server(app: &Earlybird, window: &mut Window, cx: &mut Context<Earlybird>) {
    if is_skies(cx) {
        return start::create(app, window, cx);
    }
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

/// Typing or pasting an invite, and waiting while it is looked up.
struct Joiner {
    app: Entity<Earlybird>,
    input: Entity<InputState>,
    problem: Option<SharedString>,
    looking: bool,
    work: Task<()>,
}

/// Asks for an invite. `code` is one to start with.
pub fn join(code: &str, window: &mut Window, cx: &mut Context<Earlybird>) {
    let app = cx.entity();
    let input = cx.new(|cx| InputState::new(window, cx).placeholder("Earlybird/…").default_value(code.to_owned()));
    focus_later(&input, window, cx);
    let joiner = cx.new(|_| Joiner { app, input, problem: None, looking: false, work: Task::ready(()) });
    window.open_dialog(cx, move |dialog, _, _| {
        let on_enter = joiner.clone();
        dialog.title("Join a server").w(px(460.)).child(joiner.clone()).on_ok(move |_, window, cx| {
            on_enter.update(cx, |this, cx| this.go(false, window, cx));
            // It closes by itself, once the invite proves good.
            false
        })
    });
}

impl Joiner {
    /// `first`: to see the server before joining it.
    fn go(&mut self, first: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.looking {
            return;
        }
        let code = self.input.read(cx).value();
        (self.looking, self.problem) = (true, None);
        cx.notify();
        if Ticket::is_for_a_call(&code) {
            self.visit(&code, window, cx);
            return;
        }
        let found = self.app.read(cx).client.read_invite(&code);
        self.work = cx.spawn_in(window, async move |this, cx| {
            let found = found.recv().await.unwrap_or_else(|_| Err(anyhow::anyhow!("the network has stopped")));
            let _ = this.update_in(cx, |this, window, cx| {
                this.looking = false;
                let client = this.app.read(cx).client.clone();
                let joined = found.and_then(|code| if first { client.look(code) } else { client.accept(code) });
                match joined {
                    Ok(server) => {
                        window.close_dialog(cx);
                        this.app.update(cx, |app, cx| app.select_server(server, window, cx));
                    }
                    Err(error) => this.problem = Some(format!("That did not work: {error:#}.").into()),
                }
                cx.notify();
            });
        });
    }
}

impl Joiner {
    /// Goes into a call as a guest.
    fn visit(&mut self, code: &str, window: &mut Window, cx: &mut Context<Self>) {
        let place = self.app.read(cx).client.visit(code);
        self.work = cx.spawn_in(window, async move |this, cx| {
            let place = place.recv().await.unwrap_or_else(|_| Err(anyhow::anyhow!("the network has stopped")));
            let _ = this.update_in(cx, |this, window, cx| {
                this.looking = false;
                match place {
                    Ok(place) => {
                        window.close_dialog(cx);
                        this.app.update(cx, |app, cx| app.join_voice(place.server, place.channel, window, cx));
                    }
                    Err(error) => this.problem = Some(format!("That did not work: {error:#}.").into()),
                }
                cx.notify();
            });
        });
    }
}

impl Render for Joiner {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_color(p.secondary)
                    .child("Paste or type the invite a friend sent you, to a server or to a call."),
            )
            .child(Input::new(&self.input))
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
                        Button::new("look-first")
                            .label("Look first")
                            .disabled(self.looking)
                            .on_click(cx.listener(|this, _, window, cx| this.go(true, window, cx))),
                    )
                    .child(
                        Button::new("ok")
                            .primary()
                            .label(if self.looking { "Looking it up…" } else { "Join" })
                            .disabled(self.looking)
                            .on_click(cx.listener(|this, _, window, cx| this.go(false, window, cx))),
                    ),
            )
    }
}

/// An invite being made, and then shown.
struct Invitation {
    app: Entity<Earlybird>,
    /// To this server, or else to the call we are in.
    server: Option<ServerId>,
    code: Option<SharedString>,
    /// Why there is no short one.
    problem: Option<SharedString>,
    _work: Task<()>,
}

pub fn invite(app: &mut Earlybird, server: ServerId, window: &mut Window, cx: &mut Context<Earlybird>) {
    let made = app.client.short_invite(server);
    show_invitation(Some(server), "Invite people", made, window, cx);
}

/// Lets someone into the call who is not on the server.
pub fn invite_guest(app: &mut Earlybird, window: &mut Window, cx: &mut Context<Earlybird>) {
    let made = app.client.invite_guest();
    show_invitation(None, "Invite a guest", made, window, cx);
}

fn show_invitation(
    server: Option<ServerId>,
    title: &'static str,
    made: async_channel::Receiver<anyhow::Result<String>>,
    window: &mut Window,
    cx: &mut Context<Earlybird>,
) {
    let app = cx.entity();
    let invitation = cx.new(|cx| Invitation {
        app,
        server,
        code: None,
        problem: None,
        _work: cx.spawn(async move |this, cx| {
            let made = made.recv().await;
            let _ = this.update(cx, |this: &mut Invitation, cx| {
                this.show(made.unwrap_or_else(|_| Err(anyhow::anyhow!("the network has stopped"))), cx);
            });
        }),
    });
    window.open_dialog(cx, move |dialog, _, _| dialog.title(title).w(px(480.)).child(invitation.clone()));
}

impl Invitation {
    fn show(&mut self, made: anyhow::Result<String>, cx: &mut Context<Self>) {
        let made = match (made, self.server) {
            (Err(error), Some(server)) => {
                // The long kind holds everything itself.
                self.problem = Some(format!("No short invite this time: {error:#}. This long one works too.").into());
                self.app.read(cx).client.invite_code(server)
            }
            (made, _) => made,
        };
        match made {
            Ok(code) => self.code = Some(code.into()),
            Err(error) => self.problem = Some(format!("That did not work: {error:#}.").into()),
        }
        cx.notify();
    }
}

impl Render for Invitation {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let waiting = self.code.is_none() && self.problem.is_none();
        let about = match self.server {
            Some(_) => {
                "Send this to friends. It works for 7 days, for anyone who has it. \
                 Keep Earlybird open so they can reach you the first time."
            }
            None => {
                "For friends with Earlybird who are not on this server. They come into this call and see nothing else. \
                 It works for 12 hours, for anyone who has it, while you have Earlybird open. Everyone in the call and \
                 the guest learn each other's names and network addresses."
            }
        };
        let copy = self.code.clone().map(|code| {
            Button::new("copy").primary().icon(Icon::new(IconName::Copy)).label("Copy invite").on_click(
                move |_, window, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(code.to_string()));
                    window.push_notification((NotificationType::Success, SharedString::from("Invite copied")), cx);
                    window.close_dialog(cx);
                },
            )
        });
        let code = self.code.as_ref().map(|code| match code.len() {
            // One to read out or type over.
            ..=30 => big_code("invite-code", code, cx),
            _ => code_box("invite-code", code, cx).into_any_element(),
        });
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_color(p.secondary).child(about))
            .when(waiting, |this| {
                this.child(div().py_4().flex().justify_center().child(Spinner::new().color(p.secondary)))
            })
            .children(self.problem.clone().map(|problem| div().text_color(p.secondary).child(problem)))
            .children(code)
            .children(copy.map(|copy| div().flex().justify_end().child(copy)))
    }
}

/// A short code, large enough to read out.
pub fn big_code(id: &'static str, code: &SharedString, cx: &App) -> AnyElement {
    let p = palette(cx);
    div()
        .id(id)
        .aria_label(code.clone())
        .test_support()
        .py_4()
        .rounded(corner(8., cx))
        .bg(p.rail)
        .text_center()
        .text_size(px(26.))
        .font_family("Consolas")
        .text_color(p.bright)
        .child(code.clone())
        .into_any_element()
}

/// Text to copy, broken into lines so it fits; reading it back ignores the line breaks.
fn code_box(id: &'static str, code: &str, cx: &App) -> impl IntoElement {
    let p = palette(cx);
    let lines = code.as_bytes().chunks(52).map(|c| div().child(String::from_utf8_lossy(c).into_owned()));
    div()
        .id(id)
        .aria_label(code.to_owned())
        .test_support()
        .p_3()
        .rounded(corner(4., cx))
        .bg(p.rail)
        .font_family("Consolas")
        .text_size(letters(11., cx))
        .flex()
        .flex_col()
        .children(lines)
}

/// Two boxes and a button. `submit` gets what is in them and returns whether to close the pop-up.
fn two_box_form(
    heading: &'static str,
    description: String,
    boxes: [Entity<InputState>; 2],
    button: &'static str,
    submit: impl Fn(&mut Earlybird, [String; 2], &mut Window, &mut Context<Earlybird>) -> bool + 'static,
    window: &mut Window,
    cx: &mut Context<Earlybird>,
) {
    let app = cx.entity();
    focus_later(&boxes[0], window, cx);
    let submit = Rc::new(submit);
    window.open_dialog(cx, move |dialog, _, cx| {
        let p = palette(cx);
        let run: Submit = Rc::new({
            let (app, boxes, submit) = (app.clone(), boxes.clone(), submit.clone());
            move |window, cx| {
                let values = boxes.each_ref().map(|input| input.read(cx).value().to_string());
                app.update(cx, |app, cx| submit(app, values, window, cx))
            }
        });
        let on_enter = run.clone();
        dialog
            .title(heading)
            .w(px(480.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(div().text_color(p.secondary).child(description.clone()))
                    .children(boxes.iter().map(Input::new)),
            )
            .footer(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("cancel").ghost().label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(Button::new("ok").primary().label(button).on_click(move |_, window, cx| {
                        if run(window, cx) {
                            window.close_dialog(cx);
                        }
                    })),
            )
            .on_ok(move |_, window, cx| on_enter(window, cx))
    });
}

/// Making a backup of the identity: choose a passphrase, then copy the result.
pub fn back_up(window: &mut Window, cx: &mut Context<Earlybird>) {
    let boxes = ["Passphrase", "The same passphrase again"]
        .map(|hint| cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(hint)));
    two_box_form(
        "Back up your identity",
        format!(
            "The backup is a piece of text, locked with a passphrase of at least {MIN_PASSPHRASE_CHARS} characters. \
             Four unrelated words work well. Without the passphrase the backup is useless, and nobody can reset it."
        ),
        boxes,
        "Continue",
        |app, [passphrase, again], window, cx| {
            let sealed = if passphrase == again {
                let backup = app.client.node().backup();
                backup.seal(&passphrase)
            } else {
                Err(anyhow::anyhow!("the two passphrases are different"))
            };
            match sealed {
                Ok(code) => {
                    let app = cx.entity();
                    // Once this pop-up has closed.
                    window.defer(cx, move |window, cx| app.update(cx, |_, cx| show_backup(code, window, cx)));
                    true
                }
                Err(error) => app.report(Err(error), window, cx),
            }
        },
        window,
        cx,
    );
}

fn show_backup(code: String, window: &mut Window, cx: &mut Context<Earlybird>) {
    let entity = cx.entity();
    window.open_dialog(cx, move |dialog, _, cx| {
        let p = palette(cx);
        let (entity, code) = (entity.clone(), code.clone());
        dialog
            .title("Your backup")
            .w(px(480.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(div().text_color(p.secondary).child(
                        "Keep this somewhere other than this PC, such as a password manager. To use it, choose \
                         \"Restore a backup\" when you first open Earlybird, then ask a friend for a new invite. \
                         Messages are not in it: your friends have them. Use one identity on one PC at a time.",
                    ))
                    .child(code_box("backup-code", &code, cx)),
            )
            .footer(div().flex().justify_end().child(
                Button::new("copy").primary().icon(Icon::new(IconName::Copy)).label("Copy backup").on_click(
                    move |_, window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
                        entity.update(cx, |app, cx| {
                            let saved = app.client.node().set_setting(BACKED_UP, &now_ms().to_string());
                            app.report(saved, window, cx);
                        });
                        let message = "Backup copied. Paste it somewhere safe.";
                        window.push_notification((NotificationType::Success, SharedString::from(message)), cx);
                        window.close_dialog(cx);
                    },
                ),
            ))
    });
}

pub fn restore(window: &mut Window, cx: &mut Context<Earlybird>) {
    let boxes = [
        cx.new(|cx| InputState::new(window, cx).placeholder("earlybird-key:…")),
        cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("Passphrase")),
    ];
    two_box_form(
        "Restore a backup",
        "Paste the backup you made on your other PC, and its passphrase. Stop using Earlybird there: \
         one identity on two PCs loses messages."
            .to_owned(),
        boxes,
        "Restore",
        |app, [code, passphrase], window, cx| app.restore(&code, &passphrase, window, cx),
        window,
        cx,
    );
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
    // Enter only reaches a pop-up that holds the keyboard.
    let focus = cx.focus_handle();
    window.defer(cx, {
        let focus = focus.clone();
        move |window, cx| window.focus(&focus, cx)
    });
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
            .child(div().track_focus(&focus).text_color(p.secondary).child(description))
            .footer(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("cancel").ghost().label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)),
                    )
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

/// Where one can jump to.
#[derive(Clone, Copy)]
pub enum Goal {
    Channel(ServerId, EventId),
    /// Joining is what one does with it.
    Voice(ServerId, EventId),
    Person(Key),
    Page(Place),
}

pub struct Found {
    goal: Goal,
    pub name: String,
    /// What it belongs to.
    pub on: String,
    pub icon: IconName,
    /// How much is new there.
    pub new: usize,
}

impl Found {
    /// Whether this is a page of the settings.
    pub fn is_page(&self) -> bool {
        matches!(self.goal, Goal::Page(_))
    }

    pub fn conversation(&self) -> Option<(ServerId, EventId)> {
        if let Goal::Channel(server, channel) = self.goal { Some((server, channel)) } else { None }
    }

    pub fn go(&self, app: &Entity<Earlybird>) -> impl Fn(&mut Window, &mut App) + 'static + use<> {
        let (app, goal) = (app.clone(), self.goal);
        move |window, cx| {
            app.update(cx, |app, cx| match goal {
                Goal::Channel(server, channel) => app.open_channel(server, channel, window, cx),
                Goal::Voice(server, channel) => {
                    app.select_server(server, window, cx);
                    app.join_voice(server, channel, window, cx);
                }
                Goal::Person(key) => app.message(key, window, cx),
                Goal::Page(place) => app.open_page(place, window, cx),
            });
        }
    }
}

/// Everything there is to find: first where one can be, then people, then what there is to set.
pub fn everything(app: &Earlybird) -> Vec<Found> {
    let node = app.client.node();
    let states: Vec<_> = node.my_servers().into_iter().filter_map(|id| Some((id, node.server(&id)?))).collect();
    let channels = states.iter().flat_map(|(server, state)| {
        state.channels.iter().map(|c| Found {
            goal: if c.kind == ChannelKind::Voice { Goal::Voice(*server, c.id) } else { Goal::Channel(*server, c.id) },
            name: c.name.clone(),
            on: state.name.clone(),
            icon: channels::icon_of(c),
            new: hush::news(&node, server, &c.id),
        })
    });
    let talks = node.talks().into_iter().map(|id| Found {
        goal: Goal::Channel(id, id),
        name: talks::title(&node, &id),
        on: "Private".into(),
        icon: IconName::Lock,
        new: hush::news(&node, &id, &id),
    });
    let mut found: Vec<_> = channels.chain(talks).collect();
    // Whoever has a conversation with us is among those already.
    let pairs = node.talks().into_iter().filter_map(|id| node.talk(&id)).filter(|talk| talk.is_pair());
    let written: Vec<Key> = pairs.flat_map(|talk| talk.people().iter().copied()).collect();
    let others = node.people().into_iter().filter(|key| !written.contains(key));
    let mut people: Vec<_> = others.filter_map(|key| Who::find(&node, None, &key)).collect();
    people.sort_by_key(|who| who.name.to_lowercase());
    // They only have a conversation once something was written there.
    let me = node.me();
    if app.design == Design::Simple && !node.talks().iter().any(|id| talks::is_notes(&node, id)) {
        found.push(Found {
            goal: Goal::Person(me),
            name: "Notes to self".into(),
            on: "Private".into(),
            icon: IconName::Pencil,
            new: 0,
        });
    }
    found.extend(people.into_iter().map(|who| Found {
        goal: Goal::Person(who.key),
        name: who.name.to_string(),
        on: "Write to them".into(),
        icon: IconName::User,
        new: 0,
    }));
    found.extend(Section::ALL.into_iter().map(|(section, icon, name)| Found {
        goal: Goal::Page(Place::App(section)),
        name: name.into(),
        on: "Settings".into(),
        icon,
        new: 0,
    }));
    found.extend(states.iter().flat_map(|(server, state)| {
        let shown = Page::ALL.into_iter().filter(|(page, ..)| page.is_shown(&node, app.sight, server));
        shown.map(|(page, icon, name)| Found {
            goal: Goal::Page(Place::Server(*server, page)),
            name: name.into(),
            on: format!("{} settings", state.name),
            icon,
            new: 0,
        })
    }));
    found
}

/// Ctrl+K: type part of the name of a server, a channel, somebody or a page of the settings, and go there.
pub fn quick_switch(app: &mut Earlybird, window: &mut Window, cx: &mut Context<Earlybird>) {
    let title = if is_skies(cx) { "Find anything" } else { "Jump to" };
    let hint = "A server, channel, person or setting";
    let cx_app = cx.entity();
    find((title, hint), everything(app), move |one| Box::new(one.go(&cx_app)), window, cx);
}

/// Every conversation, to open beside the one that is open.
pub fn find_beside(app: &mut Earlybird, window: &mut Window, cx: &mut Context<Earlybird>) {
    let talks =
        everything(app).into_iter().filter(|one| matches!(one.goal, Goal::Channel(..) | Goal::Person(_))).collect();
    let app = cx.entity();
    let open = move |one: &Found| -> Go {
        let (app, goal) = (app.clone(), one.goal);
        Box::new(move |window, cx| {
            app.update(cx, |app, cx| match goal {
                Goal::Channel(server, channel) => app.open_beside(server, channel, window, cx),
                Goal::Person(key) => match app.client.arrange(|node| node.open_talk(key)) {
                    Ok(talk) => app.open_beside(talk, talk, window, cx),
                    Err(error) => {
                        app.report(Err(error), window, cx);
                    }
                },
                _ => {}
            });
        })
    };
    find(("Open beside this", "A channel or somebody you write to"), talks, open, window, cx);
}

type Go = Box<dyn Fn(&mut Window, &mut App)>;

fn find(
    (title, hint): (&'static str, &'static str),
    everything: Vec<Found>,
    open: impl Fn(&Found) -> Go + 'static,
    window: &mut Window,
    cx: &mut Context<Earlybird>,
) {
    /// How many are shown.
    const MOST: usize = 8;
    let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
    focus_later(&input, window, cx);
    window.open_dialog(cx, move |dialog, _, cx| {
        let p = palette(cx);
        let query = input.read(cx).value().trim().to_lowercase();
        let (mut found, mut further) = (Vec::new(), Vec::new());
        for one in everything.iter() {
            let (name, on) = (one.name.to_lowercase(), one.on.to_lowercase());
            // What starts with it comes before what only has it somewhere, or belongs to something that does.
            if name.starts_with(&query) {
                found.push(one);
            } else if query.split_whitespace().all(|word| name.contains(word) || on.contains(word)) {
                further.push(one);
            }
        }
        if query.is_empty() {
            // Where something is new is where one most likely wants to go.
            found.sort_by_key(|one| one.new == 0);
        }
        found.extend(further);
        found.truncate(MOST);
        let first = found.first().map(|one| open(one));
        let mut list = div().flex().flex_col().gap(px(2.));
        if found.is_empty() {
            list = list.child(div().px_2().py_1().text_color(p.muted).child("Nothing by that name."));
        }
        for (i, one) in found.into_iter().enumerate() {
            let go = open(one);
            list = list.child(
                sidebar::place(("place", i), one.icon, one.name.clone(), i == 0, false, cx)
                    .when(is_skies(cx), |this| this.h(px(44.)).px_3().gap(px(12.)).rounded(px(12.)))
                    .aria_label(format!("{} on {}", one.name, one.on))
                    .test_support()
                    .child(div().flex_none().text_size(letters(12., cx)).text_color(p.secondary).child(one.on.clone()))
                    .when(one.new > 0, |this| this.child(sidebar::count_badge(one.new, cx)))
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        go(window, cx);
                    }),
            );
        }
        dialog
            .title(title)
            .w(px(if is_skies(cx) { 520. } else { 460. }))
            .child(div().flex().flex_col().gap_3().child(Input::new(&input)).child(list))
            .on_ok(move |_, window, cx| {
                if let Some(first) = &first {
                    first(window, cx);
                }
                true
            })
    });
}
