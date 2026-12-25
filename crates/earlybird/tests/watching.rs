//! Watching someone's screen, on screen: where the chat is, filling the screen, and in a window of its own. What is shared
//! is the test pattern, and nothing is looked at but the windows of the test copies. Run it with
//!
//! `cargo test -p earlybird --features driver --test watching -- --ignored --nocapture`

mod desk;

use desk::{Desk, Found, Shot, alike, pause, until};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, IsZoomed, PostMessageW, SW_MAXIMIZE, ShowWindow, WM_CLOSE,
};

/// The colours of the test pattern, from left to right.
const BARS: [[u8; 3]; 8] =
    [[255, 255, 255], [255, 255, 0], [0, 255, 255], [0, 255, 0], [255, 0, 255], [255, 0, 0], [0, 0, 255], [0, 0, 0]];
const SIZE: (u32, u32) = (1200, 780);

/// Whether the test pattern is in the middle of this, as large as its shape allows.
fn pattern_in(shot: &Shot, area: &Found) -> bool {
    let width = area.width.min(area.height * 16. / 9.);
    let height = width * 9. / 16.;
    let (left, top) = (area.left + (area.width - width) / 2., area.top + (area.height - height) / 2.);
    let pattern = Found { left, top, width, height, ..Default::default() };
    BARS.iter().enumerate().all(|(n, colour)| alike(shot.at(&pattern, (n as f64 + 0.5) / 8., 0.75), *colour))
}

fn main_window(desk: &Desk) -> HWND {
    desk.window("Earlybird")
}

/// Whether the stream is on the stage, by what Windows shows.
fn on_stage(desk: &Desk, name: &str) -> bool {
    let Some(stage) = desk.part("stage") else { return false };
    pattern_in(&desk.photo(main_window(desk), name), &stage)
}

/// Whether what is behind the stream shows at this corner of it, by its side and its end.
fn is_round(desk: &Desk, across: f64, down: f64, name: &str) -> bool {
    let (shot, stage) = (desk.photo(main_window(desk), name), desk.part("stage").unwrap());
    let inwards = |part: f64, all: f64, by: f64| if part > 0.5 { 1. - by / all } else { by / all };
    let at = |by| shot.at(&stage, inwards(across, stage.width, by), inwards(down, stage.height, by));
    // The test pattern leaves black bars there, so a square corner is as black as what is further in.
    !alike(at(2.), at(20.))
}

/// Moves the pointer about on the stage, which brings its controls up. The real one may rest anywhere on it, and does not
/// move by being told to go where it is.
fn point_at_stage(desk: &Desk) {
    let stage = desk.part("stage").unwrap();
    for part in [0.4, 0.45] {
        desk.tell(&format!("move {} {}", stage.left + stage.width * part, stage.top + stage.height * part));
    }
}

/// The windows with the stream alone.
fn outside(desk: &Desk) -> Vec<HWND> {
    desk.windows_called(|title| title.starts_with("Ada's screen"))
}

fn place(window: HWND) -> RECT {
    let mut place = RECT::default();
    // SAFETY: a plain call that fills in what it is given.
    unsafe { GetWindowRect(window, &mut place) }.unwrap();
    place
}

fn fills_the_screen(window: HWND) -> bool {
    let mut about = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: as above.
    let known = unsafe { GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut about) };
    known.as_bool() && place(window) == about.rcMonitor
}

/// Whether there is what the stream was in the place of: everybody in the call in Skies, and the chat in Simple.
fn has_the_rest(desk: &Desk) -> bool {
    desk.part(if desk.in_skies() { "lounge" } else { "chat" }).is_some()
}

/// Ada is live with the test pattern, and Bo is in the call with her.
fn live(name: &str) -> (Desk, Desk) {
    let ada = Desk::open("watching", &format!("{name}-ada"), SIZE, &[]);
    let bo = Desk::open("watching", &format!("{name}-bo"), SIZE, &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);
    for desk in [&ada, &bo] {
        desk.click("Voice channel Lounge");
        until("in the call", || desk.shows("Voice connected: Lounge · Friends"));
    }
    ada.click("Share screen (Ctrl+Shift+S)");
    until("she can choose", || ada.shows("Test pattern"));
    for label in ["Test pattern", "720p", "60 fps", "Go live"] {
        ada.click(label);
    }
    until("Bo can watch", || bo.shows("Watch Ada's screen"));
    (ada, bo)
}

#[test]
#[ignore = "opens two copies of the app on the desktop, one of which fills the screen for a moment"]
fn a_screen_is_watched_where_the_chat_is() {
    let (ada, mut bo) = live("stage");
    let window = main_window(&bo);
    bo.click("Watch Ada's screen");
    until("the stream is in the app", || on_stage(&bo, "watching"));
    assert!(outside(&bo).is_empty());
    let stage = bo.part("stage").unwrap();
    let (width, height) = bo.shape();
    assert!(bo.part("chat").is_none(), "the chat is still there");
    if bo.in_skies() {
        assert!(
            stage.left + stage.width >= width - 20. && stage.top + stage.height < height - 90.,
            "no room for the call"
        );
        // In a window as wide as this one, the chat can be beside it.
        bo.click("Show the chat beside it");
        until("the chat is beside it", || bo.part("chat").is_some());
        until("the stream makes room", || on_stage(&bo, "beside-chat"));
        let (chat, stage) = (bo.part("chat").unwrap(), bo.part("stage").unwrap());
        assert!(chat.left >= stage.left + stage.width, "they are on each other");
        // At the bottom, as a notice may lie over the top.
        assert!([0., 1.].iter().all(|side| is_round(&bo, *side, 1., "corners")), "both sides are round");
    } else {
        assert!(stage.left + stage.width >= width && stage.top + stage.height >= height, "there is room left");
    }
    // Something is said meanwhile.
    ada.click("Channel general");
    ada.write("look at this");
    ada.key("enter");
    if bo.in_skies() {
        // There is little room for the chat, so what is said has to wrap.
        let long = "this goes on for longer than fits on one line beside a stream";
        ada.write(long);
        ada.key("enter");
        let label = format!("Ada: {long}");
        until("it arrives", || bo.shows(&label));
        pause(400);
        let (said, shot) = (bo.called(&label).unwrap(), bo.picture("beside"));
        // The room to the right of a message has nothing in it: it looks the same beside the words and below them.
        let [beside, below] = [0.5, 0.99].map(|down| shot.at(&said, 0.985, down));
        assert!(alike(beside, below), "the message runs off the edge: {beside:?} is not {below:?}");
    }

    println!("the controls");
    point_at_stage(&bo);
    until("the pointer brings them up", || bo.shows("Full screen (F11)"));
    until("they say how it arrives", || bo.part("stream-numbers").is_some_and(|n| n.label.starts_with("720p · ")));
    bo.photo(window, "controls");
    bo.click("Mute Ada's screen for you");
    until("it is silent", || bo.part("stage-volume").is_some_and(|volume| volume.label == "0%"));
    bo.click("Unmute Ada's screen for you");
    until("it is as it was", || bo.part("stage-volume").is_some_and(|volume| volume.label == "100%"));
    point_at_stage(&bo);
    until("they go once the pointer rests", || !bo.shows("Full screen (F11)"));

    println!("a stream of his own");
    bo.click("Share screen (Ctrl+Shift+S)");
    until("he can choose", || bo.shows("Test pattern"));
    bo.click("Test pattern");
    bo.click("Go live");
    until("the preview of it is above the one he watches", || {
        let Some(own) = bo.part("own-picture") else { return false };
        pattern_in(&bo.photo(window, "own"), &own)
    });
    bo.key("f11");
    until("it makes way for full screen", || fills_the_screen(window) && bo.part("own-stream").is_none());
    bo.key("escape");
    until("and returns", || bo.part("own-picture").is_some());
    bo.key("ctrl-shift-s");
    until("it goes with his stream", || bo.part("own-stream").is_none() && on_stage(&bo, "own-over"));

    println!("full screen");
    let before = place(window);
    bo.key("f11");
    until("it fills the screen", || fills_the_screen(window) && on_stage(&bo, "full"));
    assert!(!bo.shows("Voice connected: Lounge · Friends"), "there is something beside it");
    let (all, shape) = (bo.part("stage").unwrap(), bo.shape());
    assert_eq!((all.left, all.top, all.width, all.height), (0., 0., shape.0, shape.1));
    bo.key("escape");
    until("Escape leaves it", || place(window) == before && on_stage(&bo, "after-escape"));
    bo.tell("click id:stage count=2");
    until("a double-click fills it too", || fills_the_screen(window));
    point_at_stage(&bo);
    until("it can be left with the pointer", || bo.shows("Leave full screen (Esc)"));
    bo.photo(window, "full-controls");
    bo.click("Leave full screen (Esc)");
    until("it is left", || place(window) == before && on_stage(&bo, "after-button"));
    // Of a double-click on the button, the second one hits the picture that has taken its place. For that, the button
    // has to be where the full screen is too, which is small without a monitor that is on.
    bo.resize((1000, 700));
    let smaller = place(window);
    bo.tell("click id:stage");
    point_at_stage(&bo);
    until("the button is back", || bo.shows("Full screen (F11)"));
    let button = bo.part("stage-full").unwrap();
    let press = format!("click {} {}", button.left + button.width / 2., button.top + button.height / 2.);
    bo.tell(&press);
    pause(200);
    assert_eq!(bo.tell(&press)["clicks"], 2);
    pause(500);
    assert!(fills_the_screen(window), "the second click undid the first");
    bo.key("escape");
    until("it is left again", || place(window) == smaller && on_stage(&bo, "after-two"));
    bo.resize(SIZE);
    until("it is as large as before", || place(window) == before);

    println!("a dialog is above the stream");
    bo.key("f11");
    until("it is full once more", || fills_the_screen(window) && on_stage(&bo, "full-again"));
    bo.key("ctrl-k");
    until("it opens, and darkens the stream", || {
        let Some(place) = bo.select("label:\"general on Friends\"").pop() else { return false };
        let shot = bo.photo(window, "dialog");
        let [red, green, blue] = shot.at(&place, 0.6, 0.5);
        let grey = red.abs_diff(green) < 40 && green.abs_diff(blue) < 40;
        grey && !pattern_in(&shot, &bo.part("stage").unwrap())
    });
    bo.key("escape");
    until("Escape closes only the dialog", || on_stage(&bo, "no-dialog") && fills_the_screen(window));
    bo.key("ctrl-k");
    until("it opens again", || bo.shows("general on Friends"));
    bo.write("general");
    pause(300);
    bo.key("enter");
    until("the chat is back", || bo.part("chat").is_some() && place(window) == before);
    let shot = bo.photo(window, "chat");
    assert!(!pattern_in(&shot, &stage) && !pattern_in(&shot, &shot.whole()), "the stream covers the chat");
    until("what was said can be read", || bo.shows("Ada: look at this"));
    assert!(bo.shows("Watching Ada's screen"), "the stream can no longer be heard");

    println!("and back");
    // The dialog takes a moment to fade, and until then a click only closes it.
    pause(500);
    bo.click("Show the screen you watch");
    until("the button brings it back", || on_stage(&bo, "shown"));
    bo.click("Channel general");
    until("the channel is open again", || bo.part("chat").is_some());
    bo.click("Voice channel Lounge");
    until("so does the voice channel", || on_stage(&bo, "voice-channel"));
    bo.resize((900, 560));
    until("it fits a small window", || on_stage(&bo, "small"));
    if bo.in_skies() {
        // The chat makes way for it now.
        assert!(bo.part("chat").is_none());
        let corners = [(0., 0.), (1., 0.), (0., 1.), (1., 1.)];
        until("it is round everywhere", || corners.iter().all(|(x, y)| is_round(&bo, *x, *y, "small-corners")));
    }
    point_at_stage(&bo);
    until("with its controls", || bo.shows("Full screen (F11)"));
    bo.photo(window, "small-controls");
    bo.resize(SIZE);
    until("and the usual one", || on_stage(&bo, "usual"));

    println!("the end");
    bo.key("f11");
    until("it is full at the end", || fills_the_screen(window));
    ada.key("ctrl-shift-s");
    until("the window is as it was", || place(window) == before && has_the_rest(&bo));
    assert!(!bo.shows("Watching Ada's screen"));
    bo.photo(window, "over");
}

#[test]
#[ignore = "opens two copies of the app on the desktop, and one more window"]
fn a_screen_can_be_watched_in_a_window_of_its_own() {
    let (ada, bo) = live("outside");
    let window = main_window(&bo);
    bo.click("Watch Ada's screen");
    until("the stream is in the app", || on_stage(&bo, "watching"));
    bo.key("f11");
    until("it is full", || fills_the_screen(window));
    point_at_stage(&bo);
    until("the controls are there", || bo.shows("Open in its own window (Ctrl+Shift+O)"));
    bo.click("Open in its own window (Ctrl+Shift+O)");
    until("the rest is back", || has_the_rest(&bo) && !fills_the_screen(window));
    until("the stream has a window", || {
        outside(&bo).first().is_some_and(|window| {
            let shot = bo.photo(*window, "outside");
            pattern_in(&shot, &shot.whole())
        })
    });
    assert!(bo.shows("Watching Ada's screen"));
    // SAFETY: a plain call on a window of our own.
    unsafe { PostMessageW(Some(outside(&bo)[0]), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
    until("closing that brings it back", || on_stage(&bo, "back") && outside(&bo).is_empty());

    // A large window is still large after full screen.
    // SAFETY: as above.
    unsafe {
        let _ = ShowWindow(window, SW_MAXIMIZE);
    }
    until("the window is large", || on_stage(&bo, "large"));
    let large = place(window);
    bo.key("f11");
    until("it is full once more", || fills_the_screen(window) && on_stage(&bo, "large-full"));
    bo.key("escape");
    until("it is large again", || place(window) == large && on_stage(&bo, "large-again"));
    // SAFETY: as above.
    assert!(unsafe { IsZoomed(window) }.as_bool());

    bo.key("ctrl-shift-o");
    until("the keys work too", || has_the_rest(&bo) && outside(&bo).len() == 1);
    bo.click("Show the screen you watch");
    until("so does the button", || on_stage(&bo, "button") && outside(&bo).is_empty());
    bo.key("ctrl-shift-o");
    until("it is outside", || outside(&bo).len() == 1);
    bo.click("Leave voice");
    until("it goes with the call", || outside(&bo).is_empty() && bo.part("chat").is_some());
    drop(ada);
}
