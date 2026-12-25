//! Going on without a window: closing it, what is said meanwhile, and coming back. The icon by the clock and Windows'
//! notifications are left out: a copy under test writes to its log what it would have shown.

mod desk;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use desk::{Desk, pause, until};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, TH32CS_SNAPMODULE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetWindowThreadProcessId, PostMessageW, WM_APP, WM_CLOSE, WM_COMMAND,
};
use windows::core::w;

const SIZE: (u32, u32) = (1100, 760);
/// What can be chosen from the icon.
const QUIT: usize = 2;

/// As the cross in the corner does.
fn close(desk: &Desk) {
    unsafe { PostMessageW(Some(desk.window("Earlybird")), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
}

/// Whether someone is listed in a call. They start and stop speaking all the time.
fn lists(desk: &Desk, label: &str) -> bool {
    desk.shows(label) || desk.shows(&format!("{label}, speaking"))
}

fn is_hidden(desk: &Desk) -> bool {
    desk.windows_called(|called| called == "Earlybird").is_empty()
}

/// Says something to what is behind the icon of this copy, and of no other.
fn by_the_clock(desk: &Desk, message: u32, word: usize) {
    let there = behind_the_icon(desk.process_id());
    unsafe { PostMessageW(Some(there.unwrap()), message, WPARAM(word), LPARAM(0)) }.unwrap();
}

fn behind_the_icon(process: u32) -> Option<HWND> {
    let mut found: Option<HWND> = None;
    loop {
        found = Some(unsafe { FindWindowExW(None, found, w!("EarlybirdBackground"), None) }.ok()?);
        let mut owner = 0;
        unsafe { GetWindowThreadProcessId(found?, Some(&mut owner)) };
        if owner == process {
            return found;
        }
    }
}

/// Clicks the newest notification.
fn click_notice(desk: &Desk) {
    by_the_clock(desk, WM_APP + 3, 0);
}

/// Starts the program once more, with what `desk` keeps.
fn start_again(data: &Path, word: Option<&str>) -> std::process::Child {
    let mut again = Command::new(env!("CARGO_BIN_EXE_earlybird"));
    again.env("EARLYBIRD_DATA_DIR", data).env("EARLYBIRD_LOCAL_ONLY", "1").args(word).spawn().unwrap()
}

fn keep_running(desk: &Desk) {
    desk.key("ctrl-,");
    until("there are settings", || desk.shows("While you are away"));
    desk.click("While you are away");
    until("it can be chosen", || desk.shows("Keep running when the window is closed"));
    pause(300);
    desk.picture("settings");
    desk.press("keep-running");
    until("there is a crow by the clock", || desk.said("tray: Earlybird"));
    desk.key("escape");
}

#[test]
#[ignore = "opens windows on this desktop"]
fn it_goes_on_without_a_window() {
    let bo = Desk::open("background", "bo", SIZE, &[]);
    bo.go_by("Bo");
    let ada = Desk::open("background", "ada", SIZE, &[]);
    ada.go_by("Ada");
    ada.meet(&bo);
    keep_running(&ada);

    close(&ada);
    until("the window has gone", || is_hidden(&ada));
    assert!(!ada.ended());

    // Bo writes. Nobody has read it, and nothing is drawn.
    pause(500);
    let drawn = ada.drawn().len();
    bo.go_to("Friends");
    bo.click("Message #general");
    bo.write("are you there?");
    bo.key("enter");
    until("Ada is told", || ada.said("notice: Bo in #general, Friends | are you there?"));
    until("the crow shows it", || ada.said("tray: Earlybird: 1 new"));
    pause(500);
    assert_eq!(ada.drawn().len(), drawn, "it draws what nobody sees");

    // Bo calls.
    bo.click("Voice channel Lounge");
    until("Ada hears of the call", || ada.said("notice: Bo is in Lounge | There is a call on Friends."));
    bo.click("Channel general");

    // A click on it leads there.
    click_notice(&ada);
    until("the window is back", || !is_hidden(&ada));
    until("with what was said", || ada.shows("Bo: are you there?"));

    // In a call, closing ends it.
    ada.click("Voice channel Lounge");
    until("they talk", || lists(&bo, "Ada in voice"));
    close(&ada);
    until("it is only hidden", || is_hidden(&ada));
    until("Ada has left the call", || !lists(&bo, "Ada in voice"));
    ada_comes_back(&ada);

    // It ends a test of the microphone too.
    ada.key("ctrl-,");
    until("there are settings", || ada.shows("Voice and screen"));
    ada.click("Voice and screen");
    until("the sound can be tested", || ada.shows("Test my sound"));
    pause(300);
    ada.click("Test my sound");
    until("the test runs", || ada.shows("Stop the test"));
    close(&ada);
    until("it is hidden with the test", || is_hidden(&ada));
    ada_comes_back(&ada);
    until("the test is over", || ada.shows("Test my sound"));

    // Quitting ends it, and Bo hears that at once.
    close(&ada);
    until("it is hidden again", || is_hidden(&ada));
    by_the_clock(&ada, WM_COMMAND, QUIT);
    until("the program ends", || ada.ended());
    let start = Instant::now();
    until("Bo sees her leave", || bo.sees_away("Ada", "Bo"));
    assert!(start.elapsed() < Duration::from_secs(2), "she left without a word");
}

/// The files that a program has loaded.
fn loaded(process: u32) -> Vec<PathBuf> {
    let mut one = MODULEENTRY32W { dwSize: size_of::<MODULEENTRY32W>() as u32, ..Default::default() };
    let mut all = Vec::new();
    unsafe {
        // Refused while it is loading more.
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, process) else { return all };
        let mut more = Module32FirstW(list, &mut one);
        while more.is_ok() {
            let end = one.szExePath.iter().position(|c| *c == 0).unwrap_or(one.szExePath.len());
            all.push(String::from_utf16_lossy(&one.szExePath[..end]).into());
            more = Module32NextW(list, &mut one);
        }
        CloseHandle(list).unwrap();
    }
    all
}

/// Friends send files, and they end up in the folder that people start the program from. Were one of them called like a
/// part of Windows, it must not run with us.
#[test]
#[ignore = "opens windows on this desktop"]
fn nothing_beside_it_is_loaded() {
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("earlybird.exe");
    std::fs::copy(env!("CARGO_BIN_EXE_earlybird"), &program).unwrap();
    // Windows' own, and so harmless, but in the wrong place.
    let windows = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
    let mut planted = 0;
    for name in "winmm dxgi d3d11 mfplat mfreadwrite userenv dwmapi iphlpapi dwrite d2d1 dcomp uxtheme bcrypt mmdevapi \
                 uiautomationcore icuuc version cryptbase cryptsp profapi propsys wintypes umpdc windowscodecs \
                 coremessaging textinputframework secur32 sspicli mswsock dnsapi powrprof dbghelp wtsapi32 avrt"
        .split_whitespace()
    {
        planted += u32::from(
            std::fs::copy(windows.join(format!("{name}.dll")), dir.path().join(format!("{name}.dll"))).is_ok(),
        );
    }
    assert!(planted > 25, "only {planted} files to be fooled by");
    let mut started = Command::new(&program);
    started.env("EARLYBIRD_DATA_DIR", dir.path().join("data")).env("EARLYBIRD_LOCAL_ONLY", "1").current_dir(dir.path());
    let mut started = started.arg("--hidden").spawn().unwrap();
    let is_up = || behind_the_icon(started.id()).is_some();
    until("it is up", is_up);
    pause(2000);
    let all = loaded(started.id());
    started.kill().unwrap();
    started.wait().unwrap();
    assert!(all.len() > 50, "only {} files seen", all.len());
    let beside: Vec<_> = all
        .iter()
        .filter(|path| path.extension().is_some_and(|end| end.eq_ignore_ascii_case("dll")))
        .filter(|path| {
            !path.starts_with(windows.parent().unwrap())
                && path.parent().is_some_and(|at| at.ends_with(dir.path().file_name().unwrap()))
        })
        .collect();
    assert!(beside.is_empty(), "{beside:?}");
}

/// What the card of the only file in the chat says about it.
fn card(desk: &Desk) -> String {
    desk.select("role:article")
        .into_iter()
        .map(|card| card.label)
        .find(|label| label.starts_with("trip.bin: "))
        .unwrap_or_default()
}

#[test]
#[ignore = "opens windows on this desktop"]
fn quitting_asks_while_a_file_is_on_its_way() {
    let files = tempfile::tempdir().unwrap();
    let (trip, mailbox) = (files.path().join("trip.bin"), files.path().join("mailbox"));
    std::fs::create_dir(&mailbox).unwrap();
    std::fs::write(&trip, vec![7; 20_000_000]).unwrap();
    // The mailbox takes the first piece, and then the connection breaks.
    std::fs::write(mailbox.join("few"), "1").unwrap();
    let settings = [
        ("EARLYBIRD_TEST_MAILBOX", mailbox.display().to_string()),
        ("EARLYBIRD_TEST_SHARE", trip.display().to_string()),
    ];
    let ada = Desk::open("background", "ada-sends", SIZE, &settings);
    let bo = Desk::open("background", "bo-leaves", SIZE, &settings);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);
    keep_running(&ada);
    ada.go_to("Friends");
    ada.click("Channel general");
    bo.close();
    ada.tell("move id:chat");
    ada.key("f9");
    ada.key("f10");
    until("she is asked", || ada.part("share").is_some());
    pause(300);
    ada.key("enter");
    until("it is on its way", || card(&ada).contains("leaving it for Bo"));
    close(&ada);
    until("the window has gone", || is_hidden(&ada));

    by_the_clock(&ada, WM_COMMAND, QUIT);
    until("the window is back, and asks", || !is_hidden(&ada) && ada.part("ok").is_some());
    pause(300);
    ada.picture("on-its-way");
    ada.press("cancel");
    pause(500);
    assert!(!ada.ended());

    // Now the rest gets there, and nothing is in the way.
    std::fs::remove_file(mailbox.join("few")).unwrap();
    until_long("it is in the mailbox", || card(&ada).contains("You can close Earlybird"));
    by_the_clock(&ada, WM_COMMAND, QUIT);
    until("the program ends", || ada.ended());
}

/// As `until`, for what is tried again only now and then.
fn until_long(what: &str, mut happened: impl FnMut() -> bool) {
    let start = Instant::now();
    while !happened() {
        assert!(start.elapsed() < Duration::from_secs(60), "never happened: {what}");
        pause(100);
    }
    println!("ok   {what}");
}

fn ada_comes_back(ada: &Desk) {
    by_the_clock(ada, WM_APP, 0);
    until("it comes forward", || !is_hidden(ada));
}

#[test]
#[ignore = "opens windows on this desktop"]
fn a_second_start_brings_the_first_forward() {
    let ada = Desk::open("background", "cy", SIZE, &[]);
    ada.go_by("Cy");
    keep_running(&ada);
    close(&ada);
    until("the window has gone", || is_hidden(&ada));

    // Windows starting it changes nothing.
    assert!(start_again(ada.data(), Some("--hidden")).wait().unwrap().success());
    pause(500);
    assert!(is_hidden(&ada));
    assert!(start_again(ada.data(), None).wait().unwrap().success());
    until("the first comes forward", || !is_hidden(&ada));

    // Started by Windows, there is no window until it is asked for.
    by_the_clock(&ada, WM_COMMAND, QUIT);
    until("it ends", || ada.ended());
    let mut ada = Desk::open_hidden(ada.close(), "background", "cy-hidden", SIZE);
    until("there is a crow", || ada.said("tray: Earlybird"));
    pause(1500);
    assert!(is_hidden(&ada));
    ada_comes_back(&ada);
    until("Cy is still Cy", || ada.shows("Create a server"));
    ada.picture("from-hidden");

    // Someone who quits and starts it again at once gets a new one, however far the old one is.
    for wait in [0, 20, 100] {
        by_the_clock(&ada, WM_COMMAND, QUIT);
        pause(wait);
        let mut next = start_again(ada.data(), None);
        until("the old one ends", || ada.ended());
        until("there is a new one", || behind_the_icon(next.id()).is_some());
        pause(300);
        assert!(next.try_wait().unwrap().is_none(), "it did not stay");
        next.kill().unwrap();
        next.wait().unwrap();
        ada = Desk::open_with(ada.close(), "background", "cy-hidden", SIZE, &[]);
        until("Cy is there again", || ada.shows("Create a server"));
    }
}

#[test]
#[ignore = "opens windows on this desktop"]
fn the_cross_closes_it_unless_one_chooses_otherwise() {
    let ada = Desk::open("background", "di", SIZE, &[]);
    ada.go_by("Di");
    let choose = |desk: &Desk, way: &str| {
        desk.key("ctrl-,");
        until("the profile is open", || desk.shows("Keep it running in the background"));
        pause(300);
        desk.picture("profile");
        desk.click(way);
        pause(300);
    };
    choose(&ada, "Keep it running in the background");
    until("there is a crow by the clock", || ada.said("tray: Earlybird"));
    close(&ada);
    until("it is only hidden", || is_hidden(&ada));
    ada_comes_back(&ada);
    choose(&ada, "Close Earlybird");
    close(&ada);
    until("it ends", || ada.ended());

    // Started by Windows, it still waits out of sight, with a way in.
    let ada = Desk::open_hidden(ada.close(), "background", "di-hidden", SIZE);
    until("there is a crow", || ada.said("tray: Earlybird"));
    pause(1000);
    assert!(is_hidden(&ada));
    ada_comes_back(&ada);
    until("the crow goes, as closing ends it", || ada.said("tray: nothing"));
    close(&ada);
    until("it ends as well", || ada.ended());

    // Nobody who never chose is left with a program they cannot see.
    let new = Desk::open("background", "new", SIZE, &[("EARLYBIRD_TEST_HELD_BACK", "yes".into())]);
    new.go_by("New");
    close(&new);
    until("it ends at once", || new.ended());
}
