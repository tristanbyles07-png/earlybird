//! Lists of people, and the right-hand column: who is on this server.

use earlybird_core::{Key, Member, Power, Rank, RoleInfo, ServerId, now_ms};
use gpui_kit::TestSupportExt;
use gpui_kit::component::Sizable;
use gpui_kit::component::button::Button;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::model::Who;
use crate::profile::{self, Pointed, badge, face, light};
use crate::roles::{self, Tint, tinted};
use crate::sidebar::{COLUMN, heading};
use crate::theme::palette;

/// The words above some people, in the colours of their role if they are listed for one.
fn title(text: String, tint: Option<Tint>, cx: &App) -> impl IntoElement + use<> {
    let text = SharedString::from(text);
    let words = tinted(&text, tint, cx);
    let line = div().id(text.clone()).aria_label(text).test_support();
    line.px_4().pt_4().pb_1().flex().child(heading("", cx).child(words))
}

fn person(
    app: &Earlybird,
    server: ServerId,
    who: Who,
    rank: Option<Rank>,
    online: bool,
    index: usize,
    cx: &mut Context<Earlybird>,
) -> impl IntoElement + use<> {
    let p = palette(cx);
    let key = who.key;
    let at = Pointed::Member(key);
    let photo = face(app, &who, 32., app.pointed == Some(at), cx);
    let doing = app.client.status_of(&key).line().filter(|_| online);
    let name = tinted(&who.name, who.tint, cx);
    div()
        .id(("member", index))
        .aria_label(format!("Member {}", who.name))
        .test_support()
        .flex_none()
        .mx_2()
        .px_2()
        .h(px(42.))
        .flex()
        .items_center()
        .gap_3()
        .rounded(px(4.))
        .cursor_pointer()
        .text_size(px(15.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.secondary)
        .when(!online, |this| this.opacity(0.5))
        .hover(|s| s.bg(p.hover).text_color(p.bright).opacity(1.))
        .on_hover(cx.listener(move |app, over, _, cx| app.point(at, *over, cx)))
        .on_click(cx.listener(move |app, _, window, cx| profile::show(app, key, Some(server), window, cx)))
        .child(photo.relative().child(light(online, 32., p.sidebar, cx)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .when(doing.is_some(), |this| this.line_height(px(18.)))
                        .child(div().min_w_0().truncate().child(name))
                        .children(badge(rank, cx)),
                )
                .children(doing.map(|doing| {
                    div()
                        .truncate()
                        .text_size(px(12.))
                        .line_height(px(15.))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(p.muted)
                        .child(doing)
                })),
        )
}

/// Someone in the list: who, their rank, and the first of their roles that is listed apart.
struct Entry {
    who: Who,
    rank: Option<Rank>,
    apart: Option<usize>,
}

/// People, those who are here first. `headings` are those of the roles that are listed apart, in their order.
fn groups(
    app: &Earlybird,
    server: ServerId,
    people: Vec<Entry>,
    headings: &[(String, Option<Tint>)],
    cx: &mut Context<Earlybird>,
) -> Vec<AnyElement> {
    let me = app.client.node().me();
    let (here, away): (Vec<_>, Vec<_>) =
        people.into_iter().partition(|one| one.who.key == me || app.client.is_online(&one.who.key));
    let mut rows = Vec::new();
    let mut index = 0;
    let mut apart: Vec<Vec<Entry>> = headings.iter().map(|_| Vec::new()).collect();
    let mut rest = Vec::new();
    for one in here {
        match one.apart {
            Some(role) => apart[role].push(one),
            None => rest.push(one),
        }
    }
    let apart = headings.iter().zip(apart).map(|((heading, tint), group)| (heading.as_str(), *tint, true, group));
    for (label, tint, online, group) in apart.chain([("ONLINE", None, true, rest), ("OFFLINE", None, false, away)]) {
        if group.is_empty() {
            continue;
        }
        rows.push(title(format!("{label} — {}", group.len()), tint, cx).into_any_element());
        for Entry { who, rank, .. } in group {
            index += 1;
            rows.push(person(app, server, who, rank, online, index, cx).into_any_element());
        }
    }
    rows
}

pub fn panel(app: &Earlybird, server: ServerId, cx: &mut Context<Earlybird>) -> impl IntoElement + use<> {
    let p = palette(cx);
    let column = div().id("members").w(px(COLUMN)).h_full().overflow_y_scroll().flex().flex_col().bg(p.sidebar).pb_4();
    let (people, headings, banned) = {
        let node = app.client.node();
        let me = node.me();
        let Some(state) = node.server(&server).filter(|s| s.members.contains_key(&me)) else { return column };
        let now = now_ms();
        let apart: Vec<_> = state.roles.iter().filter(|role| role.info.apart).collect();
        let entry = |m: &Member| Entry {
            who: Who::on(state, &m.key),
            rank: Some(m.rank),
            apart: apart.iter().position(|role| role.is_held_by(&m.key, now)),
        };
        let mut people: Vec<Entry> = state.members.values().map(entry).collect();
        people.sort_by_key(|one| (std::cmp::Reverse(one.rank), one.who.name.to_lowercase()));
        let banned: Vec<(Key, String, Option<String>)> = if roles::may(&node, app.sight, &server, Power::People) {
            state.banned.iter().map(|k| (*k, state.name_of(k), state.reasons.get(k).cloned())).collect()
        } else {
            Vec::new()
        };
        let heading = |info: &RoleInfo| {
            (info.name.to_uppercase(), Some((info.colour, info.second)).filter(|(colour, _)| *colour != 0))
        };
        (people, apart.iter().map(|role| heading(&role.info)).collect::<Vec<_>>(), banned)
    };
    let mut column = column.children(groups(app, server, people, &headings, cx));
    if !banned.is_empty() {
        column = column.child(title(format!("BANNED — {}", banned.len()), None, cx));
        for (i, (key, name, why)) in banned.into_iter().enumerate() {
            column = column.child(
                div()
                    .flex_none()
                    .px_4()
                    .min_h(px(36.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div().flex_1().min_w_0().text_color(p.muted).child(div().truncate().child(name)).children(
                            why.map(|why| div().truncate().text_size(px(12.)).line_height(px(15.)).child(why)),
                        ),
                    )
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
