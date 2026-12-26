//! The right side in Skies: who is on this server, by role. Each role has a line in its colours beside its people.

use earlybird_core::{Rank, ServerId};
use gpui_kit::TestSupportExt;
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::{Ink, side};
use crate::app::Earlybird;
use crate::ease::Reachable;
use crate::members::{Banned, Group, everybody, unban};
use crate::menus;
use crate::model::Who;
use crate::profile::{self, Pointed, badge};
use crate::roles::{Tint, readable, tinted};

/// What is above a group. Those who are only here, or gone, are listed for nothing else.
fn heading(group: &Group, ink: Ink) -> impl IntoElement + use<> {
    let words = match (group.name.as_str(), group.tint, group.here) {
        ("Online", None, true) => "Here",
        (name, ..) => name,
    };
    words_above(group.label(), words.to_owned(), group.people.len(), ink)
}

fn words_above(label: String, words: String, count: usize, ink: Ink) -> impl IntoElement + use<> {
    div()
        .id(SharedString::from(label.clone()))
        .aria_label(label)
        .test_support()
        .flex_none()
        .h(px(40.))
        .pl(px(26.))
        .pr_2()
        .flex()
        .items_center()
        .gap_2()
        .text_size(px(14.))
        .text_color(ink.soft)
        .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(words))
        .child(div().flex_none().text_size(px(13.)).child(count.to_string()))
}

/// The line beside those with a role.
fn line((first, second): Tint, cx: &App) -> Div {
    let line = div().absolute().left(px(12.)).top(px(3.)).bottom(px(3.)).w(px(4.)).rounded_full();
    let (first, second) = (readable(first, cx), readable(second.unwrap_or(first), cx));
    line.bg(linear_gradient(180., linear_color_stop(first, 0.), linear_color_stop(second, 1.)))
}

fn person(
    app: &Earlybird,
    server: ServerId,
    (who, rank): (Who, Option<Rank>),
    here: bool,
    index: usize,
    ink: Ink,
    cx: &mut Context<Earlybird>,
) -> impl IntoElement + use<> {
    let key = who.key;
    let at = Pointed::Member(key);
    let doing = app.doing(&key).filter(|_| here);
    let photo = side::person(app, &who, 40., cx);
    let row = div()
        .id(("member", index))
        .aria_label(format!("Member {}", who.name))
        .test_support()
        .flex_none()
        .ml(px(20.))
        .h(px(54.))
        .px(px(6.))
        .flex()
        .items_center()
        .gap_3()
        .rounded(px(16.))
        .cursor_pointer()
        .reachable(cx)
        .text_size(px(15.))
        .text_color(if here { ink.words } else { ink.soft })
        .hover(move |s| s.bg(ink.over))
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
                        .line_height(px(20.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(div().min_w_0().truncate().child(tinted(&who.name, None, cx)))
                        .children(badge(rank, cx)),
                )
                .children(doing.map(|doing| super::below(doing, ink).text_size(px(13.)).line_height(px(18.)))),
        );
    menus::on_person(row, Some(server), key, cx)
}

pub fn panel(app: &Earlybird, server: ServerId, cx: &mut Context<Earlybird>) -> AnyElement {
    let ink = Ink::behind(cx);
    let mut list = div().id("members").size_full().overflow_y_scroll().flex().flex_col().pb_4();
    let Some((groups, banned)) = everybody(app, server) else { return list.into_any_element() };
    let mut index = 0;
    for group in groups {
        list = list.child(heading(&group, ink));
        let line = group.tint.map(|tint| line(tint, cx));
        let mut people = div().flex_none().relative().mb_2().flex().flex_col().children(line);
        for one in group.people {
            index += 1;
            people = people.child(person(app, server, one, group.here, index, ink, cx));
        }
        list = list.child(people);
    }
    if !banned.is_empty() {
        let count = banned.len();
        list = list.child(words_above(format!("BANNED — {count}"), "Banned".into(), count, ink));
        for (n, Banned { key, name, why }) in banned.into_iter().enumerate() {
            let why = why.map(|why| super::below(why, ink).text_size(px(13.)).line_height(px(18.)));
            list = list.child(
                div()
                    .flex_none()
                    .pl(px(26.))
                    .min_h(px(44.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_color(ink.words)
                    .child(div().flex_1().min_w_0().child(div().truncate().child(name)).children(why))
                    .child(unban(server, n, key, cx)),
            );
        }
    }
    list.into_any_element()
}
