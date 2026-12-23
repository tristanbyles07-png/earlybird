//! The middle column: the channel's messages and the box you write in.

use earlybird_core::{EventId, ServerId};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::format::{colour, day_label, hex, initials, time};
use crate::model::{self, MessageRow, Row};
use crate::theme::palette;
use crate::{dialogs, sidebar};

const QUICK_REACTIONS: [&str; 5] = ["👍", "❤️", "😂", "🎉", "👀"];

pub fn view(app: &Earlybird, cx: &mut Context<Earlybird>) -> AnyElement {
    let Some(server) = app.server else { return dialogs::start_here(cx) };
    let p = palette(cx);
    let (name, people) = {
        let node = app.client.node();
        if !node.my_servers().contains(&server) {
            drop(node);
            return waiting(server, cx);
        }
        let state = node.server(&server);
        let channel = app.channel.and_then(|c| state?.channels.iter().find(|x| x.id == c));
        let me = node.me();
        let (mut members, mut online) = (0, 0);
        for key in state.into_iter().flat_map(|s| s.members.keys()) {
            members += 1;
            online += usize::from(*key == me || app.client.is_online(key));
        }
        let people = format!("{members} {} · {online} online", if members == 1 { "member" } else { "members" });
        (channel.map(|c| c.name.clone()).unwrap_or_default(), people)
    };

    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(
            div()
                .h(px(44.))
                .flex_none()
                .px_4()
                .flex()
                .items_center()
                .gap_2()
                .border_b_1()
                .border_color(p.border)
                .child(div().text_color(p.muted).child("#"))
                .child(div().font_weight(FontWeight::SEMIBOLD).truncate().child(name))
                .child(div().flex_1())
                .child(div().text_size(px(12.)).text_color(p.muted).child(people)),
        )
        .child(list(app.list.clone(), cx.processor(|app, index, _, cx| row(app, index, cx))).flex_1().min_h_0())
        .child(composer(app, cx))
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
        .child(Icon::new(IconName::Hourglass).size_8().text_color(p.muted))
        .child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child("Waiting to join"))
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
            .py_2()
            .flex()
            .justify_center()
            .child(
                Button::new("earlier")
                    .label(format!("Show earlier messages ({count})"))
                    .small()
                    .on_click(cx.listener(|app, _, window, cx| app.load_earlier(window, cx))),
            )
            .into_any_element(),
        Some(Row::Start(channel)) => div()
            .w_full()
            .px_4()
            .pt_8()
            .pb_2()
            .child(div().text_size(px(22.)).font_weight(FontWeight::BOLD).child(format!("#{channel}")))
            .child(div().text_color(p.muted).child("This is the start of the channel."))
            .into_any_element(),
        Some(Row::Day(day)) => {
            let line = || div().flex_1().h(px(1.)).bg(p.border);
            div()
                .w_full()
                .px_4()
                .pt_4()
                .flex()
                .items_center()
                .gap_3()
                .child(line())
                .child(div().text_size(px(11.)).text_color(p.muted).child(day_label(*day)))
                .child(line())
                .into_any_element()
        }
        Some(Row::Message(message)) => {
            let gap = if message.grouped { px(0.) } else { px(12.) };
            div().w_full().pt(gap).child(self::message(message, cx)).into_any_element()
        }
    }
}

pub fn avatar(key: &[u8; 32], name: &str, size: f32) -> Div {
    div()
        .flex_none()
        .size(px(size))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(colour(key))
        .text_color(rgb(0xFFFFFF))
        .text_size(px(size * 0.38))
        .font_weight(FontWeight::SEMIBOLD)
        .child(initials(name))
}

fn action(id: &'static str, icon: IconName, tip: &'static str) -> Button {
    Button::new(id).icon(Icon::new(icon)).tooltip(tip).ghost().xsmall()
}

fn message(m: &MessageRow, cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    let id: EventId = m.id;
    let tag = SharedString::from(hex(&id));

    let gutter = div().w(px(40.)).flex_none().flex().justify_center();
    let gutter = if m.grouped {
        gutter.child(
            div()
                .text_size(px(10.))
                .text_color(p.muted)
                .invisible()
                .group_hover("message", |s| s.visible())
                .child(time(m.ts)),
        )
    } else {
        gutter.child(avatar(&m.author, &m.name, 36.))
    };

    let mut body = div().flex_1().min_w_0().flex().flex_col();
    if let Some((who, said)) = &m.reply {
        body = body.child(
            div()
                .flex()
                .gap_1()
                .text_size(px(12.))
                .text_color(p.muted)
                .child(Icon::new(IconName::Reply).size_3())
                .child(div().font_weight(FontWeight::SEMIBOLD).child(who.clone()))
                .child(div().truncate().child(said.clone())),
        );
    }
    if !m.grouped {
        body = body.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(m.name.clone()))
                .when_some(m.badge, |this, badge| this.child(sidebar::tag(badge, cx)))
                .child(div().text_size(px(11.)).text_color(p.muted).child(time(m.ts))),
        );
    }
    for (code, text) in model::parts(&m.text) {
        let text = SharedString::from(text.to_owned());
        body = body.child(if code {
            div()
                .my_1()
                .px_3()
                .py_2()
                .rounded(px(6.))
                .border_1()
                .border_color(p.border)
                .bg(p.surface)
                .font_family("Consolas")
                .text_size(px(13.))
                .child(text)
        } else {
            div().line_height(px(21.)).child(text)
        });
    }
    if m.edited {
        body = body.child(div().text_size(px(11.)).text_color(p.muted).child("(edited)"));
    }
    if !m.reactions.is_empty() {
        let chips = m.reactions.iter().enumerate().map(|(i, (emoji, count, mine))| {
            let emoji = emoji.clone();
            div()
                .id(("reaction", i))
                .aria_label(format!("{emoji} {count}"))
                .test_support()
                .px_2()
                .py(px(1.))
                .rounded(px(4.))
                .border_1()
                .border_color(if *mine { p.accent } else { p.border })
                .bg(if *mine { p.accent.opacity(0.14) } else { p.surface })
                .text_size(px(12.))
                .cursor_pointer()
                .child(format!("{emoji} {count}"))
                .on_click(cx.listener(move |app, _, window, cx| app.react(id, &emoji, window, cx)))
        });
        body = body.child(div().mt_1().flex().flex_wrap().gap_1().children(chips));
    }

    let mut tools = div()
        .absolute()
        .top(px(-10.))
        .right_4()
        .flex()
        .items_center()
        .gap(px(2.))
        .p(px(2.))
        .rounded(px(6.))
        .border_1()
        .border_color(p.border)
        .bg(p.elevated)
        .invisible()
        .group_hover("message", |s| s.visible());
    for (i, emoji) in QUICK_REACTIONS.into_iter().enumerate() {
        tools = tools.child(
            Button::new(("quick", i))
                .label(emoji)
                .ghost()
                .xsmall()
                .on_click(cx.listener(move |app, _, window, cx| app.react(id, emoji, window, cx))),
        );
    }
    let text = m.text.to_string();
    tools = tools
        .child(action("reply", IconName::Reply, "Reply").on_click(cx.listener(move |app, _, window, cx| {
            app.start_reply(id, window, cx);
        })))
        .child(action("copy", IconName::Copy, "Copy text").on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        }));
    if m.mine {
        tools =
            tools.child(action("edit", IconName::Pencil, "Edit").on_click(cx.listener(move |app, _, window, cx| {
                app.start_edit(id, window, cx);
            })));
    }
    if m.can_delete {
        tools =
            tools.child(action("delete", IconName::Trash, "Delete").on_click(cx.listener(move |_, _, window, cx| {
                dialogs::confirm(
                    "Delete this message?",
                    "It disappears for everyone who receives the deletion. Copies already made stay made.",
                    "Delete",
                    move |app, window, cx| app.delete(id, window, cx),
                    window,
                    cx,
                );
            })));
    }

    div()
        .id(tag)
        .group("message")
        .relative()
        .flex()
        .gap_3()
        .px_4()
        .py(px(2.))
        .hover(|s| s.bg(p.hover))
        .child(gutter)
        .child(body)
        .child(tools)
        .into_any_element()
}

fn composer(app: &Earlybird, cx: &mut Context<Earlybird>) -> impl IntoElement + use<> {
    let p = palette(cx);
    let banner = if app.editing.is_some() {
        Some("Editing your message".to_owned())
    } else {
        app.replying.and_then(|id| {
            let node = app.client.node();
            let state = node.server(&app.server?)?;
            Some(format!("Replying to {}", state.name_of(&state.message(&id)?.author)))
        })
    };
    let hint = move || div().text_size(px(11.)).text_color(p.muted);

    div()
        .flex_none()
        .px_4()
        .pb_2()
        .flex()
        .flex_col()
        .gap_1()
        .when_some(banner, |this, banner| {
            this.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(12.))
                    .text_color(p.accent)
                    .child(format!("{banner} · Esc to cancel"))
                    .child(action("cancel", IconName::X, "Cancel").on_click(cx.listener(|app, _, window, cx| {
                        app.cancel(window, cx);
                    }))),
            )
        })
        .child(
            div()
                .flex()
                .items_end()
                .gap_2()
                .p_1()
                .rounded(px(8.))
                .border_1()
                .border_color(p.strong_border)
                .bg(p.surface)
                .capture_action(cx.listener(Earlybird::on_up))
                .capture_action(cx.listener(Earlybird::on_escape))
                .child(Textarea::new(&app.composer).appearance(false).flex_1())
                .child(
                    Button::new("send")
                        .icon(Icon::new(IconName::SendHorizontal))
                        .label("Send")
                        .primary()
                        .on_click(cx.listener(|app, _, window, cx| app.submit(window, cx))),
                ),
        )
        .child(
            div()
                .flex()
                .justify_between()
                .gap_3()
                .child(hint().min_w_0().truncate().child("Shift+Enter: new line · ↑: edit your last"))
                .child(hint().flex_none().child("Signed · encrypted in transit")),
        )
}
