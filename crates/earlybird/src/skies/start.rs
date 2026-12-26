//! How everything begins in Skies: our own name, a server with its view, and one we look at before joining it.

use earlybird_core::ServerId;
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable, Icon, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::sky::{self, Scenery};
use super::view::View;
use super::wire::{Seat, Wire, wire};
use super::{GOLD, Kind, button, frame, link};
use crate::app::Earlybird;
use crate::design::heading;
use crate::ease::Reachable;
use crate::model::Who;
use crate::pages::{part, warning};
use crate::theme::palette;
use crate::{about, dialogs};

/// How many views are beside each other.
const IN_ROW: usize = 4;
const _: () = assert!(View::ALL.len().is_multiple_of(IN_ROW), "a row would be left out");

/// Ours, with the name that is being written.
fn ourselves(app: &Earlybird, name: Option<String>) -> Who {
    let me = Who::me(&app.client.node());
    Who { name: name.map_or(me.name, SharedString::from), ..me }
}

fn hang(view: View, size: f32, wide: f32, sag: f32) -> Wire {
    Wire {
        size,
        step: size * 1.25,
        sag,
        wide,
        start: None,
        names: false,
        ink: rgb(view.colours().open.near).into(),
        sun: view.colours().sun,
        gold: rgb(GOLD).into(),
        plates: false,
    }
}

/// The first page anybody sees. All we need is a name, and it lands on the wire while it is being written.
pub fn first(app: &mut Earlybird, cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    let (wide, high) = (app.room.width.as_f32(), app.room.height.as_f32());
    let sky = app.parts.skies.show(("behind", 0), Scenery::Open(View::Hills, sky::FIRST), cx);
    let bar = frame::bare_top();
    let name = app.name_input.read(cx).value().trim().to_owned();
    let seats = if name.is_empty() { Vec::new() } else { vec![Seat::here(ourselves(app, Some(name.clone())), None)] };
    // A little below the middle, as long as the words above and the card below leave it that much room.
    let small = high < 700.;
    let hang = hang(View::Hills, if small { 48. } else { 64. }, wide, 16.);
    let line = wire(app, hang, seats, 40_000, cx);
    let said = "There is no account and no password. Who you are is a key, kept on this computer.";
    let words = div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(if small { 6. } else { 10. }))
        .text_color(white())
        .child(app.crow(if small { 60. } else { 76. }, cx))
        .child(heading(if small { 30. } else { 40. }, cx).text_color(white()).child("Welcome to Earlybird"))
        .child(
            div()
                .max_w(px(470.))
                .text_center()
                .text_size(px(17.))
                .line_height(px(24.))
                .font_weight(FontWeight::MEDIUM)
                .child(said),
        );
    let card = div()
        .w(px(420.))
        .p(px(22.))
        .flex()
        .flex_col()
        .gap_3()
        .rounded(px(28.))
        .bg(p.elevated)
        .child(part("THE NAME YOUR FRIENDS WILL SEE", cx).child(Input::new(&app.name_input)))
        .child(
            button("continue", Kind::Main, cx)
                .w_full()
                .label("Continue")
                .disabled(name.is_empty())
                .on_click(cx.listener(|app, _, window, cx| app.save_first_name(window, cx))),
        )
        .child(
            link("restore", "Restore a backup", cx)
                .on_click(cx.listener(|_, _, window, cx| dialogs::restore(window, cx))),
        );
    let inside = div()
        .relative()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_between()
        .pt(px(if small { 4. } else { 28. }))
        .pb(px(if small { 24. } else { 52. }))
        .child(words)
        .child(line)
        .child(card);
    div().size_full().relative().flex().flex_col().child(sky).child(bar).child(inside).into_any_element()
}

/// Starting a server.
struct Starting {
    app: Entity<Earlybird>,
    name: Entity<InputState>,
    view: View,
    problem: Option<SharedString>,
    _typing: Subscription,
}

/// How large that is, if the window has the room.
const SIZE: (f32, f32) = (920., 572.);
/// How wide the part is where one writes and chooses.
const ASKING: f32 = 420.;

/// Asks for a name and a view, with the server growing beside them.
pub fn create(app: &Earlybird, window: &mut Window, cx: &mut Context<Earlybird>) {
    let taken: Vec<View> = {
        let node = app.client.node();
        node.my_servers().iter().filter_map(|id| node.server(id).map(View::of)).collect()
    };
    // One that no other of ours has, so that they are easy to tell apart. Our own places have the city.
    let free = View::ALL.into_iter().find(|view| *view != View::City && !taken.contains(view));
    let app = cx.entity();
    let name = cx.new(|cx| InputState::new(window, cx).placeholder("Night owls"));
    dialogs::focus_later(&name, window, cx);
    let starting = cx.new(|cx| {
        let typing = cx.subscribe(&name, |_: &mut Starting, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Starting { app, name, view: free.unwrap_or(View::Hills), problem: None, _typing: typing }
    });
    window.open_dialog(cx, move |dialog, window, _| {
        let room = window.viewport_size();
        let (wide, high) = (px(SIZE.0).min(room.width - px(48.)), px(SIZE.1).min(room.height - px(40.)));
        let on_enter = starting.clone();
        dialog
            .p_0()
            .w(wide)
            .centered()
            .child(div().h(high).w_full().child(starting.clone()))
            .on_ok(move |_, window, cx| on_enter.update(cx, |this, cx| this.go(window, cx)))
    });
}

impl Starting {
    /// Starts it, and says whether that went well.
    fn go(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let (name, view) = (self.name.read(cx).value().to_string(), self.view);
        let started = self.app.update(cx, |app, cx| {
            let server = app.client.create_server(&name)?;
            app.client.act(server, |node| node.set_view(server, view.number()))?;
            app.select_server(server, window, cx);
            anyhow::Ok(())
        });
        self.problem = started.as_ref().err().map(|error| format!("That did not work: {error:#}.").into());
        cx.notify();
        started.is_ok()
    }

    fn thumb(&self, n: usize, view: View, high: f32, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let on = view == self.view;
        let sky =
            self.app.update(cx, |app, cx| app.parts.skies.show(("start", n), Scenery::Open(view, sky::THUMB), cx));
        div()
            .id(("view", n))
            .aria_label(format!("{}{}", view.name(), if on { ", chosen" } else { "" }))
            .test_support()
            .flex_1()
            .p(px(2.))
            .rounded(px(16.))
            .border_2()
            .border_color(if on { palette(cx).bright } else { transparent_black() })
            .cursor_pointer()
            .reachable(cx)
            .hover(|s| s.opacity(0.9))
            .child(div().relative().h(px(high)).rounded(px(12.)).overflow_hidden().child(sky))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.view = view;
                cx.notify();
            }))
    }
}

impl Render for Starting {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let (name, view) = (self.name.read(cx).value().trim().to_owned(), self.view);
        let room = window.viewport_size();
        let wide = SIZE.0.min(room.width.as_f32() - 48.) - ASKING;
        let high = SIZE.1.min(room.height.as_f32() - 40.);
        let (sky, line) = self.app.update(cx, |app, cx| {
            let sky = app.parts.skies.show(("start", 99), Scenery::Open(view, sky::LARGE), cx);
            let me = Seat::here(ourselves(app, None), None);
            (sky, wire(app, hang(view, 52., wide, 8.), vec![me], 41_000, cx))
        });
        let shown = if name.is_empty() { "Your server".to_owned() } else { name.clone() };
        let picture = div()
            .relative()
            .flex_none()
            .w(px(wide))
            .h_full()
            .rounded_l(px(28.))
            .overflow_hidden()
            .text_color(white())
            .child(sky)
            .child(
                heading(36., cx)
                    .absolute()
                    .top(px(28.))
                    .left(px(28.))
                    .right(px(20.))
                    .line_clamp(3)
                    .text_color(white().opacity(if name.is_empty() { 0.6 } else { 1. }))
                    .child(shown),
            )
            .child(div().absolute().left_0().top(px(high * 0.66 - 66.)).child(line));
        // In a low window, too, all of this is there without scrolling.
        let low = high < SIZE.1;
        let tall = if low { 42. } else { 52. };
        let thumbs: Vec<_> = View::ALL.into_iter().enumerate().map(|(n, view)| self.thumb(n, view, tall, cx)).collect();
        let mut thumbs = thumbs.into_iter();
        let rows = [(); View::ALL.len() / IN_ROW]
            .map(|()| div().flex().gap(px(2.)).children(thumbs.by_ref().take(IN_ROW).collect::<Vec<_>>()));
        let app = self.app.clone();
        let saved = link("add-saved", "Open one you saved", cx).icon(Icon::new(IconName::FolderOpen)).on_click(
            move |_, window, cx| {
                window.close_dialog(cx);
                app.update(cx, |_, cx| about::bring_back(window, cx));
            },
        );
        let start = button("ok", Kind::Main, cx).w_full().label("Start it").disabled(name.is_empty()).on_click(
            cx.listener(|this, _, window, cx| {
                if this.go(window, cx) {
                    window.close_dialog(cx);
                }
            }),
        );
        let asking =
            div()
                .id("asking")
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_y_scroll()
                .px(px(26.))
                .pt(px(24.))
                .pb(px(if low { 10. } else { 18. }))
                .flex()
                .flex_col()
                .gap(px(if low { 14. } else { 18. }))
                .child(
                    div().child(heading(26., cx).child("Start a server")).child(
                        div().mt_1().text_size(px(16.)).line_height(px(22.)).text_color(p.secondary).child(
                            "A place for you and your friends. Everyone keeps a copy, so it belongs to all of you.",
                        ),
                    ),
                )
                .child(part("WHAT IS IT CALLED?", cx).child(Input::new(&self.name)))
                .child(part("ITS VIEW", cx).child(div().mx(px(-4.)).flex().flex_col().gap(px(2.)).children(rows)))
                .children(warning("start-problem", &self.problem, cx))
                .child(div().flex_1())
                .child(div().flex().flex_col().gap_1().child(start).child(saved));
        div().size_full().flex().child(picture).child(asking)
    }
}

/// How wide the card is with a server we look at.
pub const LOOK: f32 = 640.;

/// The top of that card: its view, its name, and who of its people is here, on a wire.
pub fn top_of_look(app: &Earlybird, server: ServerId, cx: &mut Context<Earlybird>) -> Option<Div> {
    let (name, view, here, all) = {
        let node = app.client.node();
        let state = node.looking_at(&server)?;
        let here = state.members.keys().filter(|key| app.client.is_online(key));
        let here: Vec<Who> = here.map(|key| Who::on(state, key)).collect();
        (state.name.clone(), View::of(state), here, state.members.len())
    };
    let sky = app.parts.skies.show(("look", 1), Scenery::Open(view, sky::LOOK), cx);
    let line = match (here.len(), all) {
        (_, 1) => "1 person".to_owned(),
        (here, all) => format!("{here} of {all} here now"),
    };
    let seats = here.into_iter().map(|who| Seat::here(who, None)).collect();
    let wire = wire(app, hang(view, 46., LOOK, 9.), seats, 42_000, cx);
    // In a low window the words below need the room more.
    let low = app.room.height < px(700.);
    let high = if low { 164. } else { 246. };
    let line = div().text_size(px(15.)).font_weight(FontWeight::MEDIUM).child(line);
    // In such a one the wire goes through where it would be under the name.
    let (below_name, on_ground) =
        if low { (None, Some(line.absolute().left(px(28.)).bottom(px(12.)))) } else { (Some(line), None) };
    Some(
        div()
            .relative()
            .flex_none()
            .h(px(high))
            .overflow_hidden()
            .rounded_t(px(28.))
            .text_color(white())
            .child(sky)
            .child(
                div()
                    .absolute()
                    .top(px(20.))
                    .left(px(28.))
                    .right(px(28.))
                    .child(heading(34., cx).text_color(white()).truncate().child(name))
                    .children(below_name),
            )
            .child(div().absolute().left_0().top(px(high - 156.)).child(wire))
            .children(on_ground),
    )
}
