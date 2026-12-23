//! The right-hand column: who is here.

use earlybird_core::{Key, Role, ServerId};
use gpui_kit::TestSupportExt;
use gpui_kit::component::Sizable;
use gpui_kit::component::button::Button;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::chat::avatar;
use crate::dialogs;
use crate::model::badge;
use crate::sidebar::{dot, tag};
use crate::theme::palette;

struct Person {
    key: Key,
    name: String,
    role: Option<Role>,
    online: bool,
}

pub fn panel(app: &Earlybird, server: ServerId, cx: &mut Context<Earlybird>) -> impl IntoElement + use<> {
    let p = palette(cx);
    let column = div()
        .id("members")
        .w(px(232.))
        .flex_none()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .bg(p.sidebar)
        .border_l_1()
        .border_color(p.border)
        .py_2();
    let (me, people, banned) = {
        let node = app.client.node();
        let me = node.me();
        let Some(state) = node.server(&server).filter(|s| s.members.contains_key(&me)) else { return column };
        let mut people: Vec<Person> = state
            .members
            .values()
            .map(|m| Person {
                key: m.key,
                name: state.name_of(&m.key),
                role: Some(m.role),
                online: m.key == me || app.client.is_online(&m.key),
            })
            .collect();
        people.sort_by_key(|p| (std::cmp::Reverse(p.role), p.name.to_lowercase()));
        let banned: Vec<(Key, String)> = if state.role_of(&me) >= Some(Role::Admin) {
            state.banned.iter().map(|k| (*k, state.name_of(k))).collect()
        } else {
            Vec::new()
        };
        (me, people, banned)
    };

    let heading = |text: String| {
        div().px_4().pt_3().pb_1().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(p.muted).child(text)
    };
    let mut column = column;
    let mut index = 0;
    for online in [true, false] {
        let group: Vec<_> = people.iter().filter(|p| p.online == online).collect();
        if group.is_empty() {
            continue;
        }
        let label = if online { "ONLINE" } else { "OFFLINE" };
        column = column.child(heading(format!("{label} — {}", group.len())));
        for person in group {
            let key = person.key;
            index += 1;
            let mine = key == me;
            column = column.child(
                div()
                    .id(("member", index as usize))
                    .aria_label(format!("Member {}", person.name))
                    .test_support()
                    .mx_2()
                    .px_2()
                    .py_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(4.))
                    .when(!online, |this| this.opacity(0.55))
                    .when(!mine, |this| {
                        this.cursor_pointer().hover(|s| s.bg(p.hover)).on_click(
                            cx.listener(move |app, _, window, cx| dialogs::member(app, server, key, window, cx)),
                        )
                    })
                    .child(
                        avatar(&key, &person.name, 28.)
                            .relative()
                            .child(div().absolute().bottom(px(-1.)).right(px(-1.)).child(dot(online, cx))),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(if mine {
                        format!("{} (you)", person.name)
                    } else {
                        person.name.clone()
                    }))
                    .when_some(badge(person.role), |this, text| this.child(tag(text, cx))),
            );
        }
    }
    if !banned.is_empty() {
        column = column.child(heading(format!("BANNED — {}", banned.len())));
        for (i, (key, name)) in banned.into_iter().enumerate() {
            column = column.child(
                div()
                    .mx_2()
                    .px_2()
                    .py_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().truncate().text_color(p.muted).child(name))
                    .child(
                        Button::new(("unban", i))
                            .label("Unban")
                            .xsmall()
                            .on_click(cx.listener(move |app, _, window, cx| app.unban(server, key, window, cx))),
                    ),
            );
        }
    }
    column
}
