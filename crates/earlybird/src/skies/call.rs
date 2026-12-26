//! The call we are in: all there is to do in it on the page of its voice channel, and the little one needs at the top of
//! the window everywhere else.

use earlybird_core::Key;
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::Button;
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::frame::EDGE;
use super::sky::Scenery;
use super::wire::{Seat, Wire, wire};
use super::{GOLD, Ink, Kind, below, button, side, view_of};
use crate::app::Earlybird;
use crate::binds::{Does, hint};
use crate::design::style;
use crate::ease::Reachable;
use crate::screen::Place;
use crate::settings::Section;
use crate::theme::palette;
use crate::voice::{Person, mute_hint, occupants};
use crate::{dialogs, extras, menus, pages};

/// How high the bar is, and that with everybody on a wire in it.
const LOW: f32 = 84.;
const HIGH: f32 = 100.;
/// The line above it, about screens.
const LINE: f32 = 52.;

/// How wide a button is, how much room is between two of them, and how much the words add to the first three.
const BUTTON: f32 = 52.;
const GAP: f32 = 8.;
const MUTE: f32 = 78.;
const DEAFEN: f32 = 116.;
const SHARE: f32 = 118.;
const LEAVE: f32 = 108.;
/// How wide the name of the place is, and the least a wire needs.
const PLACE: f32 = 150.;
const LEAST: f32 = 130.;

/// Those on this wire are numbered from here on, to be told apart from those on the channels'.
const IN_BAR: usize = 10_000;

/// Whether everybody is in the bar. Without a screen to watch, they have the page above it.
fn has_wire(app: &Earlybird) -> bool {
    app.on_stage()
}

/// How high the bar is with the line above it.
pub fn high(app: &Earlybird) -> f32 {
    let bar = if has_wire(app) { HIGH } else { LOW };
    bar + if about_screens(app) { LINE } else { 0. }
}

/// Whether there is something to say about screens: ours, or one we watch elsewhere.
fn about_screens(app: &Earlybird) -> bool {
    let shares = app.call.as_ref().is_some_and(|call| call.sharing.is_some());
    let elsewhere = app.watching().is_some_and(|watching| watching.place != Place::Stage);
    shares || elsewhere || !also_showing(app).is_empty()
}

/// Who else shows something while we watch a screen. Without one, that is said on the page itself.
fn also_showing(app: &Earlybird) -> Vec<(Key, SharedString)> {
    let Some((spot, watching)) = app.client.voice().zip(app.watching()).filter(|_| app.on_stage()) else {
        return Vec::new();
    };
    let (me, from) = (app.client.node().me(), watching.from);
    let there = occupants(app, spot.server, &[(spot.channel, String::new())]).into_iter().flatten();
    let others = there.filter(|one| one.sharing && one.who.key != me && one.who.key != from);
    others.map(|one| (one.who.key, one.who.name)).collect()
}

/// The names of the voice channel we are in and of its server, and what is wrong with the call.
fn where_we_are(app: &Earlybird) -> Option<(String, String, Option<String>)> {
    let (spot, call) = app.client.voice().zip(app.call.as_ref())?;
    let problem = call.status.problem.clone();
    if let Some(place) = app.client.visiting() {
        return Some((place.channel_name, format!("{}, as a guest", place.server_name), problem));
    }
    let node = app.client.node();
    let state = node.server(&spot.server);
    let channel = state.and_then(|state| state.channel(&spot.channel)).map(|c| c.name.clone());
    Some((channel.unwrap_or_default(), state.map(|state| state.name.clone()).unwrap_or_default(), problem))
}

/// What fits into a bar this wide, beside its buttons.
#[derive(Debug, Default, PartialEq)]
struct Fits {
    /// How wide the name of the place is, and the wire. Nothing: there is no room.
    place: f32,
    wire: f32,
    leave: bool,
    mute: bool,
    share: bool,
    deafen: bool,
}

fn fits(wide: f32, buttons: usize, wire: bool) -> Fits {
    let mut left = wide - 28. - buttons as f32 * (BUTTON + GAP) - BUTTON;
    let mut take = |much: f32| {
        let there = left >= much;
        left -= if there { much } else { 0. };
        there
    };
    let leave = take(LEAVE - BUTTON);
    let place = if take(PLACE + GAP) { PLACE } else { 0. };
    let on_wire = wire && take(LEAST + GAP);
    // Each only if all before it have theirs: they matter in this order.
    let mute = take(MUTE);
    let share = mute && take(SHARE);
    let deafen = share && take(DEAFEN);
    let wire = if on_wire { (LEAST + left).min(480.) } else { 0. };
    Fits { place, wire, leave, mute, share, deafen }
}

/// The bar, with the line above it. On the page of the voice channel.
pub fn bar(app: &mut Earlybird, cx: &mut Context<Earlybird>) -> AnyElement {
    let Some((spot, (channel, server, problem))) = app.client.voice().zip(where_we_are(app)) else {
        return div().into_any_element();
    };
    let wide = app.room.width.as_f32() - side::WIDE - EDGE;
    let sharing = app.call.as_ref().is_some_and(|call| call.sharing.is_some());
    let visiting = app.client.visiting().is_some();
    let on_stage = app.on_stage();
    let has_chat = app.is_roomy() && app.server.is_some();
    let buttons = 5 + if visiting { 0 } else { 2 } + usize::from(has_chat) + usize::from(on_stage);
    let fits = fits(wide, buttons, has_wire(app));

    let (muted, deafened) = (app.muted || app.deafened, app.deafened);
    let act = |id: &'static str, icon: IconName, label: &'static str, tip: SharedString, on: bool, words: bool| {
        let button = button(id, if on { Kind::Main } else { Kind::OnCall }, cx);
        let button =
            button.h(px(BUTTON)).rounded(px(16.)).icon(Icon::new(icon)).tooltip(tip.clone()).accessibility_label(tip);
        if words { button.label(label) } else { button.w(px(BUTTON)).px(px(0.)) }.flex_none()
    };
    let mute = if muted {
        act("mute", IconName::MicOff, "Unmute", hint("Unmute", Does::Mute, cx), true, fits.mute)
    } else {
        act("mute", IconName::Mic, "Mute", hint("Mute", Does::Mute, cx), false, fits.mute).tooltip(mute_hint(app, cx))
    };
    let deafen = if deafened {
        act("deafen", IconName::HeadphoneOff, "Hear again", hint("Undeafen", Does::Deafen, cx), true, fits.deafen)
    } else {
        act("deafen", IconName::Headphones, "Stop hearing", hint("Deafen", Does::Deafen, cx), false, fits.deafen)
    };
    let share = if sharing {
        act("share", IconName::ScreenShareOff, "Stop sharing", hint("Stop sharing", Does::Share, cx), true, fits.share)
    } else {
        act("share", IconName::ScreenShare, "Share screen", hint("Share screen", Does::Share, cx), false, fits.share)
    };
    let mut acts: Vec<Button> = vec![
        mute.on_click(cx.listener(|app, _, _, cx| app.toggle_mute(cx))),
        deafen.on_click(cx.listener(|app, _, _, cx| app.toggle_deafen(cx))),
        share.on_click(cx.listener(|app, _, window, cx| app.toggle_share(window, cx))),
    ];
    if !visiting {
        let server = spot.server;
        acts.push(
            act("soundboard", IconName::Music, "Sounds", "Soundboard".into(), false, false)
                .on_click(cx.listener(move |_, _, window, cx| extras::soundboard(server, window, cx))),
        );
        acts.push(
            act("guest", IconName::UserPlus, "Guest", "Invite a guest".into(), false, false)
                .on_click(cx.listener(|app, _, window, cx| dialogs::invite_guest(app, window, cx))),
        );
    }
    acts.push(
        act("small-call", IconName::PictureInPicture2, "Small", "Small window that stays on top".into(), false, false)
            .on_click(cx.listener(|app, _, window, cx| app.toggle_small_call(window, cx))),
    );
    acts.push(
        act("devices", IconName::AudioLines, "Devices", "Microphone and speakers".into(), false, false)
            .on_click(cx.listener(|app, _, window, cx| app.open_page(pages::Place::App(Section::Voice), window, cx))),
    );
    if has_chat {
        let beside = app.stage.chat;
        let tip = if beside { "Hide the chat" } else { "Show the chat beside it" };
        acts.push(
            act("chat-beside", IconName::MessageCircle, "Chat", tip.into(), beside, false)
                .on_click(cx.listener(move |app, _, window, cx| app.show_chat_beside(!beside, window, cx))),
        );
    }
    if on_stage {
        acts.push(
            act("stop-watching", IconName::MonitorX, "Stop watching", "Stop watching".into(), false, false).on_click(
                cx.listener(|app, _, window, cx| {
                    app.stop_watching(cx);
                    app.focus_composer(window, cx);
                }),
            ),
        );
    }
    let leave = leave(Kind::Bright, fits.leave, cx).h(px(BUTTON)).rounded(px(16.));
    let leave = if fits.leave { leave } else { leave.w(px(BUTTON)).px(px(0.)) };

    let line = problem.unwrap_or_else(|| match app.watching().filter(|_| on_stage) {
        Some(watching) => watching.title(),
        None => server.clone(),
    });
    let place = (fits.place > 0.).then(|| {
        let name = div().truncate().text_size(px(17.)).line_height(px(22.)).font_weight(FontWeight::BOLD);
        div()
            .flex_none()
            .w(px(fits.place))
            .pl_2()
            .child(name.child(channel.clone()))
            .child(div().truncate().text_size(px(13.)).line_height(px(18.)).child(line))
    });
    let view = view_of(app, &spot.server);
    let wire = (fits.wire > 0.).then(|| {
        let people = occupants(app, spot.server, &[(spot.channel, String::new())]).into_iter().flatten();
        let hang = Wire {
            size: 56.,
            step: 68.,
            sag: 4.,
            wide: fits.wire,
            start: None,
            names: false,
            ink: white(),
            sun: view.colours().sun,
            gold: rgb(GOLD).into(),
            plates: false,
        };
        wire(app, hang, people.map(Seat::in_voice).collect(), IN_BAR, cx)
    });
    let band = app.parts.skies.show(("call", 0), Scenery::Band(view), cx);
    let bar = div()
        .id("voice-status")
        .aria_label(format!("Voice connected: {channel} · {server}"))
        .test_support()
        .relative()
        .h(px(if has_wire(app) { HIGH } else { LOW }))
        .w_full()
        .rounded(px(26.))
        .overflow_hidden()
        .text_color(white())
        .child(band)
        .child(
            div()
                .relative()
                .size_full()
                .px(px(14.))
                .flex()
                .items_center()
                .gap(px(GAP))
                .children(place)
                .child(div().flex_1().min_w_0().flex().justify_center().children(wire))
                .children(acts)
                .child(leave),
        );
    let bar = menus::on_our_sound(bar, cx);
    div()
        .size_full()
        .flex()
        .flex_col()
        .justify_end()
        .children(about_screens(app).then(|| screens(app, cx)))
        .child(bar)
        .into_any_element()
}

fn leave(kind: Kind, worded: bool, cx: &mut Context<Earlybird>) -> Button {
    button("leave-voice", kind, cx)
        .icon(Icon::new(IconName::LogOut))
        .when(worded, |this| this.label("Leave"))
        .tooltip("Leave the call")
        .accessibility_label("Leave voice")
        .flex_none()
        .on_click(cx.listener(|app, _, window, cx| app.leave_voice(window, cx)))
}

/// Where we are talking, at the top of every other page, and the way back there.
pub fn pill(app: &Earlybird, at_home: bool, roomy: bool, cx: &mut Context<Earlybird>) -> Option<AnyElement> {
    let (channel, server, problem) = where_we_are(app)?;
    let spot = app.client.voice()?;
    let ink = Ink::behind(cx);
    let (style, p) = (style(cx), palette(cx));
    let sharing = app.call.as_ref().and_then(|call| call.sharing.as_ref());
    let watching = app.watching().map(|watching| (watching.title(), watching.place == Place::Outside));
    let me = app.client.node().me();
    let others = occupants(app, spot.server, &[(spot.channel, String::new())]).into_iter().flatten();
    let others: Vec<Person> = others.collect();
    let line = match (problem, sharing, &watching) {
        (Some(problem), ..) => problem,
        (None, Some(sharing), _) => match app.client.watchers().0 {
            0 => sharing.title().to_owned(),
            watchers => format!("{}, {watchers} watching", sharing.title()),
        },
        (None, None, Some((title, _))) => title.clone(),
        (None, None, None) => side::in_a_line(&others, me),
    };
    let label = sharing.map(|sharing| sharing.label(app.client.watchers().0));
    let shares = label.is_some();
    // Red while others see our screen: that is easily forgotten elsewhere.
    let dot = div().flex_none().size(px(10.)).rounded_full();
    let dot = dot.bg(if shares { rgb(0xFF6B6B).into() } else { style.talking });
    let words = div()
        .min_w_0()
        .child(div().truncate().text_size(px(15.)).line_height(px(19.)).font_weight(FontWeight::BOLD).child(if roomy {
            format!("You are in {channel}")
        } else {
            channel.clone()
        }))
        .child(below(line, ink).text_size(px(13.)).line_height(px(17.)));
    let place = div()
        .id("voice-status")
        .aria_label(format!("Voice connected: {channel} · {server}"))
        .test_support()
        .min_w_0()
        .max_w(px(if roomy { 260. } else { 150. }))
        .h_full()
        .pl(px(14.))
        .pr(px(10.))
        .flex()
        .items_center()
        .gap(px(11.))
        .rounded(px(16.))
        .cursor_pointer()
        .reachable(cx)
        .hover(move |s| s.bg(ink.over))
        .on_click(cx.listener(|app, _, window, cx| app.open_lounge(window, cx)))
        .child(dot)
        .child(words);
    let place = match label {
        Some(label) => {
            let status = div().id("share-status").aria_label(label).test_support();
            status.min_w_0().h_full().child(place).into_any_element()
        }
        None => place.into_any_element(),
    };
    let small = |button: Button| button.flex_none().h(px(40.)).rounded(px(13.));
    let icon = |id: &'static str, icon: IconName, tip: SharedString, on: bool, cx: &App| {
        let button = small(button(id, if on { Kind::Main } else { Kind::Quiet }, cx)).w(px(40.)).px(px(0.));
        let button = if on { button } else { button.bg(p.button) };
        button.icon(Icon::new(icon).size(px(19.))).tooltip(tip.clone()).accessibility_label(tip)
    };
    let show = watching.map(|(title, outside)| {
        div()
            .id("watch-status")
            .aria_label(format!("Watching {title}"))
            .test_support()
            .flex_none()
            .flex()
            .gap(px(6.))
            .child(
                small(button("show-stage", Kind::Main, cx))
                    .px(px(13.))
                    .label(if outside { "Show here" } else { "Show" })
                    .accessibility_label("Show the screen you watch")
                    .on_click(cx.listener(|app, _, window, cx| app.show_stage(window, cx))),
            )
            .when(roomy, |this| {
                this.child(icon("stop-watching", IconName::MonitorX, "Stop watching".into(), false, cx).on_click(
                    cx.listener(|app, _, window, cx| {
                        app.stop_watching(cx);
                        app.focus_composer(window, cx);
                    }),
                ))
            })
    });
    let preview = sharing.is_some_and(|sharing| !sharing.mirrored).then(|| {
        icon("show-own-stream", IconName::Eye, "Show the preview of your stream".into(), false, cx)
            .on_click(cx.listener(|app, _, window, cx| app.show_mirror(true, window, cx)))
    });
    let stop = shares.then(|| {
        icon("share", IconName::ScreenShareOff, hint("Stop sharing", Does::Share, cx), true, cx)
            .on_click(cx.listener(|app, _, window, cx| app.toggle_share(window, cx)))
    });
    let mute = if app.muted || app.deafened {
        icon("mute", IconName::MicOff, hint("Unmute", Does::Mute, cx), true, cx)
    } else {
        icon("mute", IconName::Mic, hint("Mute", Does::Mute, cx), false, cx).tooltip(mute_hint(app, cx))
    };
    let hear = app.deafened.then(|| {
        icon("deafen", IconName::HeadphoneOff, hint("Undeafen", Does::Deafen, cx), true, cx)
            .on_click(cx.listener(|app, _, _, cx| app.toggle_deafen(cx)))
    });
    // White does not show by day, when what it lies on is white as well.
    let leave = small(leave(if style.night { Kind::Bright } else { Kind::Main }, roomy, cx));
    let leave = if roomy { leave.px(px(13.)) } else { leave.w(px(40.)).px(px(0.)) };
    let pill = div()
        .occlude()
        .min_w_0()
        .h(px(54.))
        .p(px(7.))
        .pl(px(5.))
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded(px(20.))
        // At home there is no view behind it to stand out from.
        .bg(if at_home { p.surface } else { style.sheet })
        .text_color(ink.words)
        .child(place)
        .children(show)
        .child(mute.on_click(cx.listener(|app, _, _, cx| app.toggle_mute(cx))))
        .children(hear)
        .children(preview)
        .children(stop)
        .child(leave);
    Some(menus::on_our_sound(pill, cx).into_any_element())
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
    for (n, (key, name)) in also_showing(app).into_iter().take(2).enumerate() {
        parts.push(
            part()
                .min_w_0()
                .pr(px(5.))
                .child(div().min_w_0().truncate().child(format!("{name} is showing their screen too")))
                .child(
                    button(("watch-too", n), Kind::Main, cx)
                        .flex_none()
                        .h(px(34.))
                        .px_3()
                        .rounded(px(10.))
                        .label("Watch")
                        .accessibility_label(format!("Watch {name}'s screen"))
                        .on_click(cx.listener(move |app, _, window, cx| app.watch_screen(key, window, cx))),
                )
                .into_any_element(),
        );
    }
    div().h(px(LINE)).flex().items_start().gap_2().children(parts)
}

#[cfg(test)]
mod tests {
    use super::{BUTTON, DEAFEN, Fits, GAP, LEAVE, MUTE, PLACE, SHARE, fits};

    #[test]
    fn the_bar_never_runs_over_its_end() {
        for wide in (560..1900).step_by(20) {
            for (buttons, wire) in [(5, false), (7, false), (8, true), (9, true)] {
                let wide = wide as f32;
                let Fits { place, wire, leave, mute, share, deafen } = fits(wide, buttons, wire);
                let words = [(mute, MUTE), (share, SHARE), (deafen, DEAFEN), (leave, LEAVE - BUTTON)];
                let words: f32 = words.iter().filter(|(there, _)| *there).map(|(_, much)| much).sum();
                let gap = |much: f32| if much > 0. { much + GAP } else { 0. };
                let all = 28. + buttons as f32 * (BUTTON + GAP) + BUTTON + words + gap(place) + gap(wire);
                assert!(all <= wide || (words == 0. && place == 0.), "{buttons} buttons in {wide} need {all}");
            }
        }
        let usual = fits(980., 8, false);
        assert!(usual.place == PLACE && usual.leave && usual.mute);
        assert!(fits(980., 9, true).wire > 0., "everybody is there while one watches");
    }
}
