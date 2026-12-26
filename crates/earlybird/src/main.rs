// No console window behind the app, in any build. What it writes can still be sent to a file.
#![windows_subsystem = "windows"]

mod about;
mod app;
mod around;
mod automod;
mod birds;
mod card;
mod channels;
mod chat;
mod chimes;
mod codes;
mod design;
mod dialogs;
mod ease;
mod emoji;
mod events;
mod extras;
mod files;
mod format;
mod friends;
mod gallery;
mod golive;
mod guard;
mod home;
mod install;
#[cfg(feature = "driver")]
mod larger;
mod looks;
mod members;
mod memory;
mod menus;
mod mirror;
mod model;
mod mood;
mod notices;
mod order;
mod pages;
mod part;
mod pictures;
mod popout;
mod profile;
mod reading;
mod replies;
mod roles;
mod screen;
mod search;
mod server;
mod settings;
mod shown;
mod sidebar;
mod simple;
mod skies;
mod soundcheck;
mod sounds;
mod stage;
mod status;
mod tagging;
mod tags;
mod talks;
mod theme;
mod tray;
mod update;
mod voice;
mod volume;
mod you;

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use earlybird_net::{Client, Reach};
use gpui_kit::component::TitleBar;
use gpui_kit::component::label::Label;
use gpui_kit::prelude::*;
use gpui_kit::*;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
    THREAD_SET_INFORMATION, TerminateProcess,
};

actions!(
    earlybird,
    [
        QuickSwitch,
        SearchMessages,
        NextChannel,
        PreviousChannel,
        ToggleMembers,
        OpenSettings,
        ToggleMute,
        ToggleDeafen,
        ToggleShare,
        PopOut,
        FillScreen,
        LeaveFullScreen,
        NextNew,
        PreviousNew,
        MarkRead,
        ShowShortcuts,
        GoBack,
        GoForward,
        NextPart,
        PreviousPart,
        MakeLarger,
        MakeSmaller,
        UsualSize,
        PickAbove,
        PickBelow,
        PickFirst,
        PickLast,
        AnswerPicked,
        ToButtons,
        StopPicking
    ]
);

/// Goes to one of our servers, counted from 1, or home with 0.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = earlybird, no_json)]
struct GoTo(usize);

/// Where this copy keeps its identity and messages.
fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("EARLYBIRD_DATA_DIR") {
        return dir.into();
    }
    let base = std::env::var_os("APPDATA").map_or_else(|| PathBuf::from("."), PathBuf::from);
    base.join("Earlybird")
}

/// Shown when the app cannot start, such as when it is already open.
struct StartError(SharedString);

impl Render for StartError {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .p_6()
            .child(Label::new("Earlybird could not start"))
            .child(div().max_w(px(560.)).text_center().child(self.0.clone()))
    }
}

fn main() {
    guard::start();
    let dir = data_dir();
    let asked = |what: &str| std::env::args().nth(1).is_some_and(|word| word == what);
    if asked(install::REMOVE) {
        return install::remove_for_good(&dir);
    }
    if asked(install::TAKE_OVER) {
        install::take_over(&dir);
    }
    // Windows starts it like this when someone signs in.
    let hidden = asked(install::HIDDEN);
    if hidden && tray::runs(&dir) || !asked(install::TAKE_OVER) && tray::wake(&dir) {
        return;
    }
    let reach = match std::env::var_os("EARLYBIRD_LOCAL_ONLY") {
        Some(_) => Reach::ThisComputer,
        None => Reach::Internet,
    };
    let client = Client::start(&dir, reach);
    gpui_kit::application().with_assets(gpui_kit::assets::AllAssets).run(move |cx| {
        gpui_kit::init(cx);
        // Menus may hang over the edge of the window, where tests cannot click them.
        if cfg!(feature = "driver") {
            gpui_kit::base::set_popups_beyond_window(false, cx);
        }
        ease::start(client.as_ref().ok().map(|client| client.node()).as_deref(), cx);
        // Until the window knows what was chosen.
        design::apply(design::Design::Simple, true, &theme::ready_made()[0], cx);
        cx.set_global(gallery::Clock::default());
        cx.bind_keys([
            KeyBinding::new("ctrl-k", QuickSwitch, None),
            KeyBinding::new("ctrl-f", SearchMessages, None),
            KeyBinding::new("alt-down", NextChannel, None),
            KeyBinding::new("alt-up", PreviousChannel, None),
            KeyBinding::new("alt-shift-down", NextNew, None),
            KeyBinding::new("alt-shift-up", PreviousNew, None),
            KeyBinding::new("shift-escape", MarkRead, None),
            KeyBinding::new("ctrl-/", ShowShortcuts, None),
            KeyBinding::new("f1", ShowShortcuts, None),
            KeyBinding::new("ctrl-u", ToggleMembers, None),
            KeyBinding::new("ctrl-,", OpenSettings, None),
            KeyBinding::new("ctrl-shift-m", ToggleMute, None),
            KeyBinding::new("ctrl-shift-d", ToggleDeafen, None),
            KeyBinding::new("ctrl-shift-s", ToggleShare, None),
            KeyBinding::new("ctrl-shift-o", PopOut, None),
            KeyBinding::new("f11", FillScreen, None),
            KeyBinding::new("escape", LeaveFullScreen, Some("Earlybird")),
            KeyBinding::new("alt-home", GoTo(0), None),
            KeyBinding::new("alt-left", GoBack, None),
            KeyBinding::new("alt-right", GoForward, None),
            // Ctrl with these goes from word to word while one writes, as everywhere in Windows.
            KeyBinding::new("alt-left", GoBack, Some("Input")),
            KeyBinding::new("alt-right", GoForward, Some("Input")),
            KeyBinding::new("f6", NextPart, None),
            KeyBinding::new("shift-f6", PreviousPart, None),
            KeyBinding::new("ctrl-=", MakeLarger, None),
            KeyBinding::new("ctrl-+", MakeLarger, None),
            KeyBinding::new("ctrl-shift-=", MakeLarger, None),
            KeyBinding::new("ctrl--", MakeSmaller, None),
            KeyBinding::new("ctrl-0", UsualSize, None),
            KeyBinding::new("up", PickAbove, Some("Messages")),
            KeyBinding::new("down", PickBelow, Some("Messages")),
            KeyBinding::new("home", PickFirst, Some("Messages")),
            KeyBinding::new("end", PickLast, Some("Messages")),
            KeyBinding::new("enter", AnswerPicked, Some("Messages")),
            KeyBinding::new("tab", ToButtons, Some("Messages")),
            KeyBinding::new("escape", StopPicking, Some("Messages")),
        ]);
        let numbers = ["ctrl-1", "ctrl-2", "ctrl-3", "ctrl-4", "ctrl-5", "ctrl-6", "ctrl-7", "ctrl-8", "ctrl-9"];
        cx.bind_keys(numbers.into_iter().enumerate().map(|(n, keys)| KeyBinding::new(keys, GoTo(n + 1), None)));
        // The other windows only show what the main one has.
        let main_window = Rc::new(Cell::new(None));
        let closing = main_window.clone();
        cx.on_window_closed(move |cx, window| {
            if closing.get() == Some(window) || cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let (display_id, window_bounds) =
            memory::window_place(client.as_ref().ok().map(|client| client.node()).as_deref(), cx);
        let ready = |client: &Client| client.node().display_name().is_some();
        let hidden = hidden && client.as_ref().is_ok_and(ready);
        let options = WindowOptions {
            show: !hidden,
            focus: !hidden,
            display_id,
            window_bounds: Some(window_bounds),
            window_min_size: Some(memory::SMALLEST),
            titlebar: Some(TitlebarOptions { title: Some("Earlybird".into()), ..TitleBar::title_bar_options() }),
            ..TitleBar::window_options()
        };
        match client {
            Ok(client) => gpui_kit::open_window(options, cx, move |window, cx| {
                main_window.set(Some(window.window_handle().window_id()));
                #[cfg(feature = "driver")]
                larger::than_the_screen(window);
                cx.new(|cx| app::Earlybird::new(client, dir, reach, hidden, window, cx))
            })
            .detach_and_log_err(cx),
            Err(error) => {
                gpui_kit::open_window(options, cx, move |_, cx| cx.new(|_| StartError(format!("{error:#}").into())))
                    .detach_and_log_err(cx)
            }
        }
        if !hidden {
            cx.activate(true);
        }
    });
    end();
}

/// Ends the program at once. By now everything is kept and friends know we left. Returning from `main` would also let
/// the graphics driver tidy up, and NVIDIA's keeps the program running for up to 17 seconds to do that.
fn end() {
    hurry();
    // SAFETY: a plain call on this process. Windows takes back all it has, and nothing of ours runs after it.
    let _ = unsafe { TerminateProcess(GetCurrentProcess(), 0) };
}

/// Has all our threads go first. Each has to run once more to end, and some that are not ours only run when nothing else
/// wants to. On a busy PC, they kept the program for more than ten seconds.
fn hurry() {
    // SAFETY: plain calls. The entry says how large it is, and all that is opened here is closed.
    unsafe {
        let Ok(threads) = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) else { return };
        let ours = GetCurrentProcessId();
        let mut thread = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut next = Thread32First(threads, &mut thread);
        while next.is_ok() {
            if thread.th32OwnerProcessID == ours
                && let Ok(opened) = OpenThread(THREAD_SET_INFORMATION, false, thread.th32ThreadID)
            {
                let _ = SetThreadPriority(opened, THREAD_PRIORITY_HIGHEST);
                let _ = CloseHandle(opened);
            }
            next = Thread32Next(threads, &mut thread);
        }
        let _ = CloseHandle(threads);
    }
}
