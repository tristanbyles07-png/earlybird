//! The middle column: the channel's messages and the box you write in.

use earlybird_core::{ChannelKind, Custom, Piece, ServerId, pieces};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::about;
use crate::app::Earlybird;
use crate::channels;
use crate::codes;
use crate::dialogs;
use crate::emoji;
use crate::files;
use crate::format::{day_label, hex, moment, time};
use crate::gallery::Clock;
use crate::model::{self, MessageRow, Row};
use crate::profile::{self, Pointed, badge, face};
use crate::roles::tinted;
use crate::sidebar::{HEADER, find, tool};
use crate::talks;
use crate::theme::palette;

const QUICK_REACTIONS: [&str; 5] = ["👍", "❤️", "😂", "🎉", "👀"];

/// Where words start: to the right of the photos.
const INDENT: f32 = 72.;
const PHOTO: f32 = 40.;

/// The bar across the top of the middle column.
pub fn header(title: impl IntoElement, tools: Option<AnyElement>, cx: &App) -> Div {
    div()
        .h(px(HEADER))
        .flex_none()
        .px_4()
        .flex()
        .items_center()
        .gap_4()
        .border_b_1()
        .border_color(palette(cx).shade)
        .child(div().flex_1().min_w_0().child(title))
        .children(tools)
}

pub fn view(app: &Earlybird, server: ServerId, cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    let (name, talk, icon) = {
        let node = app.client.node();
        let talk = node.talks().contains(&server);
        if !talk && !node.my_servers().contains(&server) {
            let here = node.looking_at(&server).is_some();
            drop(node);
            return if here { about::look(app, server, cx) } else { waiting(server, cx) };
        }
        let state = node.server(&server);
        let channel = app.channel.and_then(|id| state?.channel(&id));
        let from = channel.and_then(|c| state?.channel(&c.from?.0)).map(|from| format!("{} › ", from.name));
        let name = channel.map(|c| format!("{}{}", from.unwrap_or_default(), c.name)).unwrap_or_default();
        let icon = channel.filter(|_| !talk).map_or(IconName::Lock, channels::icon_of);
        (if talk { talks::title(&node, &server) } else { name }, talk, icon)
    };
    let title = div()
        .flex()
        .items_center()
        .gap_2()
        .child(Icon::new(icon).size(px(if talk { 18. } else { 22. })).text_color(p.muted))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.bright)
                .child(name),
        );
    let members = if app.show_members { "Hide members (Ctrl+U)" } else { "Show members (Ctrl+U)" };
    let tools = div()
        .flex_none()
        .flex()
        .items_center()
        .gap_2()
        .children(channels::tools(app, server, cx))
        .children(talks::tools(app, server, cx))
        .child(
            tool("toggle-members", IconName::Users, members)
                .text_color(if app.show_members { p.bright } else { p.muted })
                .on_click(cx.listener(|app, _, _, cx| app.toggle_members(cx))),
        )
        // In a window of its own there is nowhere else to go.
        .when(app.main.is_none(), |this| {
            this.child(
                tool("pop-out", IconName::PictureInPicture2, "Open in its own window (Ctrl+Shift+O)")
                    .on_click(cx.listener(|app, _, window, cx| app.pop_out(window, cx))),
            )
            .child(div().w(px(150.)).child(find("Jump to…", cx)))
        });
    let drop_here = div()
        .absolute()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(p.bg.opacity(0.85))
        .invisible()
        .group_drag_over::<ExternalPaths>("chat", |style| style.visible())
        .child(
            div()
                .px_6()
                .py_4()
                .flex()
                .items_center()
                .gap_3()
                .rounded(px(12.))
                .border_2()
                .border_color(p.accent)
                .bg(p.surface)
                .text_size(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.bright)
                .child(Icon::new(IconName::FolderUp).size(px(24.)).text_color(p.accent))
                .child("Drop it here to share it"),
        );
    div()
        .id("chat")
        .group("chat")
        .relative()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .bg(p.bg)
        .child(header(title, Some(tools.into_any_element()), cx))
        .child(div().flex_1().min_h_0().child(app.parts.messages()))
        .child(writing(app, server, cx))
        .child(drop_here)
        .on_drop(cx.listener(|app, dropped: &ExternalPaths, window, cx| {
            files::offer(app, dropped.paths().to_vec(), window, cx);
        }))
        .into_any_element()
}

/// Where one writes, or why one cannot.
fn writing(app: &Earlybird, server: ServerId, cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    let (catching_up, closed) = {
        let node = app.client.node();
        let closed = node.server(&server).and_then(|s| channels::closed(s, s.channel(&app.channel?)?));
        (node.is_catching_up(&server), closed)
    };
    if catching_up {
        return about::catching_up(server, cx);
    }
    let Some(closed) = closed else { return composer(app, cx).into_any_element() };
    div()
        .id("closed")
        .aria_label(closed.clone())
        .test_support()
        .flex_none()
        .mx_4()
        .mb_6()
        .h(px(44.))
        .px_4()
        .flex()
        .items_center()
        .gap_3()
        .rounded(px(8.))
        .bg(p.surface)
        .text_color(p.muted)
        .child(Icon::new(IconName::CalendarClock).size(px(18.)))
        .child(closed)
        .into_any_element()
}

/// The messages themselves.
pub fn messages(app: &mut Earlybird, cx: &mut Context<Earlybird>) -> AnyElement {
    // Shown while reading back, as new messages then arrive out of sight.
    let behind = !app.list.is_following_tail() && app.list.is_scrolled_to_end() == Some(false);
    let to_newest = behind.then(|| {
        div().absolute().bottom_2().w_full().flex().justify_center().child(
            Button::new("newest")
                .icon(Icon::new(IconName::ArrowDown))
                .label("Jump to the newest")
                .small()
                .rounded(px(12.))
                .on_click(cx.listener(|app, _, window, cx| {
                    app.list.scroll_to_end();
                    app.focus_composer(window, cx);
                    cx.notify();
                })),
        )
    });
    let part = app.parts.messages_id();
    let draw_row = move |app: &mut Earlybird, index, _: &mut Window, cx: &mut Context<Earlybird>| {
        Clock::drawing(part, cx, |cx| row(app, index, cx))
    };
    let messages = list(app.list.clone(), cx.processor(draw_row)).size_full();
    div().relative().size_full().child(messages).vertical_scrollbar(&app.list).children(to_newest).into_any_element()
}

/// Shown while the person who invited us has not been reached yet.
fn waiting(server: ServerId, cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_3()
        .bg(p.bg)
        .child(Icon::new(IconName::Hourglass).size_8().text_color(p.muted))
        .child(div().text_size(px(20.)).font_weight(FontWeight::BOLD).text_color(p.bright).child("Waiting to join"))
        .child(
            div().max_w(px(380.)).text_center().text_color(p.secondary).child(
                "This finishes on its own once the person who invited you has Earlybird open and can be reached.",
            ),
        )
        .child(Button::new("stop-waiting").label("Stop waiting").on_click(cx.listener(move |app, _, window, cx| {
            app.cancel_join(server, window, cx);
        })))
        .into_any_element()
}

fn row(app: &mut Earlybird, index: usize, cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    match app.rows.get(index) {
        None => div().into_any_element(),
        Some(Row::Earlier(count)) => div()
            .w_full()
            .py_3()
            .flex()
            .justify_center()
            .child(
                Button::new("earlier")
                    .label(format!("Show earlier messages ({count})"))
                    .small()
                    .on_click(cx.listener(|app, _, window, cx| app.load_earlier(window, cx))),
            )
            .into_any_element(),
        Some(Row::Start(channel)) => {
            let talk = {
                let node = app.client.node();
                let talk = app.server.filter(|id| node.talk(id).is_some());
                talk.map(|id| (talks::title(&node, &id), talks::beginning(&node, &id)))
            };
            let thread = {
                let node = app.client.node();
                app.server.zip(app.channel).and_then(|(server, id)| {
                    let state = node.server(&server)?;
                    let (from, message) = state.channel(&id).filter(|c| c.kind == ChannelKind::Thread)?.from?;
                    let said = state.message(&message).map_or("a message that is gone".into(), |m| {
                        format!("what {} said: “{}”", state.name_of(&m.author), model::preview(&m.text))
                    });
                    Some(format!("Started in #{} from {said}", state.channel(&from)?.name))
                })
            };
            let icon = match (&talk, &thread) {
                (Some(_), _) => IconName::Lock,
                (_, Some(_)) => IconName::MessagesSquare,
                _ => IconName::Hash,
            };
            let (title, about) = match (talk, thread) {
                (Some((title, about)), _) => (title, about.to_owned()),
                (_, Some(from)) => (channel.to_string(), from),
                _ => (format!("Welcome to #{channel}"), format!("This is the start of the #{channel} channel.")),
            };
            let badge = div()
                .size(px(68.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(p.field)
                .child(Icon::new(icon).size(px(36.)).text_color(p.bright));
            div()
                .w_full()
                .px_4()
                .pt_8()
                .pb_2()
                .child(badge)
                .child(
                    div()
                        .mt_3()
                        .text_size(px(28.))
                        .line_height(px(36.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(p.bright)
                        .child(title),
                )
                .child(div().text_color(p.secondary).child(about))
                .into_any_element()
        }
        Some(Row::Day(day)) => {
            let line = || div().flex_1().h(px(1.)).bg(p.strong_border);
            div()
                .w_full()
                .px_4()
                .pt_5()
                .flex()
                .items_center()
                .gap_2()
                .child(line())
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.muted)
                        .child(day_label(*day)),
                )
                .child(line())
                .into_any_element()
        }
        Some(Row::Message(message)) => {
            let gap = if message.grouped { 0. } else { 16. };
            // The last one keeps clear of the box to write in, for its buttons too.
            let room = if index + 1 == app.rows.len() { 16. } else { 0. };
            div().w_full().pt(px(gap)).pb(px(room)).child(self::message(app, message, cx)).into_any_element()
        }
    }
}

fn message(app: &Earlybird, m: &MessageRow, cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    let id = m.id;
    let at = Pointed::Message(id);
    let pointed = app.pointed == Some(at) || app.pointed == Some(Pointed::Tools(id));
    let mut block = div()
        .id(SharedString::from(hex(&id)))
        .aria_label(format!("{}: {}", m.author.name, model::in_words(&m.text)))
        .test_support()
        .relative()
        .pl(px(INDENT))
        .pr(px(48.))
        .py(px(2.))
        .when(pointed, |this| this.bg(p.row))
        .on_hover(cx.listener(move |app, over, _, cx| app.point(at, *over, cx)));

    for (n, (who, said)) in m.replies.iter().enumerate() {
        let small = who.as_ref().map(|who| face(app, who, 16., false, cx));
        let name = who
            .as_ref()
            .map(|who| div().flex_none().font_weight(FontWeight::SEMIBOLD).text_color(p.text).child(who.name.clone()));
        // The line that leads up from the photo to who is being answered.
        let line = (n == 0).then(|| {
            div()
                .absolute()
                .left(px(16. + PHOTO / 2. - 1.))
                .top(px(12.))
                .w(px(INDENT - PHOTO / 2. - 19.))
                .h(px(22. * m.replies.len() as f32 - 10.))
                .border_l_2()
                .border_t_2()
                .border_color(p.strong_border)
                .rounded_tl(px(6.))
        });
        block = block.children(line).child(
            div()
                .h(px(22.))
                .flex()
                .items_center()
                .gap(px(5.))
                .text_size(px(13.))
                .text_color(p.secondary)
                .children(small)
                .children(name)
                .child(div().min_w_0().truncate().child(said.clone())),
        );
    }
    if m.grouped {
        let said_at = div()
            .absolute()
            .left_0()
            .top(px(2.))
            .w(px(INDENT))
            .flex()
            .justify_center()
            .text_size(px(11.))
            .line_height(px(22.))
            .text_color(p.muted)
            .child(time(m.ts));
        block = block.when(pointed, |this| this.child(said_at));
    } else {
        let key = m.author.key;
        let open = move |app: &mut Earlybird, _: &ClickEvent, window: &mut Window, cx: &mut Context<Earlybird>| {
            profile::show(app, key, app.server, window, cx);
        };
        let photo = div()
            .id("photo")
            .aria_label(format!("Profile of {}", m.author.name))
            .absolute()
            .left_4()
            .top(px(4. + 22. * m.replies.len() as f32))
            .cursor_pointer()
            .test_support()
            .on_click(cx.listener(open))
            .child(face(app, &m.author, PHOTO, pointed, cx));
        let name = div()
            .id("author")
            .min_w_0()
            .truncate()
            .text_size(px(15.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(p.bright)
            .cursor_pointer()
            .hover(|s| s.underline())
            .on_click(cx.listener(open))
            .child(tinted(&m.author.name, m.author.tint, cx));
        block = block.child(photo).child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .line_height(px(22.))
                .child(name)
                .children(badge(m.rank, cx))
                .child(div().flex_none().text_size(px(12.)).text_color(p.muted).child(moment(m.ts))),
        );
    }
    let cards = files::cards(app, &m.text, m.author.key, cx);
    // Most cards come without a word.
    let wordless = !cards.is_empty()
        && pieces(&m.text).iter().all(|piece| match piece {
            Piece::Text(text) => text.trim().is_empty(),
            Piece::Custom(_) => false,
            Piece::Shared(_) => true,
        });
    let has_card = !cards.is_empty();
    for (code, text) in model::parts(&m.text).into_iter().filter(|_| !wordless) {
        block = block.child(if code {
            div()
                .my_1()
                .px_3()
                .py_2()
                .rounded(px(4.))
                .border_1()
                .border_color(p.border)
                .bg(p.surface)
                .font_family("Consolas")
                .text_size(px(13.))
                .child(SharedString::from(text.to_owned()))
        } else {
            emoji::text(app, text, cx)
        });
    }
    block = block.children(cards).children(codes::cards(&m.text, m.mine, cx));
    if m.edited {
        block = block.child(div().text_size(px(11.)).text_color(p.muted).child("(edited)"));
    }
    if !m.reactions.is_empty() {
        block = block.child(reactions(app, m, cx));
    }
    if let Some((thread, name, count)) = &m.thread {
        let (thread, count) = (*thread, if *count == 1 { "1 message".to_owned() } else { format!("{count} messages") });
        block = block.child(
            div().flex().child(
                div()
                    .id("thread")
                    .aria_label(format!("Thread {name}, {count}"))
                    .test_support()
                    .my_1()
                    .max_w(px(420.))
                    .h(px(30.))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(8.))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border)
                    .cursor_pointer()
                    .hover(|s| s.border_color(p.strong_border))
                    .child(Icon::new(IconName::MessagesSquare).size(px(15.)).text_color(p.link))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.bright)
                            .child(name.clone()),
                    )
                    .child(div().flex_none().text_size(px(12.)).text_color(p.muted).child(count))
                    .on_click(cx.listener(move |app, _, window, cx| app.select_channel(thread, window, cx))),
            ),
        );
    }
    let threads = app.threads_here();
    block.when(pointed, |this| this.child(tools(m, !has_card, threads, cx))).into_any_element()
}

fn reactions(app: &Earlybird, m: &MessageRow, cx: &mut Context<Earlybird>) -> Div {
    let p = palette(cx);
    let id = m.id;
    let mut chips = Vec::new();
    for (i, (emoji, count, mine)) in m.reactions.iter().enumerate() {
        let emoji = emoji.clone();
        let (shown, name) = match Custom::parse(&emoji) {
            Some(custom) => (emoji::show(app, &custom, 18., cx), format!(":{}:", custom.name)),
            None => (div().text_size(px(14.)).child(emoji.clone()), emoji.to_string()),
        };
        let chip = div()
            .id(("reaction", i))
            .aria_label(format!("{name} {count}"))
            .test_support()
            .h(px(26.))
            .px_2()
            .flex()
            .items_center()
            .gap(px(5.))
            .rounded(px(8.))
            .border_1()
            .border_color(if *mine { p.accent } else { transparent_black() })
            .bg(if *mine { p.accent.opacity(0.2) } else { p.surface })
            .hover(|s| s.border_color(p.strong_border))
            .cursor_pointer()
            .child(shown)
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if *mine { p.bright } else { p.secondary })
                    .child(count.to_string()),
            )
            .on_click(cx.listener(move |app, _, window, cx| app.react(id, &emoji, window, cx)));
        chips.push(chip);
    }
    div().my_1().flex().flex_wrap().gap_1().children(chips)
}

/// What can be done with a message, over its top edge while it is pointed at.
fn tools(m: &MessageRow, can_edit: bool, threads: bool, cx: &mut Context<Earlybird>) -> impl IntoElement + use<> {
    let p = palette(cx);
    let id = m.id;
    let at = Pointed::Tools(id);
    let mut tools = div()
        .id("tools")
        .absolute()
        .top(px(-18.))
        .right_4()
        .flex()
        .items_center()
        .p(px(3.))
        .rounded(px(8.))
        .border_1()
        .border_color(p.strong_border)
        .bg(p.bg)
        .shadow_md()
        // Partly over the message above, which is not the one these are for.
        .occlude()
        .on_hover(cx.listener(move |app, over, _, cx| app.point(at, *over, cx)));
    for (i, emoji) in QUICK_REACTIONS.into_iter().enumerate() {
        tools = tools.child(
            Button::new(("quick", i))
                .child(div().text_size(px(16.)).child(emoji))
                .accessibility_label(format!("React with {emoji}"))
                .ghost()
                .small()
                .px(px(5.))
                .cursor_pointer()
                .on_click(cx.listener(move |app, _, window, cx| app.react(id, emoji, window, cx))),
        );
    }
    let more = tool("more-emoji", IconName::FaceSlightlySmilingPlus, "React with another")
        .small()
        .on_click(cx.listener(move |app, _, window, cx| emoji::pick(app, emoji::Use::React(id), false, window, cx)));
    let text = model::in_words(&m.text);
    let reply = tool("reply", IconName::Reply, "Reply")
        .small()
        .on_click(cx.listener(move |app, _, window, cx| app.start_reply(id, window, cx)));
    let thread = threads.then(|| {
        let tip = if m.thread.is_some() { "Open the thread" } else { "Start a thread" };
        tool("start-thread", IconName::MessagesSquare, tip)
            .small()
            .on_click(cx.listener(move |app, _, window, cx| channels::thread_from(app, id, window, cx)))
    });
    let copy = tool("copy", IconName::Copy, "Copy text")
        .small()
        .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())));
    let edit = (m.mine && can_edit).then(|| {
        tool("edit", IconName::Pencil, "Edit")
            .small()
            .on_click(cx.listener(move |app, _, window, cx| app.start_edit(id, window, cx)))
    });
    let delete = m.can_delete.then(|| {
        tool("delete", IconName::Trash, "Delete").small().text_color(p.danger).on_click(cx.listener(
            move |_, _, window, cx| {
                dialogs::confirm(
                    "Delete this message?",
                    "It disappears for everyone who receives the deletion. Copies already made stay made.",
                    "Delete",
                    move |app, window, cx| app.delete(id, window, cx),
                    window,
                    cx,
                );
            },
        ))
    });
    tools
        .child(more)
        .child(div().mx_1().w(px(1.)).h(px(18.)).bg(p.strong_border))
        .child(reply)
        .children(thread)
        .child(copy)
        .children(edit)
        .children(delete)
}

fn composer(app: &Earlybird, cx: &mut Context<Earlybird>) -> impl IntoElement + use<> {
    let p = palette(cx);
    let about = if app.editing.is_some() {
        Some(("Editing your message", None))
    } else {
        let node = app.client.node();
        let state = app.server.and_then(|id| node.server(&id));
        let mut whom: Vec<String> = Vec::new();
        for id in &app.replying {
            let name = state.and_then(|s| Some(s.name_of(&s.message(id)?.author)));
            whom.extend(name.filter(|name| !whom.contains(name)));
        }
        let what = if app.replying.len() > 1 { "Replying to several messages, by" } else { "Replying to" };
        (!whom.is_empty()).then(|| (what, Some(whom.join(", "))))
    };
    let hint = || div().text_size(px(11.)).text_color(p.muted);
    let above = about.map(|(what, whom)| {
        div()
            .h(px(36.))
            .pl_4()
            .pr_2()
            .flex()
            .items_center()
            .gap_1()
            .rounded_t(px(8.))
            .bg(p.surface)
            .text_size(px(13.))
            .text_color(p.secondary)
            .child(div().flex_none().child(what))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.bright)
                    .children(whom),
            )
            .child(hint().flex_none().child("Esc to cancel"))
            .child(tool("cancel", IconName::X, "Cancel").small().on_click(cx.listener(|app, _, window, cx| {
                app.cancel(window, cx);
            })))
    });
    let (progress, talk) = {
        let node = app.client.node();
        let talk = app.server.filter(|id| node.talk(id).is_some());
        (talk.and_then(|id| talks::progress(&node, &id)), talk.is_some())
    };
    let tips = progress.unwrap_or_else(|| "Shift+Enter: new line · ↑: edit your last".into());
    let locked = if talk { "End-to-end encrypted" } else { "Signed · encrypted in transit" };
    let joined = above.is_some();
    let send = tool("send", IconName::SendHorizontal, "Send")
        .text_color(if app.writing { p.bright } else { p.muted })
        .on_click(cx.listener(|app, _, window, cx| app.submit(window, cx)));

    div()
        .flex_none()
        .px_4()
        .pb(px(6.))
        .flex()
        .flex_col()
        .children(above)
        .child(
            div()
                .min_h(px(44.))
                .pl_1()
                .pr(px(6.))
                .py(px(6.))
                .flex()
                .items_end()
                .gap_1()
                .rounded_b(px(8.))
                .when(!joined, |this| this.rounded_t(px(8.)))
                .bg(p.field)
                .capture_action(cx.listener(Earlybird::on_up))
                .capture_action(cx.listener(Earlybird::on_escape))
                .child(files::button(cx))
                .child(Textarea::new(&app.composer).appearance(false).text_size(px(15.)).flex_1())
                .children(emoji::buttons(cx))
                .child(send),
        )
        .child(
            div()
                .pt_1()
                .flex()
                .justify_between()
                .gap_3()
                .child(hint().min_w_0().truncate().child(tips))
                .child(hint().flex_none().child(locked)),
        )
}
