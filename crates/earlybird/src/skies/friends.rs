//! Our friends in Skies: who asks, who is here, and on the right how to add someone. Everything is on one page.

use earlybird_core::{Friend, Standing};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::side;
use crate::app::Earlybird;
use crate::ease::Reachable;
use crate::friends::{self, Tab};
use crate::menus;
use crate::model::Who;
use crate::pages::{boxed, head, room};
use crate::profile::{self, Pointed, small_heading};
use crate::talks;
use crate::theme::palette;

/// How wide the part is where one adds someone.
const ADDING: f32 = 290.;
const FACE: f32 = 44.;

/// A button as high as a face.
fn tall(button: Button) -> Button {
    button.h(px(FACE)).px(px(18.)).rounded(px(14.)).cursor_pointer()
}

/// Someone, what is said about them, and what can be done at the right.
fn row(
    app: &Earlybird,
    who: &Who,
    title: String,
    below: String,
    actions: Vec<Button>,
    cx: &mut Context<Earlybird>,
) -> Stateful<Div> {
    let p = palette(cx);
    let (key, at) = (who.key, Pointed::Member(who.key));
    let photo = side::person(app, who, FACE, cx);
    let photo = div()
        .id("photo")
        .aria_label(format!("Profile of {}", who.name))
        .test_support()
        .flex_none()
        .rounded_full()
        .cursor_pointer()
        .reachable(cx)
        .hover(|s| s.opacity(0.85))
        .child(photo)
        .on_click(cx.listener(move |app, _, window, cx| {
            cx.stop_propagation();
            profile::show(app, key, None, window, cx);
        }));
    let words = div()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .truncate()
                .text_size(px(16.))
                .line_height(px(22.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.bright)
                .child(title),
        )
        .child(div().truncate().text_size(px(14.)).line_height(px(20.)).text_color(p.secondary).child(below));
    div()
        .id(SharedString::from(format!("friend {}", who.name)))
        .aria_label(format!("Friend {}", who.name))
        .flex_none()
        .min_h(px(62.))
        .px(px(14.))
        .py(px(9.))
        .flex()
        .items_center()
        .gap(px(14.))
        .rounded(px(18.))
        .on_hover(cx.listener(move |app, over, _, cx| app.point(at, *over, cx)))
        .child(photo)
        .child(words)
        .children(actions)
}

/// Those who wait for an answer, ours or theirs.
fn requests(app: &Earlybird, all: &[Friend], cx: &mut Context<Earlybird>) -> Vec<AnyElement> {
    let mut rows = Vec::new();
    let turns: [fn(&Standing) -> bool; 3] = [
        |standing| *standing == Standing::Asking,
        |standing| matches!(standing, Standing::Asked { .. }),
        |standing| *standing == Standing::Ignored,
    ];
    for turn in turns {
        let these = all.iter().filter(|friend| turn(&friend.standing)).cloned().collect();
        // Not in the line below: that would hold the node for as long as the rows are made, and each asks it for more.
        let sorted = friends::sorted(&app.client.node(), these);
        for (who, friend) in sorted {
            let title = match friend.standing {
                Standing::Asking => format!("{} asks to be your friend", who.name),
                Standing::Ignored => format!("You ignore {}", who.name),
                _ => format!("You asked {}", who.name),
            };
            let (below, actions) = friends::waiting_for(app, &friend, cx);
            let actions = actions.into_iter().map(tall).collect();
            let row = row(app, &who, title, below, actions, cx).test_support();
            let row = menus::on_person(row, None, who.key, cx);
            rows.push(boxed(cx).mb(px(8.)).child(row).into_any_element());
        }
    }
    rows
}

fn people(app: &Earlybird, all: &[Friend], cx: &mut Context<Earlybird>) -> Vec<AnyElement> {
    let mut people =
        friends::sorted(&app.client.node(), all.iter().filter(|friend| friend.is_friend()).cloned().collect());
    // Whoever is here comes first.
    people.sort_by_key(|(who, _)| !app.client.is_online(&who.key));
    let over = palette(cx).hover;
    let rows = people.into_iter().map(|(who, _)| {
        let key = who.key;
        let doing = match app.client.is_online(&key) {
            true => app.doing(&key).unwrap_or_else(|| "Here now".into()),
            false => "Offline".into(),
        };
        let write = Button::new("write")
            .size(px(FACE))
            .rounded(px(14.))
            .icon(Icon::new(IconName::MessageCircle).size(px(20.)))
            .tooltip("Message")
            .accessibility_label(format!("Message {}", who.name))
            .on_click(cx.listener(move |app, _, window, cx| {
                cx.stop_propagation();
                app.message(key, window, cx);
            }));
        let row = row(app, &who, who.name.to_string(), doing, vec![write], cx)
            .test_support()
            .cursor_pointer()
            .hover(move |s| s.bg(over))
            .on_click(cx.listener(move |app, _, window, cx| app.message(key, window, cx)));
        menus::on_person(row, None, key, cx).into_any_element()
    });
    rows.collect()
}

/// People on our servers who are no friends yet.
fn known(app: &Earlybird, cx: &mut Context<Earlybird>) -> Vec<AnyElement> {
    let strangers = friends::strangers(app);
    let rows = strangers.into_iter().map(|who| {
        let add = tall(friends::add_known(&who, cx));
        let on = if app.client.is_online(&who.key) { "Here now" } else { "Offline" };
        let row = row(app, &who, who.name.to_string(), on.into(), vec![add], cx).test_support();
        menus::on_person(row, None, who.key, cx).into_any_element()
    });
    rows.collect()
}

/// A box on the right: what it is for, a few words about it, and the rest.
fn card(title: &'static str, about: &'static str, cx: &App) -> Div {
    let p = palette(cx);
    let title = div().text_size(px(17.)).font_weight(FontWeight::BOLD).text_color(p.bright).child(title);
    let about = div().text_size(px(14.)).line_height(px(20.)).text_color(p.secondary).child(about);
    boxed(cx).p(px(18.)).flex().flex_col().gap(px(10.)).child(div().child(title).child(about))
}

pub fn page(app: &Earlybird, cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    let all: Vec<Friend> = app.client.node().friends().cloned().collect();
    let ours: Vec<&Friend> = all.iter().filter(|friend| friend.is_friend()).collect();
    let here = ours.iter().filter(|friend| app.client.is_online(&friend.key)).count();
    let line = match ours.len() {
        0 => "Nobody yet. Write to each other and see who is around, without a server.".to_owned(),
        all => format!("{here} of {all} here now"),
    };
    let new = tall(Button::new("new-talk"))
        .map(gpui_kit::component::button::ButtonVariants::primary)
        .icon(Icon::new(IconName::MessageCirclePlus))
        .label("New message or group")
        .on_click(cx.listener(|app, _, window, cx| talks::pick(app, None, window, cx)));
    let new = (!ours.is_empty()).then(|| new.into_any_element());

    let requests = requests(app, &all, cx);
    let people = people(app, &all, cx);
    let known = known(app, cx);
    let nobody = (requests.is_empty() && people.is_empty() && known.is_empty()).then(|| {
        div().py(px(48.)).flex().flex_col().items_center().gap_4().child(app.crow(88., cx)).child(
            div()
                .max_w(px(360.))
                .text_center()
                .text_color(p.secondary)
                .child("Your friends will be here. Ask one with their code, or give yours away."),
        )
    });
    let list = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .when(!requests.is_empty(), |this| this.child(div().mb(px(8.)).children(requests)))
        .children(people)
        .when(!known.is_empty(), |this| {
            let heading = small_heading("ON YOUR SERVERS", cx).pt(px(18.)).pb(px(4.)).px(px(14.));
            this.child(heading).children(known)
        })
        .children(nobody);

    let add = card("Add a friend", "With their code. No server needed.", cx)
        .children(app.friends.boxes().map(|input| Input::new(input).h(px(48.))))
        .children(friends::outcome(app, cx))
        .child(tall(friends::ask(app, "Ask them", cx)).w_full());
    let mine = card("Your code", "Whoever has it can ask to be your friend.", cx)
        .child(friends::my_code(app, false, cx))
        .children(friends::copy_mine(app).map(|copy| tall(copy).w_full()))
        .child(tall(friends::renew_mine(app, cx)).w_full());

    let body = if room(app) >= 720. {
        let right = div().flex_none().w(px(ADDING)).flex().flex_col().gap(px(14.)).child(add).child(mine);
        div().flex().items_start().gap(px(28.)).child(list).child(right)
    } else {
        // Below each other. What one came for is on top.
        let cards = div()
            .flex_none()
            .flex()
            .items_start()
            .gap(px(14.))
            .children([add, mine].map(|card| card.flex_1().min_w_0()));
        let parts = [list.flex_none().into_any_element(), cards.into_any_element()];
        let adding_first = app.friends.tab == Tab::Add;
        let body = div().flex().flex_col().gap(px(20.));
        if adding_first { body.children(parts.into_iter().rev()) } else { body.children(parts) }
    };
    div()
        .flex_1()
        .min_w_0()
        .h_full()
        .bg(crate::design::style(cx).sheet)
        .child(
            div()
                .id("friends-page")
                .size_full()
                .overflow_y_scroll()
                .px(px(28.))
                .pt(px(26.))
                .pb(px(28.))
                .child(head("Your friends", line, new, cx))
                .child(body),
        )
        .into_any_element()
}
