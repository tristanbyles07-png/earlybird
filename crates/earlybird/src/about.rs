//! What a server is about and its rules, seeing it before joining, and keeping it in a file.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, ensure};
use earlybird_core::{Archive, ChannelKind, MAX_ARCHIVE_BYTES, Power, ServerId, ServerState};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::component::{Icon, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::design::{corner, is_skies, letters, style};
use crate::files;
use crate::format::{colour_among, initials, local, moment};
use crate::model::{Who, in_words};
use crate::pages::{Draft, Inside, head, note, part, warning};
use crate::profile::{face, small_heading};
use crate::roles;
use crate::skies::start;
use crate::theme::palette;

/// A server's own description and rules, for whoever may not change them and whoever is only looking.
fn described(state: &ServerState, cx: &App) -> Vec<AnyElement> {
    let p = palette(cx);
    let part = |heading: &'static str, id: &'static str, text: &str| {
        let words = div().id(id).aria_label(text.to_owned()).test_support().text_color(p.text).child(text.to_owned());
        div().flex().flex_col().gap_2().child(small_heading(heading, cx)).child(words).into_any_element()
    };
    let about = (!state.about.is_empty()).then(|| part("ABOUT", "server-about", &state.about));
    let rules = (!state.rules.is_empty()).then(|| part("RULES", "server-rules", &state.rules));
    about.into_iter().chain(rules).collect()
}

struct Writing {
    app: Entity<Earlybird>,
    server: ServerId,
    about: Entity<TextareaState>,
    rules: Entity<TextareaState>,
    problem: Option<SharedString>,
    draft: Draft,
    _typing: [Subscription; 2],
}

/// The page with what the server is about, which admins can change.
pub fn page(app: &Earlybird, server: ServerId, window: &mut Window, cx: &mut Context<Earlybird>) -> Inside {
    let (about, rules) = {
        let node = app.client.node();
        node.server(&server).map(|s| (s.about.clone(), s.rules.clone())).unwrap_or_default()
    };
    let (app, draft) = (cx.entity(), Draft::default());
    let kept = draft.clone();
    let writing = cx.new(|cx| {
        let mut area = |hint: &'static str, text: String, lines: (usize, usize)| {
            cx.new(|cx| {
                TextareaState::new(window, cx).auto_grow(lines.0, lines.1).placeholder(hint).default_value(text)
            })
        };
        let about = area("Where we play on Fridays", about, (3, 6));
        let rules = area("Be kind.", rules, (6, 14));
        let typing = [&about, &rules].map(|area| {
            cx.subscribe(area, |_: &mut Writing, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
        });
        Writing { app, server, about, rules, problem: None, draft: kept, _typing: typing }
    });
    Inside::draft(writing, draft)
}

impl Writing {
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (about, rules) = (self.about.read(cx).value(), self.rules.read(cx).value());
        let server = self.server;
        let result = self.app.update(cx, |app, cx| {
            let result = app.client.act(server, |node| node.set_about(server, &about, &rules));
            app.refresh(window, cx);
            result
        });
        self.problem = result.as_ref().err().map(|error| format!("That did not work: {error:#}.").into());
        if result.is_ok() {
            self.draft.saved();
        }
        cx.notify();
    }
}

impl Render for Writing {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = div().max_w(px(680.));
        let (may, parts, kept) = {
            let app = self.app.read(cx);
            let node = app.client.node();
            let state = node.server(&self.server);
            let may = roles::may(&node, app.sight, &self.server, Power::Rules);
            let kept = state.map(|state| (state.about.clone(), state.rules.clone())).unwrap_or_default();
            (may, state.map(|state| described(state, cx)).unwrap_or_default(), kept)
        };
        if !may {
            let none = parts.is_empty().then(|| {
                note("Nothing is written here yet. Whoever looks after this server can say what it is about.", cx)
            });
            let about = "What this server is for, and what to keep to.";
            let inside = div().flex().flex_col().gap(px(20.)).children(parts).children(none);
            return page.child(head("About and rules", about, None, cx)).child(inside);
        }
        let written = [&self.about, &self.rules].map(|area| area.read(cx).value().trim().to_owned());
        let changed = written != [kept.0.trim(), kept.1.trim()];
        let save = self.draft.button("save-about", "Save", changed);
        let save = save.on_click(cx.listener(|this, _, window, cx| this.save(window, cx)));
        page.child(head("About and rules", "Whoever joins from now on is shown these first.", None, cx))
            .child(part("ABOUT", cx).child(Textarea::new(&self.about)))
            .child(part("RULES", cx).mt(px(20.)).child(Textarea::new(&self.rules)))
            .children(warning("about-problem", &self.problem, cx).map(|warning| div().mt_3().child(warning)))
            .child(div().mt(px(18.)).flex().child(save))
    }
}

/// A server we are looking at, before joining it.
pub fn look(app: &Earlybird, server: ServerId, cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    let node = app.client.node();
    let Some(state) = node.looking_at(&server) else { return div().flex_1().into_any_element() };
    let people: Vec<Who> = state.members.keys().take(8).map(|key| Who::on(state, key)).collect();
    let online = state.members.keys().filter(|key| app.client.is_online(key)).count();
    let count = match state.members.len() {
        1 => "1 person".to_owned(),
        n => format!("{n} people"),
    };
    let channels: Vec<String> = state
        .channels
        .iter()
        .filter(|c| c.kind != ChannelKind::Thread && c.gathering.is_none())
        .map(|c| if c.kind == ChannelKind::Voice { c.name.clone() } else { format!("#{}", c.name) })
        .collect();
    let first = state.channels_of(ChannelKind::Text).next();
    let said = first.map_or(&[][..], |c| state.messages(&c.id));
    let latest: Vec<_> = said[said.len().saturating_sub(4)..]
        .iter()
        .map(|m| (Who::on(state, &m.author), in_words(state, &m.text), moment(m.ts)))
        .collect();
    let (name, parts, has_rules) = (state.name.clone(), described(state, cx), !state.rules.is_empty());
    drop(node);

    let faces: Vec<_> = people.iter().map(|who| face(app, who, 28., false, cx)).collect();
    let lines: Vec<_> = latest
        .into_iter()
        .map(|(who, text, at)| {
            let head = div().flex().items_baseline().gap_2();
            let name = div().font_weight(FontWeight::SEMIBOLD).text_color(p.bright).child(who.name.clone());
            let head = head.child(name).child(div().text_size(letters(11., cx)).text_color(p.muted).child(at));
            div()
                .flex()
                .gap_3()
                .child(face(app, &who, 28., false, cx))
                .child(div().flex_1().min_w_0().child(head).child(div().line_clamp(3).text_ellipsis().child(text)))
        })
        .collect();
    let heading = |text: &'static str, cx: &App| small_heading(text, cx);
    let channels = div().text_color(p.text).child(channels.join(", "));
    let channels = div().flex().flex_col().gap_2().child(heading("CHANNELS", cx)).child(channels).into_any_element();
    let picture = div()
        .flex_none()
        .size(px(64.))
        .rounded(px(18.))
        .flex()
        .items_center()
        .justify_center()
        .bg(colour_among(&server, &app.client.node().my_servers()))
        .text_color(rgb(0xFFFFFF))
        .text_size(px(24.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(initials(&name));
    let top = div().flex().items_center().gap_4().child(picture).child(
        div()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .truncate()
                    .text_size(px(22.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(p.bright)
                    .child(name.clone()),
            )
            .child(div().text_color(p.secondary).child(format!("{count}, {online} here now"))),
    );
    let skies = start::top_of_look(app, server, cx).filter(|_| is_skies(cx));
    let join = if has_rules { "Agree and join" } else { "Join" };
    let buttons = div()
        .flex()
        .justify_end()
        .gap_2()
        .child(Button::new("not-now").ghost().label("Not now").on_click(cx.listener(move |app, _, window, cx| {
            app.cancel_join(server, window, cx);
        })))
        .child(Button::new("enter").primary().label(join).on_click(cx.listener(move |app, _, window, cx| {
            let result = app.client.enter(server);
            if app.report(result, window, cx) {
                app.select_server(server, window, cx);
            }
        })));
    let card = div()
        .id("look")
        .aria_label(format!("Looking at {name}"))
        .test_support()
        .max_h_full()
        .flex()
        .flex_col()
        .map(|this| match skies {
            Some(_) => this.w(px(start::LOOK)).max_w_full().rounded(px(28.)).overflow_hidden().bg(p.elevated),
            None => {
                this.w(px(520.)).max_w_full().pt_2().rounded(px(12.)).bg(p.surface).border_1().border_color(p.border)
            }
        });
    let faces = skies.is_none().then(|| div().flex().gap_1().children(faces));
    let top = skies.unwrap_or_else(|| div().px_6().pt_4().child(top));
    let inside = div()
        .min_h_0()
        .px_6()
        .pt_4()
        .pb_6()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .id("look-inside")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_4()
                .children(faces)
                // Side by side, as far as there is room.
                .child(div().flex().flex_wrap().gap_x_6().gap_y_4().children(
                    parts.into_iter().chain([channels]).map(|part| div().flex_1().min_w(px(230.)).child(part)),
                ))
                .when(!lines.is_empty(), |this| {
                    this.child(div().flex().flex_col().gap_3().child(heading("LATEST", cx)).children(lines))
                }),
        )
        .child(
            div()
                .text_size(px(style(cx).small))
                .text_color(p.muted)
                .child("Nobody is told that you are looking, except the PC of whoever invited you."),
        )
        .child(buttons);
    div()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .p_6()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .bg(p.bg)
        .child(card.child(top).child(inside))
        .into_any_element()
}

/// Asks for a folder, then writes the server there twice: whole, to bring back, and as plain text, to read.
pub fn save(app: &mut Earlybird, server: ServerId, window: &mut Window, cx: &mut Context<Earlybird>) {
    let picked = files::pick(true, "Save it here", cx);
    let _ = app;
    cx.spawn_in(window, async move |this, cx| {
        let folder = match picked.await {
            Ok(folders) => folders.into_iter().next(),
            Err(error) => {
                let _ = this.update_in(cx, |app, window, cx| app.report(Err(error), window, cx));
                return;
            }
        };
        let Some(folder) = folder else { return };
        let made = this.update(cx, |app, _| -> Result<(String, Vec<u8>, String)> {
            let node = app.client.node();
            let name = node.server(&server).context("no such server")?.name.clone();
            let when = |ts| local(ts).format("%Y-%m-%d %H:%M").to_string();
            Ok((name, node.save_server(&server)?, node.write_out(&server, when)?))
        });
        let Ok(made) = made else { return };
        let written = cx.background_executor().spawn(async move { write(&folder, made?) }).await;
        let _ = this.update_in(cx, |app, window, cx| match written {
            Ok(file) => {
                let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let note = Notification::success(format!("Saved as {name}. Click here to see it. It is not locked."))
                    .autohide(false)
                    .on_click(move |_, _, cx| cx.reveal_path(&file));
                window.push_notification(note, cx);
            }
            Err(error) => {
                app.report(Err(error), window, cx);
            }
        });
    })
    .detach();
}

fn write(folder: &Path, (name, whole, text): (String, Vec<u8>, String)) -> Result<PathBuf> {
    let today = chrono::Local::now().format("%Y-%m-%d");
    let stem = files::free_name(folder, &format!("{name} {today}"), &["earlybird", "txt"])?;
    let file = folder.join(format!("{stem}.earlybird"));
    std::fs::write(&file, whole).with_context(|| format!("cannot write to {}", folder.display()))?;
    std::fs::write(folder.join(format!("{stem}.txt")), text)?;
    Ok(file)
}

fn read(path: &Path) -> Result<Archive> {
    let size = std::fs::metadata(path).context("cannot read that file")?.len();
    ensure!(size <= MAX_ARCHIVE_BYTES, "that file is too large");
    Archive::read(&std::fs::read(path).context("cannot read that file")?)
}

/// Asks for a saved server, then what to do with it.
pub fn bring_back(window: &mut Window, cx: &mut Context<Earlybird>) {
    let picked = files::pick(false, "Open", cx);
    cx.spawn_in(window, async move |this, cx| {
        let found = match picked.await {
            Ok(files) => match files.into_iter().next() {
                Some(file) => cx.background_executor().spawn(async move { read(&file) }).await,
                None => return,
            },
            Err(error) => Err(error),
        };
        let _ = this.update_in(cx, |app, window, cx| match found {
            Ok(archive) => offer(app, archive, window, cx),
            Err(error) => {
                app.report(Err(error), window, cx);
            }
        });
    })
    .detach();
}

struct Offer {
    app: Entity<Earlybird>,
    archive: Option<Arc<Archive>>,
    name: Entity<InputState>,
    /// Whether we were on it, and it was not deleted since.
    ours: bool,
    problem: Option<SharedString>,
}

fn offer(app: &mut Earlybird, archive: Archive, window: &mut Window, cx: &mut Context<Earlybird>) {
    let ours = {
        let node = app.client.node();
        let deleted = node.server(&archive.state().id).is_some_and(|state| state.deleted.is_some());
        !deleted && archive.state().members.contains_key(&node.me())
    };
    let app = cx.entity();
    let name = archive.state().name.clone();
    let offer = cx.new(|cx| {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Server name").default_value(name));
        Offer { app, archive: Some(Arc::new(archive)), name, ours, problem: None }
    });
    window.open_dialog(cx, move |dialog, _, _| dialog.title("A saved server").w(px(480.)).child(offer.clone()));
}

impl Offer {
    fn go(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(archive) = self.archive.take() else { return };
        let client = self.app.read(cx).client.clone();
        let name = self.name.read(cx).value().trim().to_owned();
        let result = if back {
            match Arc::try_unwrap(archive) {
                Ok(archive) => client.arrange(|node| node.bring_back(archive)),
                Err(archive) => {
                    self.archive = Some(archive);
                    return;
                }
            }
        } else {
            let result = client.arrange(|node| node.start_like(&archive, &name).map(|(server, _)| server));
            self.archive = Some(archive);
            result
        };
        match result {
            Ok(server) => {
                window.close_dialog(cx);
                self.app.update(cx, |app, cx| app.select_server(server, window, cx));
            }
            Err(error) => self.problem = Some(format!("That did not work: {error:#}.").into()),
        }
        cx.notify();
    }
}

impl Render for Offer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let about = self.archive.as_ref().map(|archive| {
            let state = archive.state();
            let said: usize = state.channels.iter().map(|c| state.messages(&c.id).len()).sum();
            let count = |n: usize, one: &str, more: &str| if n == 1 { one.to_owned() } else { format!("{n} {more}") };
            let people = count(state.members.len(), "1 person", "people");
            format!("{}: {people}, {}.", state.name, count(said, "1 message", "messages"))
        });
        let ready = self.archive.is_some();
        let back =
            (self.ours && ready).then(|| {
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(div().flex_1().min_w_0().text_color(p.secondary).child(
                        "Bring it back: everything is as it was. If others still have it, you catch up with them.",
                    ))
                    .child(
                        Button::new("bring-back")
                            .primary()
                            .label("Bring it back")
                            .on_click(cx.listener(|this, _, window, cx| this.go(true, window, cx))),
                    )
            });
        let like = ready.then(|| {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(small_heading("OR START A NEW ONE LIKE IT", cx))
                .child(div().text_color(p.secondary).child(
                    "With the same channels, roles, emoji and rules, and you as its owner. No people and no messages.",
                ))
                .child(
                    div().flex().gap_2().child(div().flex_1().child(Input::new(&self.name))).child(
                        Button::new("start-like")
                            .label("Start a new one")
                            .on_click(cx.listener(|this, _, window, cx| this.go(false, window, cx))),
                    ),
                )
        });
        div()
            .flex()
            .flex_col()
            .gap_4()
            .children(about.map(|about| {
                div().id("saved").aria_label(about.clone()).test_support().text_color(p.bright).child(about)
            }))
            .children(back)
            .children(like)
            .children(self.problem.clone().map(|problem| div().text_color(p.danger).child(problem)))
    }
}

/// Said where one would write, in a server brought back from a file that we have not caught up with.
pub fn catching_up(server: ServerId, cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    let words = "Brought back from a file. You can write here once you have met someone from this server, so that \
                 nothing you said since is lost.";
    div()
        .id("catching-up")
        .aria_label(words)
        .test_support()
        .flex_none()
        .m_4()
        .mt_0()
        .p_3()
        .flex()
        .items_center()
        .gap_3()
        .rounded(corner(8., cx))
        .bg(p.field)
        .child(Icon::new(IconName::ArchiveRestore).size(px(20.)).text_color(p.muted))
        .child(div().flex_1().min_w_0().text_color(p.secondary).child(words))
        .child(Button::new("write-now").label("Nobody else has it").on_click(cx.listener(move |app, _, window, cx| {
            let result = app.client.node().carry_on(&server);
            if app.report(result, window, cx) {
                let message = SharedString::from("You can write again.");
                window.push_notification((NotificationType::Success, message), cx);
            }
        })))
        .into_any_element()
}
