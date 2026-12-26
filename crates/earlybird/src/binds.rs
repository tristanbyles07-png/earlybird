//! Which keys do what. Everybody can choose others in the settings: those that work in Earlybird, and those that mute,
//! deafen or leave while a game or anything else is in front.

use std::collections::BTreeSet;
use std::rc::{Rc, Weak};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::Result;
use earlybird_core::Node;
use earlybird_voice::Chime;
use earlybird_voice::keys::{self, Choosing, Chord, KeyCode};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, Icon, Selectable, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::pages::{note, part};
use crate::theme::palette;
use crate::voice;
use crate::{
    AnswerPicked, FillScreen, GoBack, GoForward, GoTo, LeaveCall, LeaveFullScreen, MakeLarger, MakeSmaller, MarkRead,
    NextChannel, NextNew, NextPart, OpenBeside, OpenSettings, PickAbove, PickBelow, PickFirst, PickLast, PopOut,
    PreviousChannel, PreviousNew, PreviousPart, QuickSwitch, SearchMessages, ShowAside, ShowPlaces, ShowShortcuts,
    StopPicking, ToButtons, ToggleDeafen, ToggleMembers, ToggleMute, ToggleShare, UsualSize,
};

/// What a key can be chosen for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    Mute,
    Deafen,
    Share,
    Leave,
    Find,
    Search,
    Home,
    Back,
    Forward,
    Above,
    Below,
    NextNew,
    PreviousNew,
    MarkRead,
    NextPart,
    PreviousPart,
    Members,
    Places,
    Aside,
    Beside,
    PopOut,
    Full,
    Larger,
    Smaller,
    Usual,
    Settings,
    Keys,
}

struct Bind {
    does: Does,
    /// Its setting is `keys/` and this.
    id: &'static str,
    what: &'static str,
    /// The keys it has until somebody chooses another.
    usual: &'static [&'static str],
}

const fn bind(does: Does, id: &'static str, what: &'static str, usual: &'static [&'static str]) -> Bind {
    Bind { does, id, what, usual }
}

const CALLS: &[Bind] = &[
    bind(Does::Mute, "mute", "Mute or unmute", &["ctrl-shift-m"]),
    bind(Does::Deafen, "deafen", "Deafen or undeafen", &["ctrl-shift-d"]),
    bind(Does::Share, "share", "Share your screen, or stop", &["ctrl-shift-s"]),
    bind(Does::Leave, "leave", "Leave the call", &[]),
];
const AROUND: &[Bind] = &[
    bind(Does::Find, "find", "Find a server, channel, person or setting", &["ctrl-k"]),
    bind(Does::Search, "search", "Search what was said", &["ctrl-f"]),
    bind(Does::Home, "home", "Home", &["alt-home"]),
    bind(Does::Back, "back", "Back to where you were", &["alt-left"]),
    bind(Does::Forward, "forward", "Forward again", &["alt-right"]),
    bind(Does::Above, "above", "The channel above", &["alt-up"]),
    bind(Does::Below, "below", "The channel below", &["alt-down"]),
    bind(Does::NextNew, "next-new", "Next place with something new", &["alt-shift-down"]),
    bind(Does::PreviousNew, "previous-new", "The one before", &["alt-shift-up"]),
    bind(Does::MarkRead, "mark-read", "Mark the whole server as read", &["shift-escape"]),
    bind(Does::Settings, "settings", "Settings", &["ctrl-,"]),
    bind(Does::Keys, "keys", "This page", &["ctrl-/", "f1"]),
];
const WINDOW: &[Bind] = &[
    bind(Does::Members, "members", "Show or hide members", &["ctrl-u"]),
    bind(Does::Aside, "aside", "Show or hide private messages beside a server", &["ctrl-shift-p"]),
    bind(Does::Places, "places", "In Simple: show or hide the list of all places", &["ctrl-b"]),
    bind(Does::Beside, "beside", "In Simple: open another conversation beside this", &["ctrl-shift-b"]),
    bind(
        Does::PopOut,
        "pop-out",
        "Open the conversation, or the screen you watch, in its own window",
        &["ctrl-shift-o"],
    ),
    bind(Does::Full, "full", "Watch a screen in full screen", &["f11"]),
    // Which of these comes from the plus key depends on the keyboard.
    bind(Does::Larger, "larger", "Everything larger", &["ctrl-+", "ctrl-=", "ctrl-shift-="]),
    bind(Does::Smaller, "smaller", "Everything smaller", &["ctrl--"]),
    bind(Does::Usual, "usual-size", "Everything as large as usual", &["ctrl-0"]),
    bind(Does::NextPart, "next-part", "Next part of the window: lists, messages, where you write", &["f6"]),
    bind(Does::PreviousPart, "previous-part", "The part before", &["shift-f6"]),
];
const HERE: [(&str, &[Bind]); 3] = [("CALLS", CALLS), ("GETTING AROUND", AROUND), ("THE WINDOW", WINDOW)];

/// What stays as it is.
const FIXED: [(&str, &str); 7] = [
    ("Ctrl+1 to Ctrl+9", "Your servers, in your order"),
    (
        "The buttons on the side of a mouse",
        "Back and forward, as in a browser, unless you choose them for something else",
    ),
    ("Right click", "What can be done with a server, channel, person or message"),
    ("Tab   Enter", "The next thing to click, and click it"),
    ("↑   ↓ among messages", "The message above or below. Enter answers it, Tab goes to its buttons"),
    ("↑ in an empty box", "Edit your last message"),
    ("Esc", "Stop replying or editing, close what is open, or leave full screen"),
];

/// What works whichever program is in front, with its setting. To talk while a key is held is a setting of the voice.
const ANYWHERE: [(Does, &str, &str); 3] = [
    (Does::Mute, "anywhere/mute", "Mute or unmute"),
    (Does::Deafen, "anywhere/deafen", "Deafen or undeafen"),
    (Does::Leave, "anywhere/leave", "Leave the call"),
];

/// What a setting says where somebody wants no key at all.
const NONE: &str = "none";

fn all() -> impl Iterator<Item = &'static Bind> {
    HERE.iter().flat_map(|(_, binds)| binds.iter())
}

fn of(does: Does) -> &'static Bind {
    all().find(|bind| bind.does == does).expect("everything a key can do is in one of the lists")
}

impl Bind {
    fn setting(&self) -> String {
        format!("keys/{}", self.id)
    }

    /// The keys that do it now.
    fn now(&self, node: Option<&Node>) -> Vec<&'static str> {
        match node.and_then(|node| node.setting(&self.setting())).as_deref() {
            None | Some("") => self.usual.to_vec(),
            Some(NONE) => Vec::new(),
            Some(chosen) => match kept(chosen) {
                Some(chosen) => vec![chosen],
                None => self.usual.to_vec(),
            },
        }
    }
}

/// The toolkit wants the names of keys to be there for good. There are only as many as somebody chooses.
fn kept(keys: &str) -> Option<&'static str> {
    static KEPT: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(one) = kept.get(keys) {
        return Some(one);
    }
    let new: &'static str = Box::leak(keys.to_owned().into_boxed_str());
    Keystroke::parse(new).ok()?;
    kept.insert(new);
    Some(new)
}

/// What the keys do now, for the hints on buttons, and what the toolkit itself had bound before us.
struct Keymap {
    toolkit: Vec<KeyBinding>,
    now: Vec<(Does, Vec<&'static str>)>,
}

impl Global for Keymap {}

/// Has the keys do what was chosen. Again after each change.
pub fn start(node: Option<&Node>, cx: &mut App) {
    if !cx.has_global::<Keymap>() {
        let toolkit = cx.key_bindings().borrow().bindings().cloned().collect();
        cx.set_global(Keymap { toolkit, now: Vec::new() });
    }
    let now: Vec<_> = all().map(|bind| (bind.does, bind.now(node))).collect();
    cx.clear_key_bindings();
    cx.bind_keys(cx.global::<Keymap>().toolkit.clone());
    // Also where one writes, or what the toolkit has there would come first.
    let ours = now.iter().flat_map(|(does, keys)| {
        keys.iter().flat_map(|keys| [None, Some("Input")].map(|there| binding(*does, keys, there)))
    });
    cx.bind_keys(ours);
    let numbers = ["ctrl-1", "ctrl-2", "ctrl-3", "ctrl-4", "ctrl-5", "ctrl-6", "ctrl-7", "ctrl-8", "ctrl-9"];
    cx.bind_keys(numbers.into_iter().enumerate().map(|(n, keys)| KeyBinding::new(keys, GoTo(n + 1), None)));
    cx.bind_keys([
        KeyBinding::new("escape", LeaveFullScreen, Some("Earlybird")),
        KeyBinding::new("up", PickAbove, Some("Messages")),
        KeyBinding::new("down", PickBelow, Some("Messages")),
        KeyBinding::new("home", PickFirst, Some("Messages")),
        KeyBinding::new("end", PickLast, Some("Messages")),
        KeyBinding::new("enter", AnswerPicked, Some("Messages")),
        KeyBinding::new("tab", ToButtons, Some("Messages")),
        KeyBinding::new("escape", StopPicking, Some("Messages")),
    ]);
    cx.global_mut::<Keymap>().now = now;
}

fn binding(does: Does, keys: &'static str, there: Option<&str>) -> KeyBinding {
    match does {
        Does::Mute => KeyBinding::new(keys, ToggleMute, there),
        Does::Deafen => KeyBinding::new(keys, ToggleDeafen, there),
        Does::Share => KeyBinding::new(keys, ToggleShare, there),
        Does::Leave => KeyBinding::new(keys, LeaveCall, there),
        Does::Find => KeyBinding::new(keys, QuickSwitch, there),
        Does::Search => KeyBinding::new(keys, SearchMessages, there),
        Does::Home => KeyBinding::new(keys, GoTo(0), there),
        Does::Back => KeyBinding::new(keys, GoBack, there),
        Does::Forward => KeyBinding::new(keys, GoForward, there),
        Does::Above => KeyBinding::new(keys, PreviousChannel, there),
        Does::Below => KeyBinding::new(keys, NextChannel, there),
        Does::NextNew => KeyBinding::new(keys, NextNew, there),
        Does::PreviousNew => KeyBinding::new(keys, PreviousNew, there),
        Does::MarkRead => KeyBinding::new(keys, MarkRead, there),
        Does::NextPart => KeyBinding::new(keys, NextPart, there),
        Does::PreviousPart => KeyBinding::new(keys, PreviousPart, there),
        Does::Members => KeyBinding::new(keys, ToggleMembers, there),
        Does::Aside => KeyBinding::new(keys, ShowAside, there),
        Does::Places => KeyBinding::new(keys, ShowPlaces, there),
        Does::Beside => KeyBinding::new(keys, OpenBeside, there),
        Does::PopOut => KeyBinding::new(keys, PopOut, there),
        Does::Full => KeyBinding::new(keys, FillScreen, there),
        Does::Larger => KeyBinding::new(keys, MakeLarger, there),
        Does::Smaller => KeyBinding::new(keys, MakeSmaller, there),
        Does::Usual => KeyBinding::new(keys, UsualSize, there),
        Does::Settings => KeyBinding::new(keys, OpenSettings, there),
        Does::Keys => KeyBinding::new(keys, ShowShortcuts, there),
    }
}

/// What is on the key, for people to read.
fn read_out(keys: &str) -> String {
    let Ok(key) = Keystroke::parse_with_os(keys, OperatingSystem::Windows) else { return keys.to_owned() };
    let held = key.modifiers;
    let held = [(held.control, "Ctrl+"), (held.alt, "Alt+"), (held.shift, "Shift+")];
    let held: String = held.iter().filter(|(on, _)| *on).map(|(_, name)| *name).collect();
    let name = match key.key.as_str() {
        "up" => "↑".into(),
        "down" => "↓".into(),
        "left" => "←".into(),
        "right" => "→".into(),
        "-" => "−".into(),
        "escape" => "Esc".into(),
        "pageup" => "Page up".into(),
        "pagedown" => "Page down".into(),
        "back" => "Browser back".into(),
        "forward" => "Browser forward".into(),
        other => {
            let mut letters = other.chars();
            letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
        }
    };
    held + &name
}

/// The key that does this now, if there is one.
pub fn key_for(does: Does, cx: &App) -> Option<String> {
    let now = &cx.try_global::<Keymap>()?.now;
    now.iter().find(|(one, _)| *one == does)?.1.first().map(|keys| read_out(keys))
}

/// A hint with the key that does the same behind it.
pub fn hint(words: &str, does: Does, cx: &App) -> SharedString {
    key_for(does, cx).map_or_else(|| words.to_owned(), |key| format!("{words} ({key})")).into()
}

/// Why somebody cannot have this key for something in Earlybird.
fn refused(key: &Keystroke) -> Option<&'static str> {
    let held = key.modifiers;
    let name = key.key.as_str();
    let number = name.strip_prefix('f').and_then(|n| n.parse::<u8>().ok());
    if held.platform {
        return Some("Keys with the Windows key belong to Windows.");
    }
    if number == Some(4) && held.alt {
        return Some("Alt+F4 closes the window.");
    }
    if number == Some(10) && held.shift && !held.control && !held.alt {
        return Some("Shift+F10 opens the menu of what the keyboard is on.");
    }
    if number.is_some() || matches!(name, "back" | "forward") {
        return None;
    }
    let writes = key.key_char.as_deref().is_some_and(|letter| !letter.chars().all(char::is_control));
    if !held.control && !held.alt || held.control && held.alt && writes {
        return Some("You need this one to write. Hold Ctrl or Alt with it, or choose F1 to F12.");
    }
    if held.control && !held.alt && !held.shift && matches!(name, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9") {
        return Some("Ctrl and a number goes to one of your servers.");
    }
    let edits =
        ["a", "c", "v", "x", "z", "y", "left", "right", "home", "end", "backspace", "delete", "enter", "insert"];
    if held.control && !held.alt && (edits.contains(&name) && !(held.shift && name.len() == 1 && name != "z")) {
        return Some("This one is for writing, as in every program.");
    }
    matches!(name, "tab" | "escape" | "enter" | "space").then_some("This one is needed as it is.")
}

/// Which keys work whichever program is in front.
fn anywhere(node: &Node) -> Vec<(Does, Chord)> {
    let chosen = |setting| node.setting(setting).and_then(|text| Chord::from_text(&text));
    ANYWHERE.iter().filter_map(|(does, setting, _)| Some((*does, chosen(setting)?))).collect()
}

/// Whether a button of the mouse was chosen for something, and so no longer goes back or forward.
fn is_chosen(node: &Node, key: KeyCode) -> bool {
    voice::key(node) == (true, key) || anywhere(node).iter().any(|(_, chord)| chord.key == key)
}

fn is_down(key: KeyCode) -> bool {
    if cfg!(feature = "driver") { keys::pretended() == Some(key) } else { keys::is_down(key) }
}

/// Listens for the keys that work anywhere, and remembers what was pressed last.
#[derive(Default)]
pub struct Listening {
    listens: Option<Task<()>>,
    last: Option<(Does, Instant, bool)>,
    /// Alive while somebody chooses a key: what they press then does nothing else.
    choosing: Weak<()>,
}

/// How often it is asked whether they are held. Nobody lets go of a key sooner.
const EVERY: Duration = Duration::from_millis(20);
/// One key may do the same here and anywhere. Pressed while we are in front, it is heard twice within this time.
const TWICE: Duration = Duration::from_millis(200);

impl Earlybird {
    /// Listens for the keys that work anywhere, as long as there is a call and one was chosen.
    pub fn listen_for_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = anywhere(&self.client.node());
        self.listening.listens = (self.call.is_some() && !chosen.is_empty()).then(|| {
            // One that is held already was not pressed for this.
            let mut held: Vec<_> = chosen.iter().map(|(_, chord)| chord.is_down(is_down)).collect();
            cx.spawn_in(window, async move |this, cx| {
                loop {
                    cx.background_executor().timer(EVERY).await;
                    for ((does, chord), held) in chosen.iter().zip(&mut held) {
                        let down = chord.is_down(is_down);
                        let pressed = down && !*held;
                        *held = down;
                        if pressed && this.update_in(cx, |app, window, cx| app.pressed(*does, window, cx)).is_err() {
                            return;
                        }
                    }
                }
            })
        });
    }

    pub fn stop_listening(&mut self) {
        self.listening.listens = None;
    }

    /// Whether this is the same press again, heard the other way.
    fn is_echo(&mut self, does: Does, anywhere: bool) -> bool {
        let echo = self
            .listening
            .last
            .is_some_and(|(last, at, there)| last == does && there != anywhere && at.elapsed() < TWICE);
        self.listening.last = (!echo).then(|| (does, Instant::now(), anywhere));
        echo
    }

    /// One of the keys that work anywhere went down. As nobody may see it, there is something to hear.
    fn pressed(&mut self, does: Does, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_choosing_key() || self.is_echo(does, true) {
            return;
        }
        match does {
            Does::Mute => self.toggle_mute(cx),
            Does::Deafen => self.toggle_deafen(cx),
            _ => return self.leave_by_key(window, cx),
        }
        let off = self.deafened || does == Does::Mute && self.muted;
        self.play_chime(if off { Chime::Off } else { Chime::On });
    }

    /// The same for the ones that only work here.
    pub fn mute_by_key(&mut self, cx: &mut Context<Self>) {
        if !self.is_echo(Does::Mute, false) {
            self.toggle_mute(cx);
        }
    }

    pub fn deafen_by_key(&mut self, cx: &mut Context<Self>) {
        if !self.is_echo(Does::Deafen, false) {
            self.toggle_deafen(cx);
        }
    }

    pub fn leave_by_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.call.is_some() {
            self.leave_voice(window, cx);
        }
    }

    /// The buttons on the side of a mouse, unless they were chosen for something else, or are being chosen now.
    pub fn side_button(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let button = if back { keys::SIDE_BACK } else { keys::SIDE_FORWARD };
        if !self.is_choosing_key() && !is_chosen(&self.client.node(), button) {
            self.step_back(back, window, cx);
        }
    }

    fn is_choosing_key(&self) -> bool {
        self.listening.choosing.strong_count() > 0
    }

    /// For as long as what this gives is kept, keys do nothing but be chosen.
    pub fn choosing_key(&mut self) -> Rc<()> {
        let choosing = Rc::new(());
        self.listening.choosing = Rc::downgrade(&choosing);
        choosing
    }

    /// Remembers a key for something here: another one, none, or with `None` the usual one again.
    fn choose_here(&mut self, bind: &Bind, keys: Option<&str>, cx: &mut Context<Self>) -> Result<()> {
        self.client.node().set_setting(&bind.setting(), keys.unwrap_or(""))?;
        start(Some(&self.client.node()), cx);
        cx.refresh_windows();
        Ok(())
    }
}

/// What a line of the page is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    /// In Earlybird only.
    Here(Does),
    /// Whichever program is in front, by its place in the list.
    Anywhere(usize),
    /// To be held to talk, which works anywhere too.
    Talk,
}

/// The page of the settings.
pub struct Page {
    app: Entity<Earlybird>,
    choosing: Option<ChoosingKey>,
    /// What is wrong with the key that was pressed, and for what line.
    problem: Option<(Line, SharedString)>,
}

struct ChoosingKey {
    line: Line,
    _alone: Rc<()>,
    /// Hears keys before anything else does.
    _keys: Subscription,
    _waits: Option<Task<()>>,
}

pub fn page(app: Entity<Earlybird>, cx: &mut App) -> Entity<Page> {
    cx.new(|_| Page { app, choosing: None, problem: None })
}

impl Page {
    fn choose(&mut self, line: Line, alone: Rc<()>, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        let page = cx.entity().downgrade();
        let heard = cx.intercept_keystrokes(move |event, window, cx| {
            let key = event.keystroke.clone();
            // Tests hold a pretended key with this one.
            if cfg!(feature = "driver") && key.key == "f7" {
                return;
            }
            cx.stop_propagation();
            let _ = page.update(cx, |page, cx| page.heard(&key, window, cx));
        });
        // What works anywhere may be a button of the mouse or Ctrl alone, which no window tells us about.
        let waits = (!matches!(line, Line::Here(_))).then(|| {
            let held = || {
                if cfg!(feature = "driver") { keys::pretended().into_iter().collect() } else { keys::all_held() }
            };
            let mut choosing = Choosing::new(held());
            cx.spawn_in(window, async move |this, cx| {
                loop {
                    cx.background_executor().timer(EVERY).await;
                    // Delete is for having none, which the window hears.
                    let chosen = choosing.hear(&held()).filter(|chord| {
                        *chord != Chord { key: chord.key, ..Default::default() } || !matches!(chord.key, 0x08 | 0x2E)
                    });
                    let done = this.update_in(cx, |this, window, cx| {
                        let away = !cfg!(feature = "driver") && !window.is_window_active();
                        if let Some(chord) = chosen.filter(|_| !away) {
                            this.take(line, chord, window, cx);
                        } else if away {
                            this.choosing = None;
                            cx.notify();
                        }
                        away || chosen.is_some()
                    });
                    if done.unwrap_or(true) {
                        return;
                    }
                }
            })
        });
        self.choosing = Some(ChoosingKey { line, _alone: alone, _keys: heard, _waits: waits });
        cx.notify();
    }

    /// A key was pressed while one is chosen.
    fn heard(&mut self, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        let Some(line) = self.choosing.as_ref().map(|choosing| choosing.line) else { return };
        if key.is_modifier_key() {
            return;
        }
        let plain = !key.modifiers.modified();
        if plain && key.key == "escape" {
            self.choosing = None;
            return cx.notify();
        }
        if plain && matches!(key.key.as_str(), "delete" | "backspace") {
            self.choosing = None;
            return self.clear(line, window, cx);
        }
        let Line::Here(does) = line else { return };
        self.choosing = None;
        let keys = key.unparse(OperatingSystem::Windows);
        let taken = all().filter(|bind| bind.does != does).find(|bind| {
            let node = self.app.read(cx).client.node();
            bind.now(Some(&node)).contains(&keys.as_str())
        });
        let name = read_out(&keys);
        // The same key may do the same thing here and anywhere, but not two things at once.
        let elsewhere = || {
            let node = self.app.read(cx).client.node();
            let one = anywhere(&node).into_iter().find(|(other, chord)| *other != does && chord.name() == name)?.0;
            ANYWHERE.iter().find(|(other, ..)| *other == one).map(|(.., what)| *what)
        };
        let problem = refused(key).map(SharedString::from).or_else(|| {
            let taken = taken.map(|taken| taken.what).or_else(elsewhere)?;
            Some(format!("{name} is taken: {taken}. Change that one first.").into())
        });
        if problem.is_none() {
            let app = self.app.clone();
            app.update(cx, |app, cx| {
                let result = app.choose_here(of(does), Some(&keys), cx);
                app.report(result, window, cx);
            });
        }
        self.problem = problem.map(|problem| (line, problem));
        cx.notify();
    }

    /// Takes a key that works anywhere.
    fn take(&mut self, line: Line, chord: Chord, window: &mut Window, cx: &mut Context<Self>) {
        self.choosing = None;
        cx.notify();
        let taken = {
            let node = self.app.read(cx).client.node();
            let (by_key, talk) = voice::key(&node);
            let talks = by_key && line != Line::Talk && chord == Chord { key: talk, ..Default::default() };
            let other = ANYWHERE.iter().enumerate().find(|(index, (_, setting, _))| {
                let there = node.setting(setting).and_then(|text| Chord::from_text(&text));
                line != Line::Anywhere(*index) && there == Some(chord)
            });
            let does = if let Line::Anywhere(index) = line { Some(ANYWHERE[index].0) } else { None };
            let name = chord.name();
            let here = || {
                let mut others = all().filter(|bind| Some(bind.does) != does);
                others.find(|bind| bind.now(Some(&node)).iter().any(|keys| read_out(keys) == name))
            };
            let other = other.map(|(_, (.., what))| *what);
            if talks { Some("Hold to talk") } else { other.or_else(|| here().map(|bind| bind.what)) }
        };
        if let Some(taken) = taken {
            let problem = format!("{} is taken: {taken}. Change that one first.", chord.name());
            self.problem = Some((line, problem.into()));
            return;
        }
        self.keep(line, Some(chord), window, cx);
    }

    fn keep(&mut self, line: Line, chord: Option<Chord>, window: &mut Window, cx: &mut Context<Self>) {
        self.app.clone().update(cx, |app, cx| match line {
            Line::Talk => {
                let key = chord.map_or_else(|| voice::key(&app.client.node()).1, |chord| chord.key);
                app.choose_key(chord.is_some(), key, window, cx);
            }
            Line::Anywhere(index) => {
                let text = chord.map(Chord::to_text).unwrap_or_default();
                let saved = app.client.node().set_setting(ANYWHERE[index].1, &text);
                app.report(saved, window, cx);
                app.listen_for_keys(window, cx);
            }
            Line::Here(_) => {}
        });
        cx.notify();
    }

    /// No key for this.
    fn clear(&mut self, line: Line, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        match line {
            Line::Here(does) => self.app.clone().update(cx, |app, cx| {
                let result = app.choose_here(of(does), Some(NONE), cx);
                app.report(result, window, cx);
            }),
            _ => self.keep(line, None, window, cx),
        }
        cx.notify();
    }

    fn put_back(&mut self, binds: impl Iterator<Item = &'static Bind>, window: &mut Window, cx: &mut Context<Self>) {
        (self.problem, self.choosing) = (None, None);
        self.app.clone().update(cx, |app, cx| {
            let result = binds.map(|bind| app.choose_here(bind, None, cx)).collect::<Result<Vec<_>>>();
            app.report(result.map(drop), window, cx);
        });
        cx.notify();
    }

    /// Something that has a key, the key itself, and a way back.
    fn line(
        &self,
        line: Line,
        what: &'static str,
        key: Option<String>,
        undo: Option<Button>,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = palette(cx);
        let choosing = self.choosing.as_ref().is_some_and(|choosing| choosing.line == line);
        let words = if choosing { "Press a key…".to_owned() } else { key.clone().unwrap_or_else(|| "No key".into()) };
        let number = match line {
            Line::Here(does) => does as usize,
            Line::Anywhere(index) => 100 + index,
            Line::Talk => 200,
        };
        let app = self.app.clone();
        let button = Button::new(("key", number))
            .accessibility_label(format!("Key for {what}{}: {words}", if number < 100 { "" } else { ", anywhere" }))
            .label(words)
            .small()
            .min_w(px(124.))
            .selected(choosing)
            .when(key.is_none() && !choosing, |this| this.text_color(p.muted))
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.choosing.take().is_none_or(|choosing| choosing.line != line) {
                    let alone = app.update(cx, |app, _| app.choosing_key());
                    this.choose(line, alone, window, cx);
                }
                cx.notify();
            }));
        let problem = self.problem.as_ref().filter(|(there, _)| *there == line).map(|(_, problem)| problem.clone());
        div()
            .py(px(7.))
            .border_b_1()
            .border_color(p.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(what))
                    .child(button)
                    // As wide with nothing in it, so that the keys stand in a row.
                    .child(div().flex_none().w(px(28.)).children(undo)),
            )
            .children(problem.map(|problem| {
                let line = div().id("key-problem").aria_label(problem.clone()).test_support();
                line.pt_1().text_size(px(13.)).text_color(p.danger).child(problem)
            }))
    }

    fn undo(
        number: usize,
        icon: IconName,
        label: String,
        act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(("no-key", number))
            .icon(Icon::new(icon).size(px(15.)))
            .tooltip(label.clone())
            .accessibility_label(label)
            .ghost()
            .small()
            .on_click(cx.listener(move |this, _, window, cx| act(this, window, cx)))
    }

    fn anywhere(&self, cx: &mut Context<Self>) -> Div {
        let (talk, keys) = {
            let node = self.app.read(cx).client.node();
            let (by_key, key) = voice::key(&node);
            let keys = ANYWHERE.map(|(_, setting, _)| node.setting(setting).and_then(|text| Chord::from_text(&text)));
            (by_key.then(|| keys::name(key)), keys)
        };
        let clear = |line, number, what: &str, cx: &mut Context<Self>| {
            let label = format!("No key for {what}");
            Self::undo(number, IconName::X, label, move |this, window, cx| this.clear(line, window, cx), cx)
        };
        let lines = ANYWHERE.iter().zip(keys).enumerate().map(|(index, ((.., what), key))| {
            let undo = key.is_some().then(|| clear(Line::Anywhere(index), index, what, cx));
            self.line(Line::Anywhere(index), what, key.map(Chord::name), undo, cx)
        });
        let lines: Vec<_> = lines.collect();
        let undo = talk.is_some().then(|| clear(Line::Talk, 9, "talking", cx));
        part("IN GAMES AND OTHER PROGRAMS", cx)
            .child(note(
                "While you are in a call, these work whichever program is in front. Choose what you do not need there, \
                 such as F9 or a button on the side of your mouse. The game gets the key too.",
                cx,
            ))
            .children(lines)
            .child(self.line(Line::Talk, "Hold to talk", talk, undo, cx))
    }

    fn here(&self, cx: &mut Context<Self>) -> Vec<Div> {
        let mut parts = Vec::new();
        for (heading, binds) in HERE {
            let mut lines = Vec::new();
            for bind in binds {
                let now = bind.now(Some(&self.app.read(cx).client.node()));
                // Of several that do the same, one is the plus key three ways.
                let shown = if bind.does == Does::Larger { &now[..now.len().min(1)] } else { &now[..] };
                let key = shown.iter().map(|keys| read_out(keys)).collect::<Vec<_>>().join(" or ");
                let undo = (now != bind.usual).then(|| {
                    let usual = bind.usual.first().map_or_else(|| "no key".to_owned(), |keys| read_out(keys));
                    let back = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                        this.put_back(std::iter::once(bind), window, cx);
                    };
                    Self::undo(20 + bind.does as usize, IconName::Undo2, format!("Back to {usual}"), back, cx)
                });
                let key = Some(key).filter(|key| !key.is_empty());
                lines.push(self.line(Line::Here(bind.does), bind.what, key, undo, cx));
            }
            parts.push(part(heading, cx).children(lines));
        }
        parts
    }
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let changed = {
            let node = self.app.read(cx).client.node();
            all().any(|bind| bind.now(Some(&node)) != bind.usual)
        };
        let fixed = FIXED.iter().map(|(keys, what)| {
            let line = div().py(px(7.)).flex().gap_4().border_b_1().border_color(p.border);
            line.child(div().flex_1().min_w_0().child(*what))
                .child(div().flex_none().text_color(p.secondary).child(*keys))
        });
        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(note(
                "Click a key to change it and press the new one. Esc keeps it as it was, and Delete leaves it without any.",
                cx,
            ))
            .child(self.anywhere(cx))
            .children(self.here(cx))
            .child(part("ALWAYS THE SAME", cx).children(fixed))
            .child(
                div().flex().child(
                    Button::new("usual-keys")
                        .label("Put all keys back as they were")
                        .disabled(!changed)
                        .on_click(cx.listener(|this, _, window, cx| this.put_back(all(), window, cx))),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use earlybird_core::Node;
    use earlybird_voice::keys::{self, Chord};
    use gpui_kit::Keystroke;

    use super::{ANYWHERE, Does, NONE, all, anywhere, is_chosen, of, read_out, refused};

    fn key(name: &'static str) -> Keystroke {
        Keystroke::parse(name).unwrap().with_simulated_ime()
    }

    #[test]
    fn no_two_usual_keys_are_the_same_and_all_are_allowed() {
        let mut seen = BTreeSet::new();
        for bind in all() {
            assert_eq!(all().filter(|other| other.does == bind.does || other.id == bind.id).count(), 1, "{}", bind.id);
            for keys in bind.usual {
                assert!(seen.insert(*keys), "{keys} twice");
                assert!(*keys == "shift-escape" || refused(&key(keys)).is_none(), "{keys}");
                assert!(!read_out(keys).is_empty());
            }
        }
    }

    #[test]
    fn what_one_writes_with_stays_free() {
        for no in [
            "m",
            "shift-m",
            "space",
            "enter",
            "tab",
            "ctrl-c",
            "ctrl-v",
            "ctrl-z",
            "ctrl-shift-z",
            "ctrl-left",
            "ctrl-3",
            "alt-f4",
            "shift-f10",
            "win-m",
            "escape",
            "ctrl-tab",
        ] {
            assert!(refused(&key(no)).is_some(), "{no}");
        }
        for yes in ["f9", "ctrl-m", "alt-m", "ctrl-shift-c", "ctrl-shift-3", "shift-f3", "alt-pageup"] {
            assert!(refused(&key(yes)).is_none(), "{yes}");
        }
    }

    #[test]
    fn keys_are_read_out() {
        let names = ["ctrl-shift-m", "alt-left", "f9", "ctrl--", "alt-pageup", "shift-escape"].map(read_out);
        assert_eq!(names, ["Ctrl+Shift+M", "Alt+←", "F9", "Ctrl+−", "Alt+Page up", "Shift+Esc"]);
    }

    #[test]
    fn a_choice_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let node = Node::open(dir.path()).unwrap();
        let mute = of(Does::Mute);
        assert_eq!(mute.now(Some(&node)), ["ctrl-shift-m"]);
        for (chosen, now) in
            [("f9", &["f9"][..]), (NONE, &[]), ("", &["ctrl-shift-m"]), ("ctrl-a-b", &["ctrl-shift-m"])]
        {
            node.set_setting(&mute.setting(), chosen).unwrap();
            assert_eq!(mute.now(Some(&node)), now, "{chosen}");
        }
        node.set_setting(ANYWHERE[1].1, "ctrl+120").unwrap();
        assert_eq!(anywhere(&node), [(Does::Deafen, Chord { ctrl: true, key: 120, ..Default::default() })]);
        assert!(is_chosen(&node, 120) && !is_chosen(&node, keys::SIDE_BACK));
    }
}
