//! Lists of people, and the right-hand column: who is on this server.

use earlybird_core::{Key, Member, Power, Rank, ServerId, now_ms};
use gpui_kit::TestSupportExt;
use gpui_kit::component::Sizable;
use gpui_kit::component::button::Button;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::design::{corner, letters};
use crate::ease::Reachable;
use crate::menus;
use crate::model::Who;
use crate::profile::{self, Pointed, badge, face_and_sign};
use crate::roles::{self, Tint, tinted};
use crate::sidebar::{COLUMN, heading};
use crate::theme::palette;

/// The words above some people, in the colours of their role if they are listed for one.
fn title(name: &str, count: usize, tint: Option<Tint>, cx: &App) -> impl IntoElement + use<> {
    let words = tinted(&SharedString::from(format!("{name}, {count}")), tint, cx);
    let label = SharedString::from(format!("{} — {count}", name.to_uppercase()));
    let line = div().id(label.clone()).aria_label(label).test_support();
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
    let photo = face_and_sign(app, &who, 32., app.pointed == Some(at), p.sidebar, cx);
    let doing = app.doing(&key).filter(|_| online);
    let name = tinted(&who.name, who.tint, cx);
    let row = div()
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
        .rounded(corner(4., cx))
        .cursor_pointer()
        .reachable(cx)
        .text_size(px(15.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.secondary)
        .when(!online, |this| this.opacity(0.5))
        .hover(|s| s.bg(p.hover).text_color(p.bright).opacity(1.))
        .on_hover(cx.listener(move |app, over, _, cx| app.point(at, *over, cx)))
        .on_click(cx.listener(move |app, _, window, cx| profile::show(app, key, Some(server), window, cx)))
        .child(photo)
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
                        .text_size(letters(12., cx))
                        .line_height(px(15.))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(p.muted)
                        .child(doing)
                })),
        );
    menus::on_person(row, Some(server), key, cx)
}

/// People listed under the same words.
pub struct Group {
    /// The role they are listed for, or whether they are here.
    pub name: String,
    pub tint: Option<Tint>,
    pub here: bool,
    pub people: Vec<(Who, Option<Rank>)>,
}

impl Group {
    pub fn label(&self) -> String {
        format!("{} — {}", self.name.to_uppercase(), self.people.len())
    }
}

/// Someone who was put out for good, and why.
pub struct Banned {
    pub key: Key,
    pub name: String,
    pub why: Option<String>,
}

/// Everybody on a server: those who are here first, by the first of their roles that is listed apart. Nothing for those
/// who are not on it.
pub fn everybody(app: &Earlybird, server: ServerId) -> Option<(Vec<Group>, Vec<Banned>)> {
    let node = app.client.node();
    let me = node.me();
    let state = node.server(&server).filter(|s| s.members.contains_key(&me))?;
    let now = now_ms();
    let apart: Vec<_> = state.roles.iter().filter(|role| role.info.apart).collect();
    let group = |name: &str, tint, here| Group { name: name.to_owned(), tint, here, people: Vec::new() };
    let mut groups: Vec<Group> = apart
        .iter()
        .map(|role| &role.info)
        .map(|info| group(&info.name, Some((info.colour, info.second)).filter(|(colour, _)| *colour != 0), true))
        .collect();
    groups.extend([group("Online", None, true), group("Offline", None, false)]);
    let mut people: Vec<&Member> = state.members.values().collect();
    people.sort_by_cached_key(|m| (std::cmp::Reverse(m.rank), state.name_of(&m.key).to_lowercase()));
    for member in people {
        let here = member.key == me || app.client.is_online(&member.key);
        let role = apart.iter().position(|role| role.is_held_by(&member.key, now)).filter(|_| here);
        let place = role.unwrap_or(apart.len() + usize::from(!here));
        groups[place].people.push((Who::on(state, &member.key), Some(member.rank)));
    }
    groups.retain(|group| !group.people.is_empty());
    let banned = if roles::may(&node, app.sight, &server, Power::People) {
        let banned = state.banned.iter();
        banned.map(|k| Banned { key: *k, name: state.name_of(k), why: state.reasons.get(k).cloned() }).collect()
    } else {
        Vec::new()
    };
    Some((groups, banned))
}

/// Lets someone who was banned come back.
pub fn unban(server: ServerId, n: usize, key: Key, cx: &mut Context<Earlybird>) -> Button {
    Button::new(("unban", n))
        .label("Unban")
        .xsmall()
        .on_click(cx.listener(move |app, _, window, cx| app.unban(server, key, window, cx)))
}

pub fn panel(app: &Earlybird, server: ServerId, cx: &mut Context<Earlybird>) -> impl IntoElement + use<> {
    let p = palette(cx);
    let mut column =
        div().id("members").w(px(COLUMN)).h_full().overflow_y_scroll().flex().flex_col().bg(p.sidebar).pb_4();
    let Some((groups, banned)) = everybody(app, server) else { return column };
    let mut index = 0;
    for group in groups {
        column = column.child(title(&group.name, group.people.len(), group.tint, cx));
        for (who, rank) in group.people {
            index += 1;
            column = column.child(person(app, server, who, rank, group.here, index, cx));
        }
    }
    if !banned.is_empty() {
        column = column.child(title("Banned", banned.len(), None, cx));
        for (i, Banned { key, name, why }) in banned.into_iter().enumerate() {
            column = column.child(
                div()
                    .flex_none()
                    .px_4()
                    .min_h(px(36.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().text_color(p.muted).child(div().truncate().child(name)).children(
                        why.map(|why| div().truncate().text_size(letters(12., cx)).line_height(px(15.)).child(why)),
                    ))
                    .child(unban(server, i, key, cx)),
            );
        }
    }
    column
}
