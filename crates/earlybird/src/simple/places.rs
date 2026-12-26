//! Everywhere there is to go, in one list: home, every server with its channels below it once it is open, friends and
//! private conversations. At its top at home, what is new.

use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;

use chrono::Timelike;
use earlybird_core::ServerId;

use crate::app::Earlybird;
use crate::binds::{Does, hint};
use crate::ease::Reachable;
use crate::format::{colour_among, initials, local};
use crate::model::Who;
use crate::order::{Dragged, movable};
use crate::sidebar::{column, count_badge, find, group, inside, place, tool};

use crate::theme::palette;
use crate::{channels, dialogs, friends, menus, reading, talks};

/// How wide the list is.
pub const WIDE: f32 = 280.;

/// What somebody is greeted with at this hour.
fn greeting(hour: u32) -> &'static str {
    match hour {
        5..12 => "Good morning",
        12..18 => "Good afternoon",
        _ => "Good evening",
    }
}

/// How much is new, in how many places.
pub fn how_much(new: usize, places: usize) -> String {
    let messages = if new == 1 { "1 new message".to_owned() } else { format!("{new} new messages") };
    match (new, places) {
        (0, _) => "Nothing new since you were here.".to_owned(),
        (_, 1) => format!("{messages} in 1 place."),
        _ => format!("{messages} in {places} places."),
    }
}

/// Our name, the hour, and where something is new.
fn morning(app: &Earlybird, cx: &mut Context<Earlybird>) -> Div {
    let p = palette(cx);
    let name = Who::me(&app.client.node()).name;
    let new: Vec<_> = reading::places(app).into_iter().filter(|spot| spot.new > 0).collect();
    let words = how_much(new.iter().map(|spot| spot.new).sum(), new.len());
    let rows = new.into_iter().enumerate().map(|(n, spot)| {
        let (name, on, icon) = super::news::called(app, &spot);
        let label = if on.is_empty() { name.clone() } else { format!("{name} on {on}") };
        let row = place(("new-place", n), icon, name, false, true, cx)
            .aria_label(format!("{label}, {} new", spot.new))
            .test_support()
            .when(!on.is_empty(), |this| {
                this.child(div().flex_none().max_w(px(90.)).truncate().text_size(px(13.)).text_color(p.muted).child(on))
            })
            .child(count_badge(spot.new, cx))
            .on_click(cx.listener(move |app, event: &ClickEvent, window, cx| {
                app.go_or_beside(spot.server, spot.channel, event, window, cx);
            }));
        menus::on_channel(row, spot.server, spot.channel, cx).into_any_element()
    });
    let rows: Vec<_> = rows.collect();
    let hello = format!("{}, {name}", greeting(local(earlybird_core::now_ms()).hour()));
    div()
        .px_2()
        .pb_2()
        .child(
            div()
                .px_2()
                .pt_3()
                .text_size(px(26.))
                .line_height(px(32.))
                .font_weight(FontWeight::BOLD)
                .text_color(p.bright)
                .child(hello),
        )
        .child(div().px_2().pt_1().pb_3().text_size(px(14.)).text_color(p.secondary).child(words))
        .child(div().flex().flex_col().gap(px(2.)).children(rows))
}

/// One of our servers. The open one has its channels below it.
fn server(
    app: &Earlybird,
    index: usize,
    (id, name, new): (ServerId, String, usize),
    cx: &mut Context<Earlybird>,
) -> Div {
    let p = palette(cx);
    let open = app.beside() == Some(id);
    let hue = colour_among(&id, &app.client.node().my_servers());
    let tile = div()
        .flex_none()
        .size(px(28.))
        .rounded(px(9.))
        .flex()
        .items_center()
        .justify_center()
        .bg(hue)
        .text_color(white())
        .text_size(px(12.))
        .font_weight(FontWeight::BOLD)
        .child(initials(&name));
    let row = div()
        .id(("server", index))
        .aria_label(format!("Server {name}"))
        .test_support()
        .flex_1()
        .min_w_0()
        .h(px(40.))
        .px_2()
        .flex()
        .items_center()
        .gap(px(10.))
        .rounded(px(10.))
        .cursor_pointer()
        .reachable(cx)
        .hover(|s| s.bg(p.hover))
        .text_size(px(15.))
        .font_weight(if open || new > 0 { FontWeight::BOLD } else { FontWeight::SEMIBOLD })
        .text_color(if open || new > 0 { p.bright } else { p.secondary })
        .child(tile)
        .child(div().flex_1().min_w_0().truncate().child(name.clone()))
        .when(new > 0 && !open, |this| this.child(count_badge(new, cx)))
        .on_click(cx.listener(move |app, _, window, cx| {
            // While it is over a conversation, one looks at the channels next.
            let over = app.simple.open;
            app.select_server(id, window, cx);
            app.simple.open = over && !app.list_stays();
        }));
    let row = menus::on_server(movable(row, id, &name, Dragged::Colour(hue), cx), id, cx);
    let inside = open.then(|| inside(app, id, cx)).flatten();
    let (menu, rows) = inside.map_or((None, None), |(menu, rows)| (Some(menu), Some(rows)));
    let invite = open.then(|| {
        tool("invite", IconName::UserPlus, "Invite people")
            .small()
            .on_click(cx.listener(move |app, _, window, cx| dialogs::invite(app, id, window, cx)))
    });
    let head = div().px_2().flex().items_center().child(row).children(invite).children(menu);
    div().child(head).children(rows.map(|rows| menus::beside_channels(rows.pl(px(18.)).pb_2(), id, cx)))
}

/// The way home, where to find anything, and whether the list stays.
fn top(app: &Earlybird, cx: &mut Context<Earlybird>) -> Div {
    let p = palette(cx);
    let at_home = app.server.is_none() && app.pages.is_none();
    let new = {
        let node = app.client.node();
        talks::unread_at_home(&node) + friends::waiting(&node)
    };
    let home = div()
        .id("home")
        .aria_label("Home")
        .test_support()
        .relative()
        .flex_none()
        .size(px(36.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(10.))
        .cursor_pointer()
        .reachable(cx)
        .hover(|s| s.bg(p.hover))
        .child(app.crow(30., cx))
        .when(new > 0 && !at_home, |this| {
            this.child(div().absolute().top(px(-4.)).right(px(-6.)).child(count_badge(new, cx)))
        })
        .on_click(cx.listener(|app, _, window, cx| app.go_home(window, cx)));
    let kept = app.simple.kept;
    let keep: Option<Button> = (!at_home).then(|| {
        let (icon, words) = if kept {
            (IconName::PanelLeftClose, "Let the list go once I have chosen")
        } else {
            (IconName::PanelLeftOpen, "Keep the list open")
        };
        tool("keep-list", icon, words).on_click(cx.listener(move |app, _, window, cx| app.keep_list(!kept, window, cx)))
    });
    div()
        .flex_none()
        .h(px(52.))
        .px_2()
        .flex()
        .items_center()
        .gap_2()
        .child(menus::on_home(home, cx))
        .child(div().flex_1().min_w_0().child(find("Find anything…", cx)))
        .children(keep)
}

/// The column with all of it, and our own corner below.
pub fn list(app: &Earlybird, cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    let (servers, waiting, me, at_notes) = {
        let node = app.client.node();
        let mine = node.my_servers();
        let servers: Vec<_> = mine
            .iter()
            .filter_map(|id| {
                let state = node.server(id)?;
                let new = channels::news(&node, state) + talks::unread_beside(&node, id);
                Some((*id, state.name.clone(), new))
            })
            .collect();
        let waiting: Vec<ServerId> =
            node.pending_invites().iter().map(|i| i.server).filter(|s| !mine.contains(s)).collect();
        (servers, waiting, node.me(), app.server.is_some_and(|id| talks::is_notes(&node, &id)))
    };
    let at_home = app.server.is_none() && app.pages.is_none() && !app.on_stage();
    let morning = (at_home && !app.client.node().is_unused()).then(|| morning(app, cx));
    let servers: Vec<_> = servers.into_iter().enumerate().map(|(n, one)| server(app, n, one, cx)).collect();
    let waiting = waiting.into_iter().enumerate().map(|(n, id)| {
        let row =
            place(("waiting", n), IconName::Hourglass, "Joining…".into(), app.server == Some(id), false, cx).h(px(40.));
        let row = row.aria_label("Joining…").test_support();
        let row = row.on_click(cx.listener(move |app, _, window, cx| app.select_server(id, window, cx)));
        div().px_2().child(row)
    });
    let waiting: Vec<_> = waiting.collect();
    let add = place("add", IconName::Plus, "Create or join".into(), false, false, cx)
        .h(px(36.))
        .aria_label("Create or join")
        .test_support()
        .on_click(cx.listener(|_, _, window, cx| dialogs::add(window, cx)));
    let notes = place("notes", IconName::Pencil, "Notes to self".into(), at_notes, false, cx)
        .aria_label("Notes to self")
        .test_support()
        .on_click(cx.listener(move |app, _, window, cx| app.message(me, window, cx)));
    let new = tool("new-message", IconName::Plus, "New message")
        .xsmall()
        .on_click(cx.listener(|app, _, window, cx| talks::pick(app, None, window, cx)));
    let talks = talks::list(app, None, cx);
    let list = div()
        .id("people")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(px(2.))
        .pb_2()
        .children(morning)
        .children(servers)
        .children(waiting)
        .child(div().px_2().child(add))
        .child(group("PRIVATE", Some(new), cx))
        .child(div().px_2().flex().flex_col().gap(px(2.)).child(friends::row(app, cx)).child(notes))
        .children(talks);
    // The room below all that is for the server that is open.
    let list = match app.beside() {
        Some(id) => menus::beside_channels(list, id, cx).into_any_element(),
        None => list.into_any_element(),
    };
    let whole = column(app, top(app, cx), list, cx);
    div().size_full().bg(p.sidebar).child(whole).into_any_element()
}

/// The button that has the list come, for beside the name of a conversation.
pub fn button(app: &Earlybird, cx: &mut Context<Earlybird>) -> impl IntoElement + use<> {
    let p = palette(cx);
    let new = super::news::elsewhere(app).iter().map(|spot| spot.new).sum::<usize>();
    let tip = hint("All places", Does::Places, cx);
    div()
        .id("all-places")
        .aria_label("All places")
        .test_support()
        .relative()
        .size(px(40.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(12.))
        .cursor_pointer()
        .reachable(cx)
        .hover(|s| s.bg(p.hover))
        .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
        .child(Icon::new(IconName::Menu).size(px(22.)).text_color(p.bright))
        .when(new > 0, |this| {
            this.child(div().absolute().top(px(6.)).right(px(6.)).size(px(8.)).rounded_full().bg(p.gold))
        })
        .on_click(cx.listener(|app, _, window, cx| app.toggle_list(window, cx)))
}

#[cfg(test)]
mod tests {
    use super::{greeting, how_much};

    #[test]
    fn it_says_how_much_is_new() {
        assert_eq!(how_much(0, 0), "Nothing new since you were here.");
        assert_eq!(how_much(1, 1), "1 new message in 1 place.");
        assert_eq!(how_much(16, 3), "16 new messages in 3 places.");
        assert_eq!([4, 5, 12, 18].map(greeting), ["Good evening", "Good morning", "Good afternoon", "Good evening"]);
    }
}
