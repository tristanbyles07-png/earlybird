//! Home in Skies: a tall panel for each server, with its view, who is in voice, and what was said last with a box to
//! answer it; and one for our own conversations.

use earlybird_core::{EventId, ServerId};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::sky::{self, Crop, Scenery};
use super::view::View;
use super::wire::{Seat, Wire, named, wire};
use super::{GOLD, Ink, Kind, button, count, frame, link_on, side};
use crate::app::Earlybird;
use crate::ease::Reachable;
use crate::friends::Tab;
use crate::order::{Dragged, movable};
use crate::replies::{self, LINE, Last, WHO};
use crate::voice::occupants;
use crate::{channels, dialogs, hush, menus, talks};

const GAP: f32 = 12.;
/// How wide our own panel is.
const OURS: f32 = 268.;
const OURS_IN_LITTLE: f32 = 232.;
/// No panel gets narrower or lower than this: what does not fit is scrolled to.
const NARROWEST: f32 = 180.;
const LOWEST: f32 = 300.;
/// How much wider the first one is than the others.
const FIRST: f32 = 1.55;
/// Words on a view are the same by night and by day, as the view is.
const INK: u32 = 0xFFFFFF;

/// What a panel shows.
struct Panel {
    server: ServerId,
    name: String,
    view: View,
    here: Option<(usize, usize)>,
    /// How much is new, and in which channel.
    new: usize,
    new_in: Option<String>,
    said: Option<Last>,
    rooms: Vec<(EventId, String)>,
}

fn gather(app: &Earlybird, server: ServerId) -> Option<Panel> {
    let here = frame::here(app, &server);
    let in_use = channels::rooms_in_use(app, server);
    let said = app.last_on(&server);
    let node = app.client.node();
    let state = node.server(&server)?;
    let listed: Vec<_> = channels::listed(&node, state, None)
        .into_iter()
        .map(|channel| (hush::news(&node, &server, &channel.id), channel))
        .collect();
    let new_in = listed.iter().filter(|(new, _)| *new > 0).max_by_key(|(new, _)| *new);
    Some(Panel {
        server,
        name: state.name.clone(),
        view: View::of(state),
        here,
        new: listed.iter().map(|(new, _)| new).sum::<usize>() + talks::unread_beside(&node, &server),
        new_in: new_in.map(|(_, channel)| channel.name.clone()),
        said,
        rooms: channels::rooms(state, |room| in_use.contains(room))
            .into_iter()
            .map(|c| (c.id, c.name.clone()))
            .collect(),
    })
}

/// All of them, as high as `high`.
pub fn panels(app: &mut Earlybird, high: f32, cx: &mut Context<Earlybird>) -> AnyElement {
    let (servers, waiting) = {
        let node = app.client.node();
        let servers = node.my_servers();
        let waiting: Vec<ServerId> =
            node.pending_invites().iter().map(|i| i.server).filter(|s| !servers.contains(s)).collect();
        (servers, waiting)
    };
    app.moves.forget_panels();
    let our_wide = if app.is_roomy() { OURS } else { OURS_IN_LITTLE };
    let wide = app.room.width.as_f32() - 2. * 20. - our_wide - GAP;
    let ours = private(app, our_wide, high, cx);
    let panels: Vec<Panel> = servers.into_iter().filter_map(|id| gather(app, id)).collect();
    let all = panels.len() + waiting.len();
    let theirs = if all == 0 {
        beginning(app, cx).w(px(wide)).h(px(high)).into_any_element()
    } else {
        // One row for up to four, two for up to eight, and from there on rows of four.
        let across = if all <= 4 { all } else { all.div_ceil(2).min(4) };
        let rows = all.div_ceil(across);
        let row_high = if rows == 1 { high } else { ((high - GAP) / 2.).max(LOWEST) };
        let mut drawn: Vec<AnyElement> = Vec::new();
        let widths = |count: usize, first: bool| -> Vec<f32> {
            let room = wide - GAP * (count - 1) as f32;
            let others = (count - 1) as f32;
            // The first one gives up being wider before the others get too narrow.
            let one = (room / (others + if first { FIRST } else { 1. })).max(NARROWEST);
            (0..count).map(|n| if n == 0 { (room - one * others).max(NARROWEST) } else { one }).collect()
        };
        let size = |n: usize| {
            let row = n / across;
            let in_row = across.min(all - row * across);
            widths(in_row, row == 0 && in_row > 1)[n % across]
        };
        let servers = panels.len();
        for (n, one) in panels.into_iter().enumerate() {
            drawn.push(panel(app, n, one, size(n), row_high, cx));
        }
        for (n, id) in waiting.into_iter().enumerate() {
            drawn.push(joining(app, servers + n, id, size(servers + n), row_high, cx));
        }
        let mut lines = Vec::new();
        while !drawn.is_empty() {
            let rest = drawn.split_off(across.min(drawn.len()));
            lines.push(div().flex_none().flex().gap(px(GAP)).children(std::mem::replace(&mut drawn, rest)));
        }
        let list = div().id("servers").w(px(wide)).h(px(high)).overflow_scroll().rounded(px(28.));
        list.child(div().flex().flex_col().gap(px(GAP)).children(lines)).into_any_element()
    };
    div().flex().gap(px(GAP)).child(theirs).child(ours).into_any_element()
}

/// A panel with a view in it, and nothing else yet. `whose`: the server it is for, or none for our own.
#[expect(clippy::too_many_arguments)]
fn poster(
    app: &Earlybird,
    whose: Option<ServerId>,
    n: usize,
    view: View,
    crop: Crop,
    wide: f32,
    high: f32,
    cx: &mut App,
) -> Div {
    let sky = app.parts.skies.show(("panel", n), Scenery::Open(view, crop), cx);
    div()
        .flex_none()
        .relative()
        .w(px(wide))
        .h(px(high))
        .rounded(px(28.))
        .overflow_hidden()
        .text_color(rgb(INK))
        .child(sky)
        .child(app.moves.panel(whose, view, crop))
}

/// Words on a view, as large as there is room for.
fn name_on(view_wide: f32, high: f32, name: String, cx: &App) -> Div {
    let size = if view_wide >= 330. && high >= 420. { 38. } else { 25. };
    crate::design::heading(size, cx).text_color(rgb(INK)).truncate().child(name)
}

fn panel(app: &Earlybird, n: usize, one: Panel, wide: f32, high: f32, cx: &mut Context<Earlybird>) -> AnyElement {
    let Panel { server, name, view, here, new, new_in, said, rooms } = one;
    let people = occupants(app, server, &rooms);
    // The room with the most people is the one to join.
    let busiest = people.iter().enumerate().max_by_key(|(n, people)| (people.len(), std::cmp::Reverse(*n)));
    let busiest = busiest.filter(|(_, people)| !people.is_empty()).map(|(n, _)| n);
    let ours = app.client.voice().map(|spot| (spot.server, spot.channel));
    let line = |text: String| div().truncate().text_size(px(15.)).line_height(px(21.)).child(text);

    let top = div()
        .absolute()
        .top(px(26.))
        .left(px(24.))
        .right(px(20.))
        .flex()
        .flex_col()
        .child(name_on(wide, high, name.clone(), cx))
        .children(here.map(|(here, all)| line(format!("{here} of {all} here now")).mt_1()))
        .when(new > 0, |this| {
            let text = new_in.map_or_else(|| "new".to_owned(), |channel| format!("new in {channel}"));
            this.child(
                div()
                    .mt(px(12.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(count(new, cx))
                    .child(line(text).font_weight(FontWeight::SEMIBOLD)),
            )
        });

    let mut people: Vec<_> = people.into_iter().enumerate().collect();
    let there = busiest.map(|at| people.swap_remove(at).1).unwrap_or_default();
    let names: Vec<SharedString> = there.iter().map(|person| person.who.name.clone()).collect();
    let showing = there.iter().find(|person| person.sharing).map(|person| person.who.name.clone());
    let room = busiest.map(|at| rooms[at].clone());
    let colours = view.colours();
    let hang = Wire {
        size: 54.,
        step: 64.,
        sag: if there.is_empty() { 5. } else { 12. },
        wide,
        start: None,
        names: false,
        ink: rgb(colours.open.near).into(),
        sun: colours.sun,
        gold: rgb(GOLD).into(),
        plates: false,
    };
    let seats = there.into_iter().map(Seat::in_voice).collect();
    let wire = wire(app, hang, seats, 1000 * (n + 1), cx);
    let wire = div().absolute().left_0().top(px(high - (0.388 * high).min(270.) - 100.)).child(wire);

    // What there is room for on the land, below the wire: who is in voice, what was said, and a box to answer it.
    let room_high = (0.388 * high).min(270.) - 24.;
    let in_low = high < 400.;
    let talking = room.map(|(id, room)| {
        let joined = ours == Some((server, id));
        let doing = match showing {
            Some(name) if names.len() > 1 => format!("{name} shows their screen"),
            Some(name) => format!("{name} shows their screen in {room}"),
            None if names.len() > 1 => format!("{} are talking", named(&names)),
            None => format!("{} is in {room}", named(&names)),
        };
        (id, room, joined, line(doing))
    });
    let box_high = if in_low { 40. } else { 44. };
    let beside = wide >= 330.;
    let voice_high = match &talking {
        Some((_, _, false, _)) if !beside => LINE + 8. + 44.,
        Some((_, _, false, _)) => 44.,
        Some(_) => LINE,
        None => 0.,
    };
    let gap = if in_low { 6. } else { 10. };
    let answer = said.as_ref().and_then(|last| replies::write(app, server, &name, last, box_high, cx));
    let fits = |lines: f32, answer: bool, voice: f32| {
        let below = [(answer, box_high), (voice > 0., voice)];
        let below: f32 = below.iter().filter(|(there, _)| *there).map(|(_, high)| gap + high).sum();
        WHO + lines * LINE + below <= room_high
    };
    // Whoever is in voice sits on the wire as well, so words about them give way first. Then the box does, as a click on
    // what was said goes to where it can be answered. Once something is written in it, it stays, and the way in goes.
    let both = fits(1., answer.is_some(), voice_high.min(44.));
    let talking = talking.filter(|_| both || !app.is_answering(&server));
    let voice_high = if talking.is_some() { voice_high } else { 0. };
    let answer = answer.filter(|_| both || talking.is_none());
    let words = fits(1., answer.is_some(), voice_high);
    let lines = if fits(2., answer.is_some(), voice_high) { 2 } else { 1 };
    let talking = talking.map(|(id, room, joined, doing)| {
        let join = (!joined).then(|| {
            button(("join", n), Kind::Main, cx).flex_none().max_w_full().label(format!("Join {room}")).on_click(
                cx.listener(move |app, _, window, cx| {
                    // Without leaving home.
                    cx.stop_propagation();
                    app.join_voice(server, id, window, cx);
                }),
            )
        });
        let doing = (words || beside).then(|| doing.min_w_0());
        if beside {
            div().flex().items_center().justify_between().gap_3().children(doing).children(join)
        } else {
            div().flex().flex_col().items_start().gap(px(8.)).children(doing.map(|this| this.w_full())).children(join)
        }
    });
    let bottom = div()
        .absolute()
        .left(px(24.))
        .right(px(20.))
        .bottom(px(24.))
        .flex()
        .flex_col()
        .gap(px(gap))
        .children(said.map(|last| replies::said(server, &name, &last, lines, cx)))
        .children(answer)
        .children(talking);
    let panel = poster(app, Some(server), n, view, sky::PANEL, wide, high, cx)
        .child(top)
        .child(wire)
        .child(bottom)
        .id(("server", n))
        .aria_label(format!("Server {name}"))
        .test_support()
        .cursor_pointer()
        .reachable(cx)
        .on_click(cx.listener(move |app, _, window, cx| app.select_server(server, window, cx)));
    menus::on_server(movable(panel, server, &name, Dragged::View(view), cx), server, cx).into_any_element()
}

/// A server that nobody could let us into yet.
fn joining(app: &Earlybird, n: usize, id: ServerId, wide: f32, high: f32, cx: &mut Context<Earlybird>) -> AnyElement {
    poster(app, Some(id), n, View::given(&id), sky::PANEL, wide, high, cx)
        .id(("waiting", n))
        .aria_label("Joining…")
        .test_support()
        .cursor_pointer()
        .reachable(cx)
        .on_click(cx.listener(move |app, _, window, cx| app.select_server(id, window, cx)))
        .child(
            div()
                .absolute()
                .top(px(26.))
                .left(px(24.))
                .right(px(20.))
                .child(name_on(wide, high, "Joining…".into(), cx))
                .child(div().mt_1().text_size(px(15.)).child("Until whoever invited you can be reached")),
        )
        .into_any_element()
}

/// Our own conversations, friends, and the ways to another server.
fn private(app: &Earlybird, wide: f32, high: f32, cx: &mut Context<Earlybird>) -> AnyElement {
    let ink = Ink::on_view();
    let mut list = side::talks_beside(app, None, ink, cx);
    list.extend([side::notes_row(app, ink, cx), side::friends_row(app, ink, cx)]);
    let more = |id: &'static str, icon: IconName, label: &'static str, cx: &mut Context<Earlybird>| {
        div()
            .id(id)
            .aria_label(label)
            .test_support()
            .h(px(48.))
            .px_4()
            .flex()
            .items_center()
            .gap(px(14.))
            .rounded(px(14.))
            .cursor_pointer()
            .reachable(cx)
            .hover(|s| s.bg(white().opacity(0.12)))
            .text_size(px(15.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(Icon::new(icon).size(px(20.)).text_color(rgb(INK)))
            .child(label)
            .map(|this| match id {
                "add-create" => {
                    this.on_click(cx.listener(|app, _, window, cx| dialogs::create_server(app, window, cx)))
                }
                _ => this.on_click(cx.listener(|_, _, window, cx| dialogs::join("", window, cx))),
            })
    };
    let new = Button::new("new-message")
        .ghost()
        .size(px(40.))
        .rounded(px(12.))
        .icon(Icon::new(IconName::Plus).size(px(20.)).text_color(rgb(INK)))
        .tooltip("New message")
        .accessibility_label("New message")
        .on_click(cx.listener(|app, _, window, cx| talks::pick(app, None, window, cx)));
    let ways = div()
        .absolute()
        .left(px(10.))
        .right(px(10.))
        .bottom(px(16.))
        .child(more("add-create", IconName::Plus, "Start a server", cx))
        .child(more("add-join", IconName::UserPlus, "Join with an invite", cx));
    // In a low window the land makes room for what is written above it, and its lights go out behind what is written
    // on it.
    let low = high < 480.;
    let crop = if low { sky::LOW } else { sky::PANEL };
    let ground = Hsla::from(rgb(View::City.colours().open.near));
    let dark = div().absolute().left_0().right_0().bottom_0().h(px(132.)).bg(linear_gradient(
        0.,
        linear_color_stop(ground, 0.76),
        linear_color_stop(ground.opacity(0.), 1.),
    ));
    poster(app, None, 9_999, View::City, crop, wide, high, cx)
        .children(low.then_some(dark))
        .child(
            div()
                .absolute()
                .top(px(22.))
                .left(px(24.))
                .right(px(12.))
                .flex()
                .items_center()
                .child(div().flex_1().child(crate::design::heading(24., cx).text_color(rgb(INK)).child("Private")))
                .child(new),
        )
        .child(
            div()
                .id("people")
                .absolute()
                .top(px(72.))
                .left(px(-4.))
                .right(px(-4.))
                // Down to where the sky is still dark enough to read on.
                .max_h(px((high * 0.62 - 72.).max(124.)))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .children(list),
        )
        .child(ways)
        .into_any_element()
}

/// Home, for someone with no servers yet.
fn beginning(app: &Earlybird, cx: &mut Context<Earlybird>) -> Div {
    let sky = app.parts.skies.show(("panel", 0), Scenery::Open(View::Hills, sky::PANEL), cx);
    let words = "A server is a place for you and your friends. It lives on your computers: everyone keeps a copy, and \
                 there is no company or host in the middle.";
    let ways = div()
        .flex()
        .flex_wrap()
        .gap_3()
        .child(
            button("create", Kind::Main, cx)
                .h(px(52.))
                .icon(Icon::new(IconName::Plus))
                .label("Start a server")
                .accessibility_label("Create a server")
                .on_click(cx.listener(|app, _, window, cx| dialogs::create_server(app, window, cx))),
        )
        .child(
            button("join", Kind::Bright, cx)
                .h(px(52.))
                .icon(Icon::new(IconName::Mail))
                .label("Join with an invite")
                .on_click(cx.listener(|_, _, window, cx| dialogs::join("", window, cx))),
        )
        .child(
            button("befriend", Kind::OnCall, cx)
                .h(px(52.))
                .icon(Icon::new(IconName::UserPlus))
                .label("Add a friend")
                .on_click(cx.listener(|app, _, window, cx| app.open_friends(Tab::Add, window, cx))),
        );
    // Once this identity is in use, a backup may not replace it.
    let unused = app.client.node().is_unused();
    let restore = unused.then(|| {
        link_on(rgb(INK).into(), "restore", "Restore a backup")
            .ml(px(-18.))
            .on_click(cx.listener(|_, _, window, cx| dialogs::restore(window, cx)))
    });
    // It belongs to no server, and gives way like the others when one goes elsewhere.
    let place = app.moves.panel(Some(ServerId::default()), View::Hills, sky::PANEL);
    div().flex_none().relative().rounded(px(28.)).overflow_hidden().text_color(rgb(INK)).child(sky).child(place).child(
        div()
            .absolute()
            .top(px(30.))
            .left(px(32.))
            .right(px(32.))
            .flex()
            .flex_col()
            .items_start()
            .gap_4()
            .child(crate::design::heading(38., cx).text_color(rgb(INK)).child("Bring your friends together"))
            .child(div().max_w(px(520.)).text_size(px(16.)).line_height(px(24.)).child(words))
            .child(ways)
            .children(restore),
    )
}
