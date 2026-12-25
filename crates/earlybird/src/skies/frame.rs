//! The window in Skies: the view of what is open behind everything, a bar across the top, channels on the left, the
//! conversation, people on the right, and the call along the bottom.

use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, TitleBar};
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::sky::{self, Scenery};
use super::{Ink, below, call, count, home, menu, side, start, view_here};
use crate::app::Earlybird;
use crate::design::{heading, style};
use crate::model::Who;
use crate::pages::{self, Place};
use crate::profile::{self, Pointed, face_and_sign};
use crate::theme::palette;
use crate::{birds, channels, chat, dialogs, friends, talks};

/// How high the bar across the top is.
pub const TOP: f32 = 84.;
/// The buttons of the window itself, in its corner.
const WINDOW_BUTTONS: f32 = 102.;
const BUTTON: f32 = 44.;
/// How wide the people on the right are.
pub const PEOPLE: f32 = 222.;
const BESIDE: f32 = 330.;
const EDGE: f32 = 16.;
/// How round what is in the middle is.
pub const ROUND: f32 = 26.;

/// The whole window. `stage` is the screen we watch, if it is shown here.
pub fn frame(app: &mut Earlybird, stage: Option<AnyElement>, cx: &mut Context<Earlybird>) -> AnyElement {
    let style = style(cx);
    if app.client.node().display_name().is_none() {
        return start::first(app, cx);
    }
    if app.stage_is_full() {
        return div().size_full().flex().children(stage).into_any_element();
    }
    let at_home = app.server.is_none() && !app.friends.open && stage.is_none() && app.pages.is_none();
    let bar = top(app, at_home, cx);
    let bottom = px(call::room(app));
    let page = div().size_full().relative().flex().flex_col().text_color(palette(cx).text);
    let call = app
        .call
        .is_some()
        .then(|| div().absolute().bottom_0().left_0().w_full().h(px(call::room(app))).child(app.parts.call()));
    if at_home {
        let high = app.room.height.as_f32() - TOP - bottom.as_f32().max(20.);
        let panels = home::panels(app, high, cx);
        return page
            .bg(palette(cx).rail)
            .child(bar)
            .child(div().flex_1().min_h_0().px(px(20.)).pb(bottom.max(px(20.))).child(panels))
            .children(call)
            .into_any_element();
    }

    let view = view_here(app);
    let behind = app.parts.skies.show(("behind", 0), Scenery::Behind(view, style.night), cx);
    let bigger = stage.is_some() && app.stage.bigger;
    let chat_beside = app.chat_beside();
    let page_inside = pages::view(app, cx).filter(|_| stage.is_none());
    let people = app.server.is_some() && app.members_shown() && stage.is_none() && page_inside.is_none();
    let roomy = app.is_roomy();
    let sheet = || {
        let sheet = div().relative().flex_1().min_w_0().h_full().flex().rounded(px(ROUND)).overflow_hidden();
        sheet.when(bigger, |this| this.ml(px(EDGE)))
    };
    let middle = match (stage, app.server) {
        (Some(stage), server) => {
            let beside = server
                .filter(|_| chat_beside)
                .map(|server| div().flex_none().w(px(BESIDE)).h_full().flex().child(chat::view(app, server, cx)));
            sheet().child(stage).children(beside)
        }
        (None, _) if page_inside.is_some() => sheet().children(page_inside),
        (None, Some(server)) => sheet().child(chat::view(app, server, cx)),
        (None, None) => sheet().child(friends::view(app, cx)),
    };
    let body = div()
        .relative()
        .flex_1()
        .min_h_0()
        .flex()
        .pr(px(EDGE))
        .pb(bottom)
        .when(!bigger, |this| this.child(app.parts.left(side::WIDE)))
        .child(middle)
        .when(people && roomy, |this| this.child(app.parts.members(PEOPLE)))
        // Where there is no room beside the conversation, they lie over it.
        .when(people && !roomy, |this| {
            this.child(
                div()
                    .absolute()
                    .top_0()
                    .right(px(EDGE))
                    .bottom(bottom)
                    .occlude()
                    .rounded(px(ROUND))
                    .overflow_hidden()
                    .bg(palette(cx).panel)
                    .border_1()
                    .border_color(palette(cx).border)
                    .shadow_lg()
                    .child(app.parts.members(PEOPLE)),
            )
        });
    let menu = app.menu_open.then(|| menu::menu(app, cx));
    let growing = app.moves.growing(app.room, style.night, cx);
    let page = page.child(behind);
    // What is on top stays where it is while a panel grows over the rest.
    let page = match growing {
        Some(growing) => {
            let bar = div().absolute().top_0().left_0().w_full().child(bar);
            page.child(div().flex_none().h(px(TOP))).child(body).child(growing).child(bar)
        }
        None => page.child(bar).child(body),
    };
    page.children(call).children(menu).into_any_element()
}

/// Something in the top bar that is clicked, not the bar itself, by which the window is moved.
fn above(inside: impl IntoElement) -> Div {
    div().flex_none().occlude().child(inside)
}

/// A picture to click in the top bar.
fn icon(id: &'static str, icon: IconName, tip: &'static str, on: bool, cx: &App) -> Button {
    let style = style(cx);
    let button = Button::new(id).ghost().w(px(BUTTON)).h(px(BUTTON)).rounded(px(14.)).cursor_pointer();
    button
        .icon(Icon::new(icon).size(px(20.)).text_color(style.ink))
        .tooltip(tip)
        .accessibility_label(tip)
        .when(on, |this| this.bg(style.over_sky))
}

/// How much is new anywhere but here.
fn new_elsewhere(app: &Earlybird) -> usize {
    let here = app.beside();
    let node = app.client.node();
    let servers = node.my_servers();
    let servers = servers.iter().filter(|id| Some(**id) != here);
    let theirs: usize =
        servers.filter_map(|id| Some(channels::news(&node, node.server(id)?) + talks::unread_beside(&node, id))).sum();
    let ours = if here.is_some() { talks::unread_at_home(&node) + friends::waiting(&node) } else { 0 };
    theirs + ours
}

/// How many are here, of all there are.
pub fn here(app: &Earlybird, server: &earlybird_core::ServerId) -> Option<(usize, usize)> {
    let node = app.client.node();
    let state = node.server(server)?;
    let me = node.me();
    let here = state.members.keys().filter(|key| **key == me || app.client.is_online(key)).count();
    Some((here, state.members.len()))
}

/// What is open, and what is said below that.
pub fn title(app: &Earlybird) -> (String, String) {
    let about = app.pages.as_ref().map(|open| open.place);
    if let Some(Place::App(_)) = about {
        return ("Settings".into(), "Earlybird, on this PC".into());
    }
    let Some(server) = app.beside() else { return ("Private".into(), "Only you and them".into()) };
    let line = match about {
        Some(_) => "Server settings".to_owned(),
        None => here(app, &server).map(|(here, all)| format!("{here} of {all} here now")).unwrap_or_default(),
    };
    let name = app.client.node().server(&server).map(|state| state.name.clone());
    (name.unwrap_or_else(|| "Joining…".into()), line)
}

fn top(app: &mut Earlybird, at_home: bool, cx: &mut Context<Earlybird>) -> Div {
    let style = style(cx);
    let new = if at_home { 0 } else { new_elsewhere(app) };
    let crow = div()
        .id("home")
        .aria_label("Home")
        .test_support()
        .relative()
        .size(px(52.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(16.))
        .cursor_pointer()
        .hover(|s| s.bg(style.over_sky))
        .child(div().rounded(px(12.)).overflow_hidden().child(app.crow(44., cx)))
        .when(new > 0, |this| this.child(div().absolute().top(px(-6.)).right(px(-5.)).child(count(new, cx))))
        .on_click(cx.listener(|app, _, window, cx| app.go_home(window, cx)));
    let name = if at_home {
        div().px_2().child(heading(21., cx).child("Earlybird")).into_any_element()
    } else {
        let (name, line) = title(app);
        let whole = name.clone();
        let words = div()
            .min_w_0()
            .flex()
            .flex_col()
            .items_start()
            .child(heading(23., cx).text_color(style.ink).max_w_full().truncate().child(name))
            .child(below(line, Ink::behind(cx)));
        let menu = Button::new("server-menu")
            .ghost()
            .h(px(58.))
            .max_w(px(360.))
            .px_3()
            .rounded(px(18.))
            .cursor_pointer()
            .accessibility_label(if app.beside().is_some() { "Server menu" } else { "Private menu" })
            .tooltip(whole)
            .child(
                div()
                    .max_w(px(330.))
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(words)
                    .child(Icon::new(IconName::ChevronDown).size(px(20.)).text_color(style.ink)),
            )
            .on_click(cx.listener(|app, _, _, cx| {
                app.menu_open = !app.menu_open;
                cx.notify();
            }));
        div().occlude().min_w_0().child(menu).into_any_element()
    };
    let wide = if at_home { 300. } else { 260. };
    let find = find(wide, at_home, cx);
    let light = if style.night {
        icon("light", IconName::Sun, "Day", false, cx)
    } else {
        icon("light", IconName::Moon, "Night", false, cx)
    };
    let light = light.on_click(cx.listener(|app, _, window, cx| app.turn_light(window, cx)));
    let listed = app.server.is_some() && !app.on_stage() && app.pages.is_none();
    let people = listed.then(|| {
        let shown = app.members_shown();
        let tip = if shown { "Hide members (Ctrl+U)" } else { "Show members (Ctrl+U)" };
        let button = icon("toggle-members", IconName::Users, tip, shown, cx);
        above(button.on_click(cx.listener(|app, _, _, cx| app.toggle_members(cx))))
    });
    // Our own corner is on the left, unless that has no place for it.
    let ours = (at_home || app.call.is_some() || app.stage.bigger && app.on_stage()).then(|| {
        let me = Who::me(&app.client.node());
        let key = me.key;
        let face = div()
            .id("me")
            .aria_label("Your profile")
            .test_support()
            .p(px(3.))
            .rounded_full()
            .cursor_pointer()
            .hover(|s| s.bg(style.over_sky))
            .on_hover(cx.listener(|app, over, _, cx| app.point(Pointed::Me, *over, cx)))
            .on_click(cx.listener(move |app, _, window, cx| profile::show(app, key, app.server, window, cx)))
            .child(face_and_sign(app, &me, 40., app.pointed == Some(Pointed::Me), birds::around_sign(cx), cx));
        [above(side::gear(cx)), above(face)]
    });
    div()
        .relative()
        .flex_none()
        .h(px(TOP))
        .w_full()
        .pl(px(if at_home { 16. } else { 12. }))
        .pr(px(WINDOW_BUTTONS + 10.))
        .flex()
        .items_center()
        .gap(px(6.))
        .text_color(style.ink)
        .children(handle())
        .child(above(crow))
        .child(name)
        .child(div().flex_1())
        .child(find)
        .child(above(light))
        .children(people)
        .children(ours.into_iter().flatten())
}

/// The buttons of the window, and what it is moved by. Windows is told the first of these that is under the pointer, so
/// the buttons do nothing unless they come first.
fn handle() -> [AnyElement; 2] {
    let hold = div().id("top").absolute().inset_0().window_control_area(WindowControlArea::Drag);
    [window_buttons().into_any_element(), hold.into_any_element()]
}

/// The buttons of the window once more, over a dialog: that covers those in the bar, and one can always close a window.
pub fn over_dialog() -> impl IntoElement {
    deferred(window_buttons().id("over-dialog").text_color(white()).occlude())
}

fn window_buttons() -> Div {
    let buttons = TitleBar::new().bg(transparent_black()).border_0().pl_0();
    div().absolute().top_0().right_0().w(px(WINDOW_BUTTONS)).child(buttons)
}

/// A top with nothing in it but what moves and closes the window.
pub fn bare_top() -> Div {
    div().relative().flex_none().h(px(34.)).w_full().text_color(white()).children(handle())
}

/// Looks like a box to search in, and opens the list of places to go to.
fn find(wide: f32, at_home: bool, cx: &mut Context<Earlybird>) -> impl IntoElement + use<> {
    let ink = Ink::behind(cx);
    let p = palette(cx);
    // There is no sky behind it at home.
    let (over, pointed) = if at_home { (p.surface, p.active) } else { (ink.over, ink.pointed) };
    div()
        .id("find")
        .aria_label("Find anything")
        .test_support()
        .occlude()
        .w(px(wide))
        .min_w(px(130.))
        .flex_shrink(1.)
        .h(px(48.))
        .px_4()
        .flex()
        .items_center()
        .gap_3()
        .rounded(px(16.))
        .bg(over)
        .cursor_pointer()
        .hover(move |s| s.bg(pointed))
        .child(Icon::new(IconName::Search).size(px(19.)).text_color(ink.words))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(15.))
                .font_weight(FontWeight::MEDIUM)
                .child("Find anything"),
        )
        .when(wide >= 200., |this| {
            this.child(div().flex_none().text_size(px(13.)).text_color(ink.soft).child("Ctrl K"))
        })
        .on_click(cx.listener(|app, _, window, cx| dialogs::quick_switch(app, window, cx)))
}

/// The page behind everything in a window with one conversation.
pub fn alone(app: &mut Earlybird, bar: AnyElement, body: Div, cx: &mut Context<Earlybird>) -> AnyElement {
    let view = view_here(app);
    let sky = sky::Scenery::Behind(view, style(cx).night);
    let behind = app.parts.skies.show(("behind", 0), sky, cx);
    let body = body.relative().px_2().pb_2();
    div().size_full().relative().flex().flex_col().child(behind).child(bar).child(body).into_any_element()
}
