//! What is still there after closing Earlybird: messages, private ones too, what was half written, where one was, and
//! where the window was. Run it with
//!
//! `cargo test -p earlybird --features driver --test memory -- --ignored --nocapture --test-threads=1`

mod desk;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use desk::{Desk, pause, until};
use windows::Win32::Foundation::{LPARAM, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, GetWindowRect, IsZoomed, PostMessageW, SM_CXSCREEN, SW_MAXIMIZE, SWP_NOACTIVATE, SWP_NOZORDER,
    SetWindowPos, ShowWindow, WM_CLOSE,
};

const SIZE: (u32, u32) = (1100, 720);
/// Longer than it takes until something is remembered.
const A_MOMENT: u64 = 1500;

fn say(desk: &Desk, words: &str) {
    desk.write(words);
    desk.key("enter");
    pause(150);
}

#[test]
#[ignore = "opens windows on this desktop"]
fn everything_is_still_there() {
    let ada = Desk::open("memory", "ada", SIZE, &[]);
    let bo = Desk::open("memory", "bo", SIZE, &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);
    ada.key("escape");
    ada.click("Channel general");
    say(&ada, "hello everyone");
    until("Bo reads it", || bo.shows("Ada: hello everyone"));
    say(&bo, "hello Ada");
    until("Ada reads that", || ada.shows("Bo: hello Ada"));
    // Something half written in the channel, and something else in private.
    bo.write("as I was saying");
    ada.click("Member Bo");
    until("Bo's profile opens", || ada.part("message").is_some());
    pause(300);
    ada.press("message");
    until("Ada is where she can write to Bo", || ada.shows("Conversation Bo"));
    say(&ada, "just between us");
    bo.go_home();
    until("Bo is told", || bo.shows("Conversation Ada"));
    bo.click("Conversation Ada");
    until("Bo reads it", || bo.shows("Ada: just between us"));
    assert_eq!(bo.half_written(), "", "what was meant for the channel stays there");
    bo.write("let me think ab");
    pause(A_MOMENT);
    let kept = bo.close();

    say(&ada, "are you there");
    ada.go_to("Friends");
    pause(300);
    ada.click("Channel general");
    pause(300);
    say(&ada, "Bo has gone");

    let bo = Desk::open_with(kept, "memory", "bo-again", SIZE, &[]);
    until("Bo is back in the same conversation", || bo.shows("Ada: just between us"));
    assert_eq!(bo.half_written(), "let me think ab");
    until("what was said meanwhile arrives", || bo.shows("Ada: are you there"));
    bo.picture("private");
    bo.key("ctrl-a");
    say(&bo, "yes");
    until("Ada hears back", || {
        ada.go_home();
        ada.shows("Conversation Bo")
    });
    assert_eq!(bo.half_written(), "");
    bo.go_to("Friends");
    until("so are the messages of the server", || bo.shows("Ada: hello everyone") && bo.shows("Bo: hello Ada"));
    until("and what came meanwhile", || bo.shows("Ada: Bo has gone"));
    assert_eq!(bo.half_written(), "as I was saying");
    bo.picture("server");
    // Sent, it is not half written any more, not even after closing at once.
    bo.key("enter");
    until("it is sent", || bo.shows("Bo: as I was saying"));
    let kept = bo.close();
    let bo = Desk::open_with(kept, "memory", "bo-once-more", SIZE, &[]);
    until("Bo is on the server this time", || bo.shows("Bo: as I was saying"));
    assert_eq!(bo.half_written(), "");
}

#[test]
#[ignore = "opens windows on this desktop"]
fn the_window_is_where_it_was() {
    let place = |desk: &Desk| {
        let mut place = RECT::default();
        // SAFETY: a plain call that fills in what it is given.
        unsafe { GetWindowRect(desk.window("Earlybird"), &mut place) }.unwrap();
        (place.left, place.top, place.right - place.left, place.bottom - place.top)
    };
    let ada = Desk::open("memory", "cy", SIZE, &[]);
    ada.go_by("Cy");
    // SAFETY: plain calls on a window of our own.
    unsafe {
        // Without a monitor that is on, the screen is small, and Windows opens no window that is larger.
        let (wide, high) = if GetSystemMetrics(SM_CXSCREEN) < 1600 { (860, 640) } else { (1400, 910) };
        let (window, flags) = (ada.window("Earlybird"), SWP_NOZORDER | SWP_NOACTIVATE);
        SetWindowPos(window, None, 140, 90, wide, high, flags).unwrap();
    }
    pause(A_MOMENT);
    let before = place(&ada);
    let ada = Desk::open_as_it_was(ada.close(), "memory", "cy-again");
    until("there is a window", || ada.shows("Create a server"));
    assert_eq!(place(&ada), before);
    // SAFETY: as above.
    unsafe {
        let _ = ShowWindow(ada.window("Earlybird"), SW_MAXIMIZE);
    }
    pause(A_MOMENT);
    let ada = Desk::open_as_it_was(ada.close(), "memory", "cy-once-more");
    until("there is a window again", || ada.shows("Create a server"));
    // SAFETY: as above.
    assert!(unsafe { IsZoomed(ada.window("Earlybird")) }.as_bool());
}

/// Keeps the whole PC busy for as long as this is there.
struct Busy(Arc<AtomicBool>);

impl Busy {
    fn start() -> Self {
        let on = Arc::new(AtomicBool::new(true));
        for _ in 0..std::thread::available_parallelism().unwrap().get() + 2 {
            let on = on.clone();
            std::thread::spawn(move || {
                while on.load(Ordering::Relaxed) {
                    std::hint::spin_loop();
                }
            });
        }
        Self(on)
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

/// It once ran on for up to 17 seconds after its window had gone, though not every time. On a busy PC it did so for
/// another reason: threads that only run when nothing else wants to were in no hurry to end.
#[test]
#[ignore = "opens windows on this desktop"]
fn it_ends_soon_after_its_window_closes() {
    let bo = Desk::open("closing", "bo", SIZE, &[]);
    bo.go_by("Bo");
    let mut ada = Desk::open("closing", "ada", SIZE, &[]);
    ada.go_by("Ada");
    ada.meet(&bo);
    assert!(!bo.sees_away("Ada", "Bo"));
    for time in 0..6 {
        pause(A_MOMENT);
        let _busy = (time >= 3).then(Busy::start);
        let start = Instant::now();
        // As the cross in the corner does.
        unsafe { PostMessageW(Some(ada.window("Earlybird")), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
        until("Ada's program ends", || ada.ended());
        println!("     it took {:?}", start.elapsed());
        // Saying goodbye may take two seconds, when a friend cannot be reached.
        assert!(start.elapsed() < Duration::from_millis(2500), "time {time} took {:?}", start.elapsed());
        // Not only once her connection has timed out.
        let start = Instant::now();
        until("Bo sees her leave", || bo.sees_away("Ada", "Bo"));
        println!("     it took {:?}", start.elapsed());
        assert!(start.elapsed() < Duration::from_secs(2), "she left without a word");
        ada = Desk::open_with(ada.close(), "closing", "ada", SIZE, &[]);
        until("Ada is back where she was", || ada.shows("Member Bo"));
    }
}
