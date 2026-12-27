//! Takes the pictures shown in the README, from three copies of the app on this computer. What they say is made up. Run
//! it when the look has changed, look at the pictures, then copy them with `scripts/pictures.ps1`.
//!
//! `cargo test -p earlybird --features driver --test pictures -- --ignored --nocapture`

mod desk;

use std::sync::LazyLock;
use std::thread::JoinHandle;
use std::time::Instant;

use desk::{Desk, pause, until};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, BeginPaint, DIB_RGB_COLORS, EndPaint, HDC, InvalidateRect, PAINTSTRUCT, SRCCOPY,
    StretchDIBits,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, GetSystemMetrics, MSG, PostMessageW,
    PostQuitMessage, RegisterClassW, SM_CXSCREEN, SW_SHOWNOACTIVATE, SetTimer, ShowWindow, WM_CLOSE, WM_DESTROY,
    WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE, WS_POPUP,
};
use windows::core::w;

const SIZE: (u32, u32) = (1280, 800);

/// How large the made-up film is. Without a monitor that is on, the screen is small, and what lies outside it is black.
static FILM: LazyLock<(i32, i32)> = LazyLock::new(|| {
    // SAFETY: a plain call.
    if unsafe { GetSystemMetrics(SM_CXSCREEN) } < 1400 { (960, 540) } else { (1280, 720) }
});
/// How far its waves go to either side.
const WAVES: i32 = 12;

/// One picture of a film: the sun behind hills, over water. Blue, green, red and nothing, from the bottom up. There is
/// more of it on both sides, for the waves.
fn scene() -> Vec<u8> {
    let (width, height) = (FILM.0 as f32, FILM.1 as f32);
    let mix = |a: [f32; 3], b: [f32; 3], part: f32| [0, 1, 2].map(|n| a[n] + (b[n] - a[n]) * part.clamp(0., 1.));
    let (high, low, sun) = ([38., 30., 74.], [255., 158., 94.], [255., 232., 178.]);
    let shore = height * 0.68;
    let mut pixels = Vec::with_capacity(((FILM.0 + 2 * WAVES) * FILM.1 * 4) as usize);
    for y in (0..FILM.1).rev().map(|y| y as f32) {
        for x in (-WAVES..FILM.0 + WAVES).map(|x| x as f32) {
            // The water shows what is above it, darker and in waves.
            let water = y > shore;
            let deep = (y - shore) / (height - shore);
            let wave = if water { (y * 0.9).sin() * 9. * deep + (y * 0.23 + x * 0.01).sin() * 5. } else { 0. };
            let (x, up) = (x + wave, if water { shore - (y - shore) * 1.6 } else { y });
            let sky = mix(high, low, (up / shore).powf(1.4));
            let away = ((x - width * 0.6).powi(2) + (up - height * 0.44).powi(2)).sqrt();
            let mut colour = mix(sky, sun, (1. - (away - 74.) / 260.).clamp(0., 1.).powi(3) * 0.7);
            if away < 74. {
                colour = sun;
            }
            let ridges = [
                (0.55, 60., 0.0043, 0.6, [150., 84., 112.]),
                (0.61, 44., 0.0071, 2.1, [98., 54., 96.]),
                (0.66, 30., 0.0113, 4., [48., 30., 66.]),
            ];
            for (top, tall, often, from, ridge) in ridges {
                let line = height * top - tall * ((x * often + from).sin() + 0.35 * (x * often * 2.7 + from).sin());
                if up > line {
                    colour = ridge;
                }
            }
            if water {
                colour = mix(colour, [30., 24., 62.], 0.35 + 0.4 * deep);
            }
            pixels.extend([colour[2] as u8, colour[1] as u8, colour[0] as u8, 0]);
        }
    }
    pixels
}

/// Draws it, with the water in strips that go to and fro, so that something moves.
fn draw_scene(context: HDC) {
    static SCENE: LazyLock<Vec<u8>> = LazyLock::new(scene);
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: FILM.0 + 2 * WAVES,
        biHeight: FILM.1,
        biPlanes: 1,
        biBitCount: 32,
        ..Default::default()
    };
    let about = BITMAPINFO { bmiHeader: header, ..Default::default() };
    let shore = FILM.1 * 68 / 100;
    let strips = std::iter::once((0, shore)).chain((shore..FILM.1).step_by(6).map(|top| (top, 6.min(FILM.1 - top))));
    for (top, high) in strips {
        let deep = (top - shore).max(0) as f32 / (FILM.1 - shore) as f32;
        let aside = (START.elapsed().as_secs_f32() * 2. + top as f32 * 0.12).sin() * deep * WAVES as f32;
        let (from, wide) = (WAVES + aside as i32, FILM.0);
        // Its rows are counted from the bottom.
        let row = FILM.1 - top - high;
        let picture = Some(SCENE.as_ptr().cast());
        // SAFETY: the picture is as large as its header says, and the strip lies within it.
        unsafe {
            StretchDIBits(context, 0, top, wide, high, from, row, wide, high, picture, &about, DIB_RGB_COLORS, SRCCOPY)
        };
    }
}

unsafe extern "system" fn draw_film(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: plain calls for a window of this test's own, with a picture as large as they are told.
    unsafe {
        match message {
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let context = BeginPaint(window, &mut paint);
                draw_scene(context);
                let _ = EndPaint(window, &paint);
            }
            WM_TIMER => {
                let _ = InvalidateRect(Some(window), None, false);
            }
            WM_CLOSE => {
                let _ = DestroyWindow(window);
            }
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(window, message, w, l),
        }
    }
    LRESULT(0)
}

/// A window with the film in it, for Ada to share. Nothing else on this desktop is looked at.
struct Film {
    window: isize,
    thread: Option<JoinHandle<()>>,
}

impl Film {
    fn open() -> Self {
        let (send, receive) = std::sync::mpsc::channel();
        // SAFETY: plain calls. The window belongs to this thread, which stays until it is closed.
        let thread = std::thread::spawn(move || unsafe {
            let class = w!("EarlybirdFilmTestWindow");
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(draw_film), lpszClassName: class, ..Default::default() });
            let (name, (width, height)) = (w!("Film night"), *FILM);
            let window =
                CreateWindowExW(WS_EX_NOACTIVATE, class, name, WS_POPUP, 40, 40, width, height, None, None, None, None)
                    .unwrap();
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            SetTimer(Some(window), 1, 10, None);
            send.send(window.0 as isize).unwrap();
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).as_bool() {
                DispatchMessageW(&message);
            }
        });
        Self { window: receive.recv().unwrap(), thread: Some(thread) }
    }
}

impl Drop for Film {
    fn drop(&mut self) {
        // SAFETY: a message without pointers.
        let _ = unsafe { PostMessageW(Some(HWND(self.window as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Skies, by night: the same pictures whatever this computer is set to.
fn skies() -> Vec<(&'static str, String)> {
    vec![("EARLYBIRD_DESIGN", "skies".into())]
}

/// Has someone say something, and waits until everyone has it.
fn say(who: &Desk, name: &str, text: &str, everyone: &[&Desk]) {
    who.write(text);
    who.key("enter");
    for desk in everyone {
        until("it arrives", || desk.shows(&format!("{name}: {text}")));
    }
    pause(150);
}

/// Has someone react to a message.
fn react(who: &Desk, message: &str, emoji: &str) {
    who.right_click_message(message);
    let reaction = format!("React with {emoji}");
    until("there is a menu", || who.offers(&reaction));
    who.choose(&reaction);
    pause(200);
}

/// Opens a page of the settings.
fn settings(desk: &Desk, page: &str) {
    desk.key("ctrl-,");
    until("the settings are open", || desk.shows(page));
    desk.click(page);
    until("the page is open", || desk.shows(&format!("Settings: {page}")));
    pause(600);
}

/// Makes them another bird.
fn be(desk: &Desk, kind: &str, hat: &str) {
    settings(desk, "Your bird");
    until("there are birds", || desk.shows("Bird: Crow, chosen"));
    let bird = format!("Bird: {kind}");
    if kind != "Crow" {
        desk.click(&bird);
    }
    until("it is one", || desk.shows(&format!("{bird}, chosen")));
    desk.scroll(&format!("{bird}, chosen"), 300);
    pause(400);
    desk.click(&format!("Hat: {hat}"));
    until("it wears it", || desk.shows(&format!("Hat: {hat}, chosen")));
    desk.press("save-bird");
    until("it is saved", || desk.part("save-bird").is_some_and(|save| save.label == "Saved"));
}

#[test]
#[ignore = "opens windows on this desktop"]
fn pictures_for_the_readme() {
    // It takes no room, as nothing is in it.
    let files = tempfile::tempdir().unwrap();
    let film = files.path().join("Film night.mkv");
    std::fs::File::create(&film).unwrap();
    let made = std::process::Command::new("fsutil").args(["sparse", "setflag"]).arg(&film).output().unwrap();
    assert!(made.status.success());
    std::fs::OpenOptions::new().write(true).open(&film).unwrap().set_len(50_400_000_000).unwrap();
    // The numbers beside a stream are of this film, so it moves as one would.
    let playing = Film::open();
    let mut with_film = skies();
    with_film.push(("EARLYBIRD_TEST_WINDOWS", format!("{}:Film night", playing.window)));
    with_film.push(("EARLYBIRD_TEST_SHARE", film.display().to_string()));
    // So that her settings show what one can choose about it.
    with_film.push(("EARLYBIRD_TEST_MAILBOX", files.path().display().to_string()));
    let ada = Desk::open("pictures", "ada", SIZE, &with_film);
    let bo = Desk::open("pictures", "bo", SIZE, &skies());
    let cleo = Desk::open("pictures", "cleo", SIZE, &skies());
    let everyone = [&ada, &bo, &cleo];
    ada.go_by("Ada");
    bo.go_by("Bo");
    cleo.go_by("Cleo");
    for (server, view) in [("Climbing", "Peaks at noon"), ("Family", "Rooftops at dusk")] {
        ada.add("add-create");
        ada.write(server);
        ada.click(view);
        ada.key("enter");
        until("there is a server", || ada.shows("Voice channel Lounge"));
        pause(300);
    }
    ada.meet(&bo);
    let code = ada.invite();
    cleo.add("add-join");
    pause(300);
    cleo.write(&code);
    cleo.key("enter");
    until("everyone is here", || everyone.iter().all(|d| d.shows("Member Ada") && d.shows("Member Cleo")));

    for channel in ["film-club", "recipes"] {
        ada.click("Add a channel");
        pause(400);
        ada.write(channel);
        ada.key("enter");
        until("there is another channel", || ada.shows(&format!("Channel {channel}")));
        pause(400);
    }
    ada.click("Server menu");
    until("there is a menu", || ada.shows("Server settings"));
    pause(300);
    ada.click("Server settings");
    until("there are settings", || ada.shows("Roles"));
    ada.click("Roles");
    until("there are roles", || ada.part("new-role").is_some());
    ada.press("new-role");
    pause(400);
    ada.write("Film crew");
    ada.click("Colour #B86BFF");
    ada.click("Fades into #1ABC9C");
    ada.click("Look after channels");
    pause(6000);
    ada.picture("role");
    ada.press("save-role");
    until("the role is there", || ada.shows("Role Film crew"));
    ada.click("Name and view");
    pause(800);
    ada.picture("views");
    ada.key("escape");
    pause(300);
    ada.click("Member Bo");
    until("Bo's profile is open", || ada.part("roles").is_some());
    pause(300);
    ada.press("roles");
    until("the role can be given", || ada.shows("Film crew"));
    ada.click("Film crew");
    pause(300);
    ada.key("escape");
    until("Bo stands under it", || ada.shows("FILM CREW — 1"));
    for desk in everyone {
        until("everyone has it", || desk.shows("Channel general"));
        desk.click("Channel general");
    }
    pause(400);
    be(&bo, "Owl", "Beanie");
    be(&cleo, "Cardinal", "Top hat");
    be(&ada, "Crow", "Crown");
    pause(800);
    ada.picture("bird");
    for desk in everyone {
        desk.key("escape");
    }
    pause(400);
    say(&ada, "Ada", "Morning! Who is up for a film on Friday?", &everyone);
    say(&bo, "Bo", "Me. I vote for something with subtitles", &everyone);
    say(&cleo, "Cleo", "In, as long as it is not three hours again", &everyone);
    say(&ada, "Ada", "Ninety minutes, promise. I will share my screen in Lounge at eight", &everyone);
    say(&cleo, "Cleo", "@Ada perfect. I am bringing popcorn 🍿", &everyone);
    ada.tell("move id:chat");
    ada.key("f9");
    pause(500);
    ada.picture("files");
    ada.key("f10");
    until("Ada is asked", || ada.part("share").is_some());
    pause(300);
    ada.key("enter");
    until("Ada shares it", || !ada.select("role:article").is_empty());
    react(&bo, "Ada: Morning! Who is up for a film on Friday?", "👍");
    react(&cleo, "Ada: Morning! Who is up for a film on Friday?", "👍");
    react(&ada, "Cleo: @Ada perfect. I am bringing popcorn 🍿", "❤️");
    // Until what was said on the way here has faded. The pointer is out of the way.
    ada.tell("move 400 20");
    pause(6000);
    ada.picture("chat");

    // In private, beside the server.
    bo.click("Member Ada");
    until("Ada's profile is open", || bo.part("message").is_some());
    pause(300);
    bo.press("message");
    until("Bo can write to Ada", || bo.shows("Private with Ada"));
    pause(500);
    bo.write("Cleo's birthday is on Friday too. Cake?");
    bo.key("enter");
    pause(1000);
    ada.press("private");
    until("Bo is listed", || ada.shows("Private with Bo"));
    // Until the notice about it has faded.
    pause(6000);
    ada.click("Private with Bo");
    until("Ada reads it", || ada.shows("Bo: Cleo's birthday is on Friday too. Cake?"));
    pause(500);
    ada.write("Chocolate. Not a word to Cleo 🤫");
    ada.key("enter");
    // Only somebody who looks at it reads it, and this PC may be in use.
    bo.in_front();
    until("Bo has read that", || ada.select("id:seen").iter().any(|seen| seen.label.starts_with("Seen today")));
    ada.tell("move 400 20");
    pause(1000);
    ada.picture("private");
    for desk in [&ada, &bo] {
        desk.press("close-aside");
    }
    pause(600);

    // Two pages of the settings, before there is a call at the bottom of the window.
    settings(&ada, "While you are away");
    // Test copies start without it.
    ada.press("keep-running");
    pause(400);
    ada.picture("away");
    ada.press("keep-running");
    ada.key("escape");
    pause(300);
    settings(&ada, "Key binds");
    ada.picture("keys");
    ada.key("escape");
    pause(300);
    settings(&ada, "Ease of use");
    ada.picture("ease");
    ada.key("escape");
    pause(300);
    settings(&ada, "Voice and screen");
    ada.click("Test my sound");
    until("the voice comes through", || ada.shows("Friends hear this."));
    pause(600);
    ada.picture("sound");
    ada.click("Stop the test");
    ada.key("escape");
    pause(300);

    let calling = "Voice connected: Lounge · Friends";
    for desk in [&bo, &cleo] {
        desk.click("Voice channel Lounge");
        until("in the call", || desk.shows(calling));
    }
    ada.click("Server menu");
    pause(700);
    ada.picture("menu");
    ada.key("escape");
    pause(300);
    ada.go_home();
    pause(1000);
    ada.picture("home");
    ada.click("Join Lounge");
    until("in the call", || ada.shows(calling));
    ada.go_to("Friends");
    ada.click("Voice channel Lounge");
    until("she is on the page of the call", || ada.part("lounge").is_some());
    ada.tell("move 400 20");
    pause(1500);
    ada.picture("lounge");
    ada.right_click("Voice channel Lounge");
    pause(600);
    ada.picture("right-click");
    ada.key("escape");
    pause(300);
    ada.press("share");
    until("the film can be chosen", || ada.shows("Film night"));
    ada.click("Film night");
    until("there is a preview", || ada.part("preview").is_some());
    pause(900);
    ada.picture("go-live");
    ada.click("Go live");
    bo.click("Watch Ada's screen");
    cleo.click("Watch Ada's screen");
    until("both watch", || ada.shows("Sharing Film night, 2 watching"));
    // It would cover what the pictures are about.
    ada.click("Minimize the preview");
    until("it is away", || ada.part("own-stream").is_none());
    ada.tell("move 400 20");
    pause(2500);
    ada.click("Channel general");
    ada.tell("move 400 20");
    ada.press("light");
    pause(1500);
    ada.picture("day");
    ada.press("light");
    // As Windows shows it, because the graphics card draws the stream into the window by itself. The pointer is
    // elsewhere, so nothing is over the film.
    bo.tell("move 400 20");
    pause(4000);
    bo.photo(bo.window("Earlybird"), "watching");

    // The other design, with the same server open.
    ada.click("Stop sharing (Ctrl+Shift+S)");
    ada.key("ctrl-,");
    until("the settings are open", || ada.shows("Look"));
    ada.click("Look");
    ada.click("Simple");
    until("it looks simple", || ada.shows("Simple, in use"));
    ada.key("escape");
    pause(6000);
    ada.picture("simple");
}
