//! The middle column: the channel's messages and the box you write in.

use earlybird_core::{ChannelKind, Custom, EventId, Piece, ServerId, pieces};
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
use crate::binds::{Does, hint};
use crate::channels;
use crate::codes;
use crate::design::{Design, corner, is_skies, letters, style};
use crate::dialogs;
use crate::ease::Reachable;
use crate::emoji;
use crate::events;
use crate::files;
use crate::format::{day_label, hex, moment, time};
use crate::gallery::Clock;
use crate::menus;
use crate::model::{self, MessageRow, Row};
use crate::pages;
use crate::profile::{self, Pointed, badge, face};
use crate::roles::tinted;
use crate::search;
use crate::seen;
use crate::shown;
use crate::sidebar::tool;
use crate::skies::view_here;
use crate::tagging;
use crate::talks;
use crate::theme::palette;
use crate::{AnswerPicked, PickAbove, PickBelow, PickFirst, PickLast, StopPicking, ToButtons};

pub const QUICK_REACTIONS: [&str; 4] = ["👍", "❤️", "😂", "😮"];
const OVER_MESSAGE: usize = 3;
/// How large the buttons over a message are.
const TOOL: f32 = 32.;

/// Where words start: to the right of the photos.
pub const INDENT: f32 = 72.;
const PHOTO: f32 = 40.;

/// The same in Skies, and how wide what is said there gets, and all of the conversation.
const AWAY: f32 = 78.;
const EDGE: f32 = 22.;
const BUBBLE: f32 = 480.;
pub const PAGE: f32 = 980.;

/// The bar across the top of the middle column.
pub fn header(title: impl IntoElement, tools: Option<AnyElement>, cx: &App) -> Div {
    let style = style(cx);
    let bar = if style.design == Design::Skies { div().pl(px(26.)).pr(px(14.)) } else { div().px(px(28.)) };
    bar.h(px(style.header))
        .flex_none()
        .flex()
        .items_center()
        .gap_4()
        .child(div().flex_1().min_w_0().child(title))
        .children(tools)
}

/// Whether we are in this server or conversation, and not still waiting for it or only looking.
pub fn is_ours(app: &Earlybird, server: &ServerId) -> bool {
    let node = app.client.node();
    node.talks().contains(server) || node.my_servers().contains(server)
}

/// What is there instead of a conversation while we are not on its server: a look around, or waiting.
pub fn not_ours(app: &Earlybird, server: ServerId, cx: &mut Context<Earlybird>) -> Option<AnyElement> {
    if is_ours(app, &server) {
        return None;
    }
    let looking = app.client.node().looking_at(&server).is_some();
    Some(if looking { about::look(app, server, cx) } else { waiting(server, cx) })
}

/// What is open: its name, whether it is a private conversation, and what stands before the name.
pub fn named(app: &Earlybird, server: ServerId) -> (String, bool, IconName) {
    let node = app.client.node();
    let talk = node.talks().contains(&server);
    let state = node.server(&server);
    let channel = app.channel.and_then(|id| state?.channel(&id));
    let from = channel.and_then(|c| state?.channel(&c.from?.0)).map(|from| format!("{} › ", from.name));
    let name = channel.map(|c| format!("{}{}", from.unwrap_or_default(), c.name)).unwrap_or_default();
    let icon = channel.filter(|_| !talk).map_or(IconName::Lock, channels::icon_of);
    (if talk { talks::title(&node, &server) } else { name }, talk, icon)
}

/// A conversation in Skies. In Simple it is `simple::line::talk`.
pub fn view(app: &Earlybird, server: ServerId, cx: &mut Context<Earlybird>) -> AnyElement {
    if let Some(instead) = not_ours(app, server, cx) {
        return instead;
    }
    let p = palette(cx);
    let (name, talk, icon) = named(app, server);
    let style = style(cx);
    // There, a channel is told by its place in the list. Only what is locked or a thread says so.
    let icon = (!matches!(icon, IconName::Hash)).then_some(icon);
    let title = div()
        .flex()
        .items_center()
        .gap_2()
        .children(icon.map(|icon| Icon::new(icon).size(px(if talk { 18. } else { 22. })).text_color(p.muted)))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(style.title))
                .font_weight(FontWeight::BOLD)
                .text_color(p.bright)
                .child(name),
        );
    let next = (!talk).then(|| events::next(&app.client.node(), &server)).flatten();
    let next = next.map(|next| {
        div()
            .id("next-event")
            .aria_label(format!("Next event: {next}"))
            .test_support()
            .max_w(px(300.))
            .h(px(44.))
            .px_4()
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(style.corner))
            .bg(p.surface)
            .cursor_pointer()
            .reachable(cx)
            .hover(|s| s.bg(p.elevated))
            .child(Icon::new(IconName::Calendar).size(px(18.)).text_color(p.bright))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.bright)
                    .child(next),
            )
            .on_click(cx.listener(move |app, _, window, cx| {
                app.open_page(pages::Place::Server(server, pages::Page::Events), window, cx);
            }))
    });
    let members = if app.members_shown() {
        hint("Hide members", Does::Members, cx)
    } else {
        hint("Show members", Does::Members, cx)
    };
    let tools = div()
        .flex_none()
        .flex()
        .items_center()
        .gap_2()
        .children(next)
        .child(
            tool("search-messages", IconName::Search, hint("Search messages", Does::Search, cx))
                .on_click(cx.listener(|_, _, window, cx| search::open(window, cx))),
        )
        .children(search::pins_button(app, server, cx))
        .children(channels::tools(app, server, cx))
        .children(talks::tools(app, server, cx))
        // In Skies it is in the bar above, unless there is none.
        .when(app.main.is_some(), |this| {
            this.child(
                tool("toggle-members", IconName::Users, members)
                    .text_color(if app.members_shown() { p.bright } else { p.muted })
                    .on_click(cx.listener(|app, _, _, cx| app.toggle_members(cx))),
            )
        })
        // In a window of its own there is nowhere else to go.
        .when(app.main.is_none(), |this| {
            this.child(
                tool("pop-out", IconName::PictureInPicture2, hint("Open in its own window", Does::PopOut, cx))
                    .on_click(cx.listener(|app, _, window, cx| app.pop_out(window, cx))),
            )
        });
    div()
        .id("chat")
        .test_support()
        .relative()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .bg(style.sheet)
        .child(header(title, Some(tools.into_any_element()), cx))
        .child(div().flex_1().min_h_0().child(app.parts.messages(cx)))
        .child(match unwritable(app, server, cx) {
            Some(why) => why,
            None => composer(app, cx).into_any_element(),
        })
        .child(drop_here(cx))
        .on_drop(cx.listener(|app, dropped: &ExternalPaths, window, cx| {
            files::offer(app, dropped.paths().to_vec(), window, cx);
        }))
        .into_any_element()
}

/// Lies over a conversation while files are held over it.
pub fn drop_here(cx: &App) -> Div {
    let p = palette(cx);
    div()
        .absolute()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(p.bg.opacity(0.85))
        .invisible()
        .drag_over::<ExternalPaths>(|style, _, _, _| style.visible())
        .child(
            div()
                .px_6()
                .py_4()
                .flex()
                .items_center()
                .gap_3()
                .rounded(corner(12., cx))
                .border_2()
                .border_color(p.accent)
                .bg(p.surface)
                .text_size(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.bright)
                .child(Icon::new(IconName::FolderUp).size(px(24.)).text_color(p.accent))
                .child("Drop it here to share it"),
        )
}

/// Why one cannot write here, if so.
pub fn unwritable(app: &Earlybird, server: ServerId, cx: &mut Context<Earlybird>) -> Option<AnyElement> {
    let p = palette(cx);
    let (catching_up, closed) = {
        let node = app.client.node();
        let closed = node.server(&server).and_then(|s| channels::closed(s, s.channel(&app.channel?)?));
        (node.is_catching_up(&server), closed)
    };
    if catching_up {
        return Some(about::catching_up(server, cx));
    }
    let closed = closed?;
    let line = div()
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
        .rounded(px(style(cx).box_corner()))
        .bg(p.surface)
        .text_color(p.muted)
        .child(Icon::new(IconName::CalendarClock).size(px(18.)))
        .child(closed);
    Some(line.into_any_element())
}

/// Something to click over the messages, for what is out of sight.
fn pill(id: &'static str, icon: IconName, label: impl Into<SharedString>, cx: &App) -> Button {
    Button::new(id)
        .icon(Icon::new(icon))
        .label(label)
        .h(px(34.))
        .px_4()
        .rounded(px(17.))
        .shadow_md()
        .bg(palette(cx).button)
}

/// Whether the end of the last message is on screen. The list itself cannot say while it holds one that was never drawn,
/// as it does right after something new was said below.
fn is_end_in_sight(app: &Earlybird) -> bool {
    let Some(last) = app.rows.len().checked_sub(1) else { return true };
    let bottom = app.list.viewport_bounds().bottom();
    app.list.bounds_for_item(last).is_some_and(|row| row.bottom() <= bottom + px(1.))
}

/// The messages themselves.
pub fn messages(app: &mut Earlybird, cx: &mut Context<Earlybird>) -> AnyElement {
    // Shown while reading back, as new messages then arrive out of sight.
    let behind = !app.list.is_following_tail() && !is_end_in_sight(app);
    let said = app.rows.iter().rev().filter_map(|row| match row {
        Row::Message(message) => Some(message),
        _ => None,
    });
    if !behind {
        app.seen = said.clone().next().map_or(0, |message| message.ts);
    }
    let below = said.take_while(|message| message.ts > app.seen).filter(|message| !message.mine).count();
    let to_newest = behind.then(|| {
        let label = match below {
            0 => "Jump to the newest".to_owned(),
            1 => "1 new message".to_owned(),
            _ => format!("{below} new messages"),
        };
        div().absolute().bottom_2().w_full().flex().justify_center().child(
            pill("newest", IconName::ArrowDown, label, cx).on_click(cx.listener(|app, _, window, cx| {
                app.list.scroll_to_end();
                app.focus_composer(window, cx);
                cx.notify();
            })),
        )
    });
    let first_new = app.rows.iter().enumerate().find_map(|(at, row)| match row {
        Row::New(count) => Some((at, *count)),
        _ => None,
    });
    // Until one has been there. The list itself takes all there is for above it while it is at its end, so the line says
    // whether it is in sight. That is how it was the last time: if it is different now, this is drawn once more.
    let in_sight = app.new_in_sight.replace(false);
    let (now, us) = (app.new_in_sight.clone(), cx.entity());
    let again = canvas(
        move |_, window, cx| {
            let now = now.get();
            us.update(cx, |app, cx| {
                let seen = now && !app.saw_new && app.is_looked_at(window);
                app.saw_new |= seen;
                if seen || now != in_sight {
                    let us = cx.entity();
                    window.on_next_frame(move |_, cx| us.update(cx, |_, cx| cx.notify()));
                }
            });
        },
        |_, (), _, _| {},
    );
    // Before the list was drawn once, it cannot say.
    let above = !in_sight && first_new.is_some_and(|(at, _)| app.list.item_is_above_viewport(at) == Some(true));
    let to_first = first_new.filter(|_| above && !app.saw_new).map(|(at, count)| {
        let label = if count == 1 { "1 new message above".to_owned() } else { format!("{count} new messages above") };
        div().absolute().top_2().w_full().flex().justify_center().child(
            pill("first-new", IconName::ArrowUp, label, cx).on_click(cx.listener(move |app, _, window, cx| {
                app.saw_new = true;
                app.list.scroll_to(ListOffset { item_ix: at, offset_in_item: px(0.) });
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
    // What the arrow keys are on is read out from here.
    let picked = app.picked.and_then(|id| {
        app.rows.iter().find_map(|row| match row {
            Row::Message(m) if m.id == id => Some(format!("{}: {}", m.author.name, app.in_words(&m.text))),
            _ => None,
        })
    });
    let about = picked.unwrap_or_else(|| "What was said here".to_owned());
    div()
        .id("said")
        .key_context("Messages")
        .track_focus(&app.regions.messages)
        .role(Role::List)
        .aria_label(about)
        .test_support()
        .on_action(cx.listener(|app, _: &PickAbove, window, cx| app.step_pick(true, window, cx)))
        .on_action(cx.listener(|app, _: &PickBelow, window, cx| app.step_pick(false, window, cx)))
        .on_action(cx.listener(|app, _: &PickFirst, window, cx| app.pick_end(true, window, cx)))
        .on_action(cx.listener(|app, _: &PickLast, window, cx| app.pick_end(false, window, cx)))
        .on_action(cx.listener(|app, _: &AnswerPicked, window, cx| app.answer_picked(window, cx)))
        .on_action(cx.listener(|app, _: &ToButtons, window, cx| app.reach_buttons(window, cx)))
        .on_action(cx.listener(|app, _: &StopPicking, window, cx| app.focus_composer(window, cx)))
        .relative()
        .size_full()
        .child(messages)
        // After the messages, so that it knows.
        .child(again.absolute().size_0())
        .vertical_scrollbar(&app.list)
        .children(to_first)
        .children(to_newest)
        .into_any_element()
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
        .bg(style(cx).sheet)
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
                        format!("what {} said: “{}”", state.name_of(&m.author), model::preview(state, &m.text))
                    });
                    Some(format!("Started in #{} from {said}", state.channel(&from)?.name))
                })
            };
            let icon = match (&talk, &thread) {
                (Some(_), _) => IconName::Lock,
                (_, Some(_)) => IconName::MessagesSquare,
                _ => IconName::Hash,
            };
            let skies = is_skies(cx);
            let (title, about) = match (talk, thread) {
                (Some((title, about)), _) => (title, about.to_owned()),
                (_, Some(from)) => (channel.to_string(), from),
                _ if skies => (channel.to_string(), "Nothing has been said before this.".to_owned()),
                _ => (format!("Welcome to #{channel}"), format!("This is the start of the #{channel} channel.")),
            };
            if skies {
                let words = div()
                    .w_full()
                    .max_w(px(PAGE))
                    .mx_auto()
                    .px(px(EDGE + 4.))
                    .pt_8()
                    .pb_4()
                    .child(crate::design::heading(28., cx).child(title))
                    .child(div().mt_1().max_w(px(560.)).text_color(p.secondary).child(about));
                return div().w_full().child(words).into_any_element();
            }
            let badge = div()
                .size(px(68.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(p.field)
                .child(Icon::new(icon).size(px(36.)).text_color(p.bright));
            let start = div()
                .w_full()
                .max_w(px(PAGE))
                .mx_auto()
                .pl(px(INDENT))
                .pr_4()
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
                .child(div().text_color(p.secondary).child(about));
            // What is not in something else as wide as the list does not end up in the middle.
            div().w_full().child(start).into_any_element()
        }
        Some(Row::Day(day)) if is_skies(cx) => div()
            .w_full()
            .pt_5()
            .pb_1()
            .flex()
            .justify_center()
            .child(
                div()
                    .px_4()
                    .py(px(5.))
                    .rounded_full()
                    .bg(p.surface)
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.secondary)
                    .child(day_label(*day)),
            )
            .into_any_element(),
        Some(Row::Day(day)) => {
            // Where the words start, as if the day itself said it.
            let day = div()
                .w_full()
                .max_w(px(PAGE))
                .mx_auto()
                .pl(px(INDENT))
                .pt_6()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.muted)
                .child(day_label(*day));
            div().w_full().child(day).into_any_element()
        }
        Some(Row::New(count)) => {
            let ink = palette(cx).danger;
            let line = || div().flex_1().h(px(2.)).rounded_full().bg(ink.opacity(0.7));
            let words = if *count == 1 { "1 new message".to_owned() } else { format!("{count} new messages") };
            let edge = if is_skies(cx) { EDGE } else { 16. };
            let in_sight = app.new_in_sight.clone();
            let sight = canvas(
                move |bounds, window, _| in_sight.set(window.content_mask().bounds.contains(&bounds.center())),
                |_, (), _, _| {},
            );
            let new = div()
                .relative()
                .child(sight.absolute().inset_0())
                .id("new-from-here")
                .aria_label(words.clone())
                .test_support()
                .w_full()
                .max_w(px(PAGE))
                .mx_auto()
                .px(px(edge))
                .pt_4()
                .flex()
                .items_center()
                .gap_3()
                .child(line())
                .child(div().text_size(px(13.)).font_weight(FontWeight::BOLD).text_color(ink).child(words))
                .child(line());
            div().w_full().child(new).into_any_element()
        }
        Some(Row::Message(message)) => {
            let skies = is_skies(cx);
            let gap = match (skies, message.grouped) {
                (true, true) => 1.,
                (true, false) => 9.,
                (false, true) => 0.,
                (false, false) => 16.,
            };
            // The last one keeps clear of the box to write in, for its buttons too.
            let room = if index + 1 == app.rows.len() { 16. } else { 0. };
            let message = if skies { bubble(app, message, cx) } else { self::message(app, message, cx) };
            div().w_full().pt(px(gap)).pb(px(room)).child(message).into_any_element()
        }
    }
}

fn message(app: &Earlybird, m: &MessageRow, cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    let id = m.id;
    let at = Pointed::Message(id);
    let (pointed, picked) = (app.is_out(id), app.picked == Some(id));
    let mut block = div()
        .id(SharedString::from(hex(&id)))
        .aria_label(format!("{}: {}", m.author.name, app.in_words(&m.text)))
        .test_support()
        .relative()
        .w_full()
        .max_w(px(PAGE))
        .mx_auto()
        .rounded(px(12.))
        .pl(px(INDENT))
        .pr(px(28.))
        .py(px(2.))
        .when(m.tags_us, |this| {
            let edge = div().absolute().left_0().top(px(6.)).bottom(px(6.)).w(px(3.)).rounded_full().bg(p.gold);
            this.bg(p.gold.opacity(0.1)).child(edge)
        })
        .when(pointed, |this| this.bg(if m.tags_us { p.gold.opacity(0.16) } else { p.row }))
        .when(app.sought == Some(id), |this| this.bg(p.accent.opacity(0.2)))
        .when(picked, |this| this.child(around_picked(12., cx)))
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
                .rounded_tl(corner(6., cx))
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
            .text_size(letters(11., cx))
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
        let photo = menus::on_person(photo, app.server, key, cx);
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
        let name = menus::on_person(name, app.server, m.author.key, cx);
        block = block.child(photo).child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .line_height(px(22.))
                .child(name)
                .children(badge(m.rank, cx))
                .child(div().flex_none().text_size(letters(12., cx)).text_color(p.muted).child(moment(m.ts))),
        );
    }
    let Said { words, cards, has_files, after } = said(app, m, cx);
    let threads = app.threads_here();
    let block = block
        .children(words)
        .children(cards)
        .children(after)
        .when(pointed, |this| this.child(tools(app, m, !has_files, threads, cx).top(px(-24.)).right_4()));
    menus::on_message(block, offered(app, m, !has_files, threads), cx).into_any_element()
}

/// A message in Skies: what others say on the left, with their photo, and what we say on the right.
fn bubble(app: &Earlybird, m: &MessageRow, cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    let id = m.id;
    let at = Pointed::Message(id);
    let (pointed, picked) = (app.is_out(id), app.picked == Some(id));
    let mine = m.mine;
    let answers = m.replies.iter().map(|(who, said)| {
        div()
            .max_w(px(BUBBLE))
            .h(px(24.))
            .px_1()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(13.))
            .text_color(p.secondary)
            .child(Icon::new(IconName::Reply).size(px(14.)).text_color(p.muted))
            .children(who.as_ref().map(|who| face(app, who, 18., false, cx)))
            .children(who.as_ref().map(|who| {
                div().flex_none().font_weight(FontWeight::SEMIBOLD).text_color(p.text).child(who.name.clone())
            }))
            .child(div().min_w_0().truncate().child(said.clone()))
    });
    let answers: Vec<_> = answers.collect();
    let Said { words, cards, has_files, after } = said(app, m, cx);
    // A sticker, or emoji alone, need nothing around them.
    let bare = pieces(&m.text).iter().all(|piece| match piece {
        Piece::Text(text) => text.trim().is_empty(),
        Piece::Custom(_) | Piece::Shared(_) => true,
        Piece::Tag(_) => false,
    });
    let around = (!words.is_empty()).then(|| {
        // It gets narrower than its words where there is little room, as beside a stream, so that they wrap.
        let around = div().min_w_0().max_w(px(BUBBLE)).children(words);
        if bare {
            return around;
        }
        let around = around.px(px(17.)).py(px(11.)).rounded(px(20.));
        if mine {
            around.rounded_br(px(6.)).bg(app.ours.behind(view_here(app))).text_color(app.ours.ink())
        } else {
            let around = around.rounded_tl(px(6.)).bg(p.surface).text_color(p.text);
            around.when(m.tags_us, |this| this.border_2().border_color(p.gold))
        }
    });
    let said_at = |words: String| div().flex_none().text_size(px(14.)).text_color(p.muted).child(words);
    // When it was said is only told apart from the name where there is none.
    let nameless = mine || m.grouped;
    let around = around.map(|around| {
        let when = (nameless && pointed).then(|| said_at(if m.grouped { time(m.ts) } else { moment(m.ts) }));
        let line = div().max_w_full().flex().items_center().gap(px(10.));
        if mine { line.children(when).child(around) } else { line.child(around).children(when) }
    });
    let key = m.author.key;
    let open = move |app: &mut Earlybird, _: &ClickEvent, window: &mut Window, cx: &mut Context<Earlybird>| {
        profile::show(app, key, app.server, window, cx);
    };
    let name = (!nameless).then(|| {
        let name = div()
            .id("author")
            .min_w_0()
            .truncate()
            .text_size(px(15.))
            .font_weight(FontWeight::BOLD)
            .text_color(p.bright)
            .cursor_pointer()
            .hover(|s| s.underline())
            .on_click(cx.listener(open))
            .child(tinted(&m.author.name, m.author.tint, cx));
        let name = menus::on_person(name, app.server, m.author.key, cx);
        let line = div().px(px(2.)).flex().items_center().gap(px(8.)).line_height(px(20.));
        line.child(name).children(badge(m.rank, cx)).child(said_at(moment(m.ts)))
    });
    let photo = (!nameless).then(|| {
        let photo = div()
            .id("photo")
            .aria_label(format!("Profile of {}", m.author.name))
            .absolute()
            .left(px(EDGE))
            .top(px(2. + 28. * m.replies.len() as f32))
            .cursor_pointer()
            .test_support()
            .on_click(cx.listener(open))
            .child(face(app, &m.author, 44., pointed, cx));
        menus::on_person(photo, app.server, m.author.key, cx)
    });
    let column = div().flex().flex_col().gap(px(4.));
    let column = if mine { column.items_end() } else { column.items_start() };
    let column = column.children(answers).children(name).children(around).children(cards).children(after);
    let threads = app.threads_here();
    // Clear of the words, but over the name, which is on the other side.
    let up = if nameless { -36. } else { -22. };
    let row = div()
        .id(SharedString::from(hex(&id)))
        .aria_label(format!("{}: {}", m.author.name, app.in_words(&m.text)))
        .test_support()
        .relative()
        .w_full()
        .max_w(px(PAGE))
        .mx_auto()
        .pl(px(if mine { EDGE } else { AWAY }))
        .pr(px(EDGE))
        .py(px(2.))
        .when(app.sought == Some(id), |this| this.rounded(px(20.)).bg(p.accent.opacity(0.2)))
        .when(picked, |this| this.child(around_picked(20., cx)))
        .on_hover(cx.listener(move |app, over, _, cx| app.point(at, *over, cx)))
        .children(photo)
        .child(column)
        .when(pointed, |this| this.child(tools(app, m, !has_files, threads, cx).top(px(up)).right(px(EDGE))));
    menus::on_message(row, offered(app, m, !has_files, threads), cx).into_any_element()
}

/// What is in a message, for either design to lay out.
struct Said {
    words: Vec<AnyElement>,
    cards: Vec<AnyElement>,
    /// Whether some of them are for files. There is nothing to edit in those.
    has_files: bool,
    /// That it was changed, what people think of it, the thread it started, and who has read it.
    after: Vec<AnyElement>,
}

fn said(app: &Earlybird, m: &MessageRow, cx: &mut Context<Earlybird>) -> Said {
    let p = palette(cx);
    let pointed = app.pointed == Some(Pointed::Message(m.id));
    let cards = files::cards(app, &m.text, m.author.key, pointed, cx);
    // Most cards come without a word.
    let wordless = !cards.is_empty()
        && pieces(&m.text).iter().all(|piece| match piece {
            Piece::Text(text) => text.trim().is_empty(),
            Piece::Custom(_) | Piece::Tag(_) => false,
            Piece::Shared(_) => true,
        });
    let has_files = !cards.is_empty();
    let style = style(cx);
    let mut words = Vec::new();
    for (code, text) in model::parts(&m.text).into_iter().filter(|_| !wordless) {
        words.push(if code {
            div()
                .my_1()
                .px_3()
                .py_2()
                .rounded(px(style.code))
                .border_1()
                .border_color(p.border)
                .bg(p.surface)
                .font_family("Consolas")
                .text_size(px(13.))
                .child(SharedString::from(text.to_owned()))
                .into_any_element()
        } else {
            emoji::text(app, text, (m.mine && style.design == Design::Skies).then(|| app.ours.ink()), cx)
                .into_any_element()
        });
    }
    let cards = cards.into_iter().chain(codes::cards(&m.text, m.mine, cx)).collect();
    let mut after = Vec::new();
    let marks = match (m.edited, m.pinned) {
        (true, true) => "(edited, pinned)",
        (true, false) => "(edited)",
        (false, true) => "(pinned)",
        (false, false) => "",
    };
    if !marks.is_empty() {
        let size = if style.design == Design::Skies { style.small } else { 11. };
        after.push(div().text_size(px(size)).text_color(p.muted).child(marks).into_any_element());
    }
    if !m.reactions.is_empty() {
        after.push(reactions(app, m, cx).into_any_element());
    }
    if let Some((thread, name, count)) = &m.thread {
        let (thread, count) = (*thread, if *count == 1 { "1 message".to_owned() } else { format!("{count} messages") });
        after.push(
            div()
                .flex()
                .child(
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
                        .rounded(px(style.box_corner()))
                        .bg(p.surface)
                        .border_1()
                        .border_color(p.border)
                        .cursor_pointer()
                        .reachable(cx)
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
                        .child(div().flex_none().text_size(letters(12., cx)).text_color(p.muted).child(count))
                        .on_click(cx.listener(move |app, _, window, cx| app.select_channel(thread, window, cx))),
                )
                .into_any_element(),
        );
    }
    after.extend(seen::line(app, m, cx));
    Said { words, cards, has_files, after }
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
            .rounded(px(style(cx).box_corner()))
            .border_1()
            .border_color(if *mine { p.accent } else { transparent_black() })
            .bg(if *mine { p.accent.opacity(0.2) } else { p.surface })
            .hover(|s| s.border_color(p.strong_border))
            .cursor_pointer()
            .reachable(cx)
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

/// Asks once more.
pub fn confirm_deleting(message: EventId, window: &mut Window, cx: &mut Context<Earlybird>) {
    dialogs::confirm(
        "Delete this message?",
        "It disappears for everyone who receives the deletion. Copies already made stay made.",
        "Delete",
        move |app, window, cx| app.delete(message, window, cx),
        window,
        cx,
    );
}

/// What a right click on a message offers: the same as its tools.
fn offered(app: &Earlybird, m: &MessageRow, can_edit: bool, threads: bool) -> menus::Said {
    let alone = {
        let node = app.client.node();
        app.server.and_then(|id| node.server(&id)).is_none_or(|state| state.members.len() < 2)
    };
    menus::Said {
        id: m.id,
        text: app.in_words(&m.text).into(),
        pinned: m.pinned,
        thread: m.thread.is_some(),
        may_pin: m.can_pin,
        may_start_thread: threads,
        may_edit: m.mine && can_edit,
        may_delete: m.can_delete,
        theirs: !m.mine,
        readers: m.mine && !alone && app.client.node().tells_reads(),
    }
}

/// The line around the message that the keyboard is on.
fn around_picked(corner: f32, cx: &App) -> Div {
    div()
        .absolute()
        .top(px(-3.))
        .bottom(px(-3.))
        .left_1()
        .right_1()
        .rounded(px(corner))
        .border_2()
        .border_color(palette(cx).bright)
}

/// What one does most with a message, over its top edge while it is pointed at. The rest is behind the three dots.
fn tools(app: &Earlybird, m: &MessageRow, can_edit: bool, threads: bool, cx: &mut Context<Earlybird>) -> Stateful<Div> {
    let p = palette(cx);
    let id = m.id;
    let at = Pointed::Tools(id);
    let large = |button: Button| button.w(px(TOOL)).h(px(TOOL)).p_0();
    let quick = QUICK_REACTIONS.into_iter().take(OVER_MESSAGE).enumerate().map(|(i, emoji)| {
        let button = Button::new(("quick", i)).ghost().cursor_pointer().tooltip(format!("React with {emoji}"));
        large(button.child(div().text_size(px(18.)).child(emoji)))
            .accessibility_label(format!("React with {emoji}"))
            .on_click(cx.listener(move |app, _, window, cx| app.react(id, emoji, window, cx)))
    });
    let quick: Vec<_> = quick.collect();
    let another = large(tool("more-emoji", IconName::FaceSlightlySmilingPlus, "React with another"))
        .on_click(cx.listener(move |app, _, window, cx| emoji::pick(app, emoji::Use::React(id), false, window, cx)));
    let reply = large(tool("reply", IconName::Reply, "Reply"))
        .on_click(cx.listener(move |app, _, window, cx| app.start_reply(id, window, cx)));
    let edit = (m.mine && can_edit).then(|| {
        large(tool("edit", IconName::Pencil, "Edit"))
            .on_click(cx.listener(move |app, _, window, cx| app.start_edit(id, window, cx)))
    });
    let more = large(tool("more-of-message", IconName::Ellipsis, "More"));
    let more = menus::more_of_message(more, offered(app, m, can_edit, threads), cx);
    div()
        .id("tools")
        .when(app.picked == Some(id), |this| this.track_focus(&app.regions.tools))
        .absolute()
        .flex()
        .items_center()
        .p(px(3.))
        .rounded(px(style(cx).box_corner()))
        .border_1()
        .border_color(p.strong_border)
        .bg(p.bg)
        .shadow_md()
        // Partly over the message above, which is not the one these are for.
        .occlude()
        .on_hover(cx.listener(move |app, over, _, cx| app.point(at, *over, cx)))
        .children(quick)
        .child(another)
        .child(div().mx_1().w(px(1.)).h(px(20.)).bg(p.strong_border))
        .child(reply)
        .children(edit)
        .child(more)
}

/// What the message is about, over the box one writes it in: the one that is edited, or those answered.
pub fn about_it(app: &Earlybird, corner: f32, cx: &mut Context<Earlybird>) -> Option<Div> {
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
    let small = style(cx).small;
    about.map(|(what, whom)| {
        div()
            .h(px(36.))
            .pl_4()
            .pr_2()
            .flex()
            .items_center()
            .gap_1()
            .rounded_t(px(corner))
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
            .child(div().flex_none().text_size(px(small)).text_color(p.muted).child("Esc to cancel"))
            .child(tool("cancel", IconName::X, "Cancel").small().on_click(cx.listener(|app, _, window, cx| {
                app.cancel(window, cx);
            })))
    })
}

/// What is left to happen to what we said here, and whether this is a private conversation.
pub fn on_its_way(app: &Earlybird) -> (Option<String>, bool) {
    let node = app.client.node();
    let talk = app.server.filter(|id| node.talk(id).is_some());
    let progress = match talk {
        Some(id) => talks::progress(&node, &id, |who| app.client.has_mail_for(who)),
        None => {
            let leaving = app.server.is_some_and(|server| app.client.is_leaving(&server));
            leaving.then(|| talks::NOT_LEFT_YET.into())
        }
    };
    (progress, talk.is_some())
}

/// The box one writes in, with what the arrows and such do in the lists above it.
pub fn typing_in(cx: &mut Context<Earlybird>) -> Div {
    div()
        .flex()
        .items_end()
        .gap_1()
        .capture_action(cx.listener(Earlybird::on_up))
        .capture_action(cx.listener(Earlybird::on_down))
        .capture_action(cx.listener(Earlybird::on_enter))
        .capture_action(cx.listener(Earlybird::on_tab))
        .capture_action(cx.listener(Earlybird::on_escape))
}

pub fn send(app: &Earlybird, cx: &mut Context<Earlybird>) -> Button {
    let p = palette(cx);
    tool("send", IconName::SendHorizontal, "Send")
        .text_color(if app.writing { p.bright } else { p.muted })
        .on_click(cx.listener(|app, _, window, cx| app.submit(window, cx)))
}

pub fn composer(app: &Earlybird, cx: &mut Context<Earlybird>) -> impl IntoElement + use<> {
    let p = palette(cx);
    let style = style(cx);
    let corner = 20.;
    let above = about_it(app, corner, cx);
    let hint = || div().text_size(px(style.small)).text_color(p.muted);
    // It only says what somebody would want to know now.
    let (tips, talk) = on_its_way(app);
    let locked = talk.then_some("End-to-end encrypted");
    let joined = above.is_some();
    let below = tips.is_some() || locked.is_some();
    div()
        .w_full()
        .max_w(px(PAGE + 16.))
        .mx_auto()
        .px(px(14.))
        .pb(px(if below { 8. } else { 14. }))
        .flex_none()
        .flex()
        .flex_col()
        .children(tagging::list(app, cx))
        .children(above)
        .child(
            typing_in(cx)
                .min_h(px(56.))
                .p(px(8.))
                .rounded_b(px(corner))
                .when(!joined, |this| this.rounded_t(px(corner)))
                .bg(p.field)
                .child(files::button(cx))
                .child(
                    Textarea::new(&app.composer)
                        .appearance(false)
                        .text_size(px(style.said))
                        .flex_1()
                        .on_paste(shown::paste(cx)),
                )
                .children(emoji::buttons(cx))
                .child(send(app, cx)),
        )
        .when(below, |this| {
            this.child(
                div()
                    .pt_1()
                    .px(px(18.))
                    .flex()
                    .justify_between()
                    .gap_3()
                    .child(
                        hint()
                            .id("where-it-is")
                            .role(Role::Status)
                            .aria_label(tips.clone().unwrap_or_default())
                            .test_support()
                            .min_w_0()
                            .truncate()
                            .children(tips),
                    )
                    .children(locked.map(|locked| hint().flex_none().child(locked))),
            )
        })
}
