//! The call we are in, along the bottom of the window wherever we go in the app.

use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::Button;
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::sky::Scenery;
use super::wire::{Seat, Wire, wire};
use super::{GOLD, Kind, button, view_of};
use crate::app::Earlybird;
use crate::screen::Place;
use crate::settings::Section;
use crate::voice::{mute_hint, occupants};
use crate::{dialogs, extras, pages};

/// How high the bar is, and how much room is around it.
const HIGH: f32 = 88.;
const EDGE: f32 = 16.;
const BOTTOM: f32 = 14.;
/// The line above it, about screens.
const LINE: f32 = 52.;

/// How wide the name of the place is, the first three buttons with their longest words, and the last one.
const PLACE: f32 = 150.;
const WORDED: f32 = 452.;
const LEAVE: f32 = 104.;

/// Those on this wire are numbered from here on, to be told apart from those on the channels'.
const IN_BAR: usize = 10_000;

/// How much room everything else leaves for it.
pub fn room(app: &Earlybird) -> f32 {
    if app.call.is_none() {
        return EDGE;
    }
    HIGH + BOTTOM + 12. + if about_screens(app) { LINE } else { 0. }
}

/// Whether there is something to say about screens: ours, or one we watch elsewhere.
fn about_screens(app: &Earlybird) -> bool {
    let shares = app.call.as_ref().is_some_and(|call| call.sharing.is_some());
    shares || app.watching().is_some_and(|watching| watching.place != Place::Stage)
}

pub fn bar(app: &mut Earlybird, cx: &mut Context<Earlybird>) -> AnyElement {
    let Some((spot, call)) = app.client.voice().zip(app.call.as_ref()) else { return div().into_any_element() };
    let wide = app.room.width.as_f32() - 2. * EDGE;
    let problem = call.status.problem.clone();
    let sharing = call.sharing.is_some();
    let visiting = app.client.visiting();
    let (channel, server) = match &visiting {
        Some(place) => (place.channel_name.clone(), format!("{}, as a guest", place.server_name)),
        None => {
            let node = app.client.node();
            let state = node.server(&spot.server);
            let channel = state.and_then(|state| state.channel(&spot.channel)).map(|c| c.name.clone());
            (channel.unwrap_or_default(), state.map(|state| state.name.clone()).unwrap_or_default())
        }
    };
    let there = visiting.is_none().then_some(spot.server);
    let line = problem.unwrap_or_else(|| server.clone());
    let place = div()
        .id("voice-status")
        .aria_label(format!("Voice connected: {channel} · {server}"))
        .test_support()
        .flex_none()
        .w(px(PLACE))
        .px_2()
        .py_1()
        .rounded(px(12.))
        .child(
            div()
                .truncate()
                .text_size(px(17.))
                .line_height(px(22.))
                .font_weight(FontWeight::BOLD)
                .child(channel.clone()),
        )
        .child(div().truncate().text_size(px(13.)).line_height(px(18.)).child(line))
        .when_some(there, |this, server| {
            this.cursor_pointer()
                .hover(|s| s.bg(white().opacity(0.1)))
                .on_click(cx.listener(move |app, _, window, cx| app.select_server(server, window, cx)))
        });

    // Words only where there is room for all of them.
    let worded = wide >= 1150.;
    let (muted, deafened) = (app.muted || app.deafened, app.deafened);
    let act = |id: &'static str, icon: IconName, label: &'static str, tip: &'static str, on: bool, words: bool| {
        let button = button(id, if on { Kind::Main } else { Kind::OnCall }, cx);
        let button = button.h(px(52.)).rounded(px(16.)).icon(Icon::new(icon)).tooltip(tip).accessibility_label(tip);
        if words { button.label(label) } else { button.w(px(52.)).px(px(0.)) }.flex_none()
    };
    let mute = if muted {
        act("mute", IconName::MicOff, "Unmute", "Unmute (Ctrl+Shift+M)", true, worded)
    } else {
        act("mute", IconName::Mic, "Mute", "Mute (Ctrl+Shift+M)", false, worded).tooltip(mute_hint(app))
    };
    let deafen = if deafened {
        act("deafen", IconName::HeadphoneOff, "Hear again", "Undeafen (Ctrl+Shift+D)", true, worded)
    } else {
        act("deafen", IconName::Headphones, "Stop hearing", "Deafen (Ctrl+Shift+D)", false, worded)
    };
    let share = if sharing {
        act("share", IconName::ScreenShareOff, "Stop sharing", "Stop sharing (Ctrl+Shift+S)", true, worded)
    } else {
        act("share", IconName::ScreenShare, "Share my screen", "Share screen (Ctrl+Shift+S)", false, worded)
    };
    let mut acts: Vec<Button> = vec![
        mute.on_click(cx.listener(|app, _, _, cx| app.toggle_mute(cx))),
        deafen.on_click(cx.listener(|app, _, _, cx| app.toggle_deafen(cx))),
        share.on_click(cx.listener(|app, _, window, cx| app.toggle_share(window, cx))),
    ];
    if visiting.is_none() {
        let server = spot.server;
        acts.push(
            act("soundboard", IconName::Music, "Sounds", "Soundboard", false, false)
                .on_click(cx.listener(move |_, _, window, cx| extras::soundboard(server, window, cx))),
        );
        acts.push(
            act("guest", IconName::UserPlus, "Guest", "Invite a guest", false, false)
                .on_click(cx.listener(|app, _, window, cx| dialogs::invite_guest(app, window, cx))),
        );
    }
    acts.push(
        act("small-call", IconName::PictureInPicture2, "Small", "Small window that stays on top", false, false)
            .on_click(cx.listener(|app, _, window, cx| app.toggle_small_call(window, cx))),
    );
    acts.push(
        act("devices", IconName::AudioLines, "Devices", "Microphone and speakers", false, false)
            .on_click(cx.listener(|app, _, window, cx| app.open_page(pages::Place::App(Section::Voice), window, cx))),
    );
    let leave = button("leave-voice", Kind::Bright, cx)
        .h(px(52.))
        .rounded(px(16.))
        .icon(Icon::new(IconName::LogOut))
        .label("Leave")
        .accessibility_label("Leave voice")
        .flex_none()
        .on_click(cx.listener(|app, _, window, cx| app.leave_voice(window, cx)));

    // What is left between the name and the buttons is for whoever is there.
    let words = if worded { WORDED } else { 3. * 52. };
    let icons = (acts.len() - 3) as f32 * 52.;
    let gaps = (acts.len() + 2) as f32 * 8.;
    let left = wide - PLACE - words - icons - gaps - LEAVE - 28.;
    let people = occupants(app, spot.server, &[(spot.channel, String::new())]).into_iter().flatten();
    let people: Vec<Seat> = people.map(Seat::in_voice).collect();
    let view = view_of(app, &spot.server);
    let hang = Wire {
        size: 38.,
        step: 56.,
        sag: 4.,
        wide: (left - 10.).clamp(110., 440.),
        start: Some(14.),
        names: true,
        ink: white(),
        sun: view.colours().sun,
        gold: rgb(GOLD).into(),
    };
    let wire = wire(app, hang, people, IN_BAR, cx);
    let band = app.parts.skies.show(("call", 0), Scenery::Band(view), cx);
    let bar = div()
        .relative()
        .h(px(HIGH))
        .w_full()
        .rounded(px(26.))
        .overflow_hidden()
        .border_1()
        .border_color(white().opacity(0.12))
        .text_color(white())
        .child(band)
        .child(
            div()
                .relative()
                .size_full()
                .pl_3()
                .pr(px(14.))
                .flex()
                .items_center()
                .gap_2()
                .child(place)
                .child(div().flex_1().min_w_0().child(wire))
                .children(acts)
                .child(leave),
        );
    div()
        .size_full()
        .flex()
        .flex_col()
        .justify_end()
        .px(px(EDGE))
        .pb(px(BOTTOM))
        .children(about_screens(app).then(|| screens(app, cx)))
        .child(bar)
        .into_any_element()
}

/// Our own screen while others see it, and the one we watch while it is not in front of us.
fn screens(app: &Earlybird, cx: &mut Context<Earlybird>) -> impl IntoElement + use<> {
    let part = || {
        div()
            .h(px(44.))
            .px_4()
            .flex()
            .items_center()
            .gap_3()
            .rounded(px(14.))
            .bg(rgb(0x17172F))
            .text_color(white())
            .text_size(px(14.))
    };
    let mut parts = Vec::new();
    if let Some(sharing) = app.call.as_ref().and_then(|call| call.sharing.as_ref()) {
        let lines = sharing.lines(app.client.watchers());
        let mut lines = lines.into_iter();
        let what = lines.next().unwrap_or_default();
        let rest: Vec<String> = lines.collect();
        parts.push(
            part()
                .id("share-status")
                .aria_label(sharing.label(app.client.watchers().0))
                .test_support()
                .min_w_0()
                .child(div().flex_none().size(px(9.)).rounded_full().bg(rgb(0xFF6B6B)))
                .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).child(sharing.title()))
                .child(div().min_w_0().truncate().child(what))
                .child(div().min_w_0().truncate().text_color(white().opacity(0.75)).child(rest.join(" · ")))
                .when(!sharing.mirrored, |this| {
                    this.pr(px(5.)).child(
                        button("show-own-stream", Kind::OnCall, cx)
                            .flex_none()
                            .h(px(34.))
                            .px_3()
                            .rounded(px(10.))
                            .label("Show preview")
                            .accessibility_label("Show the preview of your stream")
                            .on_click(cx.listener(|app, _, window, cx| app.show_mirror(true, window, cx))),
                    )
                })
                .into_any_element(),
        );
    }
    if let Some(watching) = app.watching().filter(|watching| watching.place != Place::Stage) {
        let text = format!("Watching {}", watching.title());
        let show = if watching.place == Place::Outside { "Show here" } else { "Show" };
        parts.push(
            part()
                .id("watch-status")
                .aria_label(text.clone())
                .test_support()
                .flex_none()
                .pr(px(5.))
                .child(text)
                .child(
                    button("show-stage", Kind::Main, cx)
                        .h(px(34.))
                        .px_3()
                        .rounded(px(10.))
                        .label(show)
                        .accessibility_label("Show the screen you watch")
                        .on_click(cx.listener(|app, _, window, cx| app.show_stage(window, cx))),
                )
                .child(
                    button("stop-watching", Kind::OnCall, cx)
                        .h(px(34.))
                        .px_3()
                        .rounded(px(10.))
                        .label("Stop")
                        .accessibility_label("Stop watching")
                        .on_click(cx.listener(|app, _, window, cx| {
                            app.stop_watching(cx);
                            app.focus_composer(window, cx);
                        })),
                )
                .into_any_element(),
        );
    }
    div().h(px(LINE)).flex().items_start().gap_2().children(parts)
}
