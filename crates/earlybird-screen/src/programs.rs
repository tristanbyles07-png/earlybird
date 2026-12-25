//! Whose sound goes with a share. Never that of a call: not ours, and not that of other programs for calls.

use std::collections::HashMap;

use anyhow::Result;
use windows::Win32::Foundation::{CloseHandle, FILETIME};
use windows::Win32::Media::Audio::{
    AudioSessionStateExpired, DEVICE_STATE_ACTIVE, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
    MMDeviceEnumerator, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::core::{Interface as _, Owned};

use crate::sources::{Source, program_of};

/// Programs for calls, in small letters.
const CALLS: [&str; 29] = [
    "earlybird.exe",
    "discord.exe",
    "discordptb.exe",
    "discordcanary.exe",
    "discorddevelopment.exe",
    "vesktop.exe",
    "legcord.exe",
    "teamspeak.exe",
    "ts3client_win64.exe",
    "ts3client_win32.exe",
    "mumble.exe",
    "ventrilo.exe",
    "guilded.exe",
    "element.exe",
    "ms-teams.exe",
    "teams.exe",
    "zoom.exe",
    "slack.exe",
    "webex.exe",
    "ciscocollabhost.exe",
    "signal.exe",
    "telegram.exe",
    "whatsapp.exe",
    "whatsapp.root.exe",
    "viber.exe",
    "wechat.exe",
    "weixin.exe",
    "line.exe",
    "kakaotalk.exe",
];
/// Draws web pages inside other programs, and plays their sound for them.
const WEB_VIEW: &str = "msedgewebview2.exe";
/// The desktop. Windows counts what is opened from it as a part of it.
const DESKTOP: &str = "explorer.exe";
/// Longer lines of descent than this do not happen.
const GENERATIONS: usize = 64;

/// One sound to take.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Tap {
    /// What this program and those it started play.
    Only(u32),
    /// Everything except what this program and those it started play.
    AllBut(u32),
}

/// What sound a share is to come with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wanted {
    /// What the computer plays.
    Everything,
    /// What this program plays.
    Program(u32),
    /// A quiet made-up tone, for the test pattern.
    Tone,
}

impl Wanted {
    /// Nothing for a camera: whoever is in it is heard through the microphone.
    pub fn of(source: &Source) -> Option<Self> {
        match source {
            Source::Screen { .. } => Some(Self::Everything),
            Source::Window { handle, .. } => Some(Self::Program(program_of(*handle))),
            Source::Camera { .. } => None,
            Source::Pattern => Some(Self::Tone),
        }
    }
}

/// A program that runs.
#[derive(Clone, Debug)]
pub(crate) struct Program {
    pub id: u32,
    /// What started it. That one may be gone, and its number may have gone to another.
    pub parent: u32,
    /// The name of its file, in small letters.
    pub name: String,
    /// When it started, or 0 if Windows does not say.
    pub started: u64,
}

pub(crate) struct Programs(HashMap<u32, Program>);

impl Programs {
    pub fn new(programs: impl IntoIterator<Item = Program>) -> Self {
        Self(programs.into_iter().map(|program| (program.id, program)).collect())
    }

    /// Those running now.
    pub fn running() -> Result<Self> {
        let mut programs = Vec::new();
        // SAFETY: plain calls with an entry that says how large it is. The snapshot is closed when dropped.
        unsafe {
            let all = Owned::new(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?);
            let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut more = Process32FirstW(*all, &mut entry);
            while more.is_ok() {
                let length = entry.szExeFile.iter().position(|letter| *letter == 0).unwrap_or(entry.szExeFile.len());
                programs.push(Program {
                    id: entry.th32ProcessID,
                    parent: entry.th32ParentProcessID,
                    name: String::from_utf16_lossy(&entry.szExeFile[..length]).to_lowercase(),
                    started: started(entry.th32ProcessID).unwrap_or(0),
                });
                more = Process32NextW(*all, &mut entry);
            }
        }
        Ok(Self::new(programs))
    }

    /// What started a program, if that still runs.
    fn parent(&self, of: &Program) -> Option<&Program> {
        let parent = self.0.get(&of.parent)?;
        // A younger one only got the number of the one that did.
        (of.started == 0 || parent.started <= of.started).then_some(parent)
    }

    /// What started a program, what started that, and so on.
    fn above<'a>(&'a self, of: &'a Program) -> impl Iterator<Item = &'a Program> {
        std::iter::successors(self.parent(of), |program| self.parent(program)).take(GENERATIONS)
    }

    #[cfg(test)]
    pub fn is_child(&self, id: u32, of: u32) -> bool {
        self.0.get(&id).is_some_and(|program| program.parent == of)
    }

    fn for_calls(&self, program: &Program) -> bool {
        let known = |program: &Program| CALLS.contains(&program.name.as_str());
        known(program)
            || program.name == WEB_VIEW && self.above(program).find(|above| above.name != WEB_VIEW).is_some_and(known)
    }

    /// Which sounds make up what is wanted. `me` is this program, and `heard` finds the programs that may play something.
    pub fn taps(&self, wanted: Wanted, me: u32, heard: impl FnOnce() -> Vec<u32>) -> Vec<Tap> {
        let calls: Vec<_> = self.0.values().filter(|one| one.id == me || self.for_calls(one)).collect();
        // Windows takes a program's sound together with that of all it started. That must not bring a call along.
        let brings_call = |id: u32| calls.iter().any(|call| self.above(call).any(|above| above.id == id));
        let is_call = |id: u32| calls.iter().any(|call| call.id == id);
        let among: Box<dyn Fn(&Program) -> bool> = match wanted {
            Wanted::Tone => return Vec::new(),
            Wanted::Everything if calls.iter().all(|call| call.id == me) => return vec![Tap::AllBut(me)],
            Wanted::Everything => Box::new(|_| true),
            Wanted::Program(id) if is_call(id) => return Vec::new(),
            Wanted::Program(id) => match self.0.get(&id) {
                // What was opened from the desktop is not what a folder's window plays, call or not.
                Some(program) if brings_call(id) || program.name == DESKTOP => {
                    let name = program.name.clone();
                    Box::new(move |one| {
                        one.name == name && (one.id == id || self.above(one).any(|above| above.id == id))
                    })
                }
                _ => return vec![Tap::Only(id)],
            },
        };
        let mut chosen: Vec<&Program> = heard().iter().filter_map(|id| self.0.get(id)).collect();
        chosen.retain(|one| one.name != DESKTOP && !is_call(one.id) && !brings_call(one.id) && among(one));
        chosen.sort_by_key(|one| one.id);
        chosen.dedup_by_key(|one| one.id);
        // One that comes along with another would be heard twice.
        let alone = |one: &&&Program| !self.above(one).any(|above| chosen.iter().any(|other| other.id == above.id));
        chosen.iter().filter(alone).map(|one| Tap::Only(one.id)).collect()
    }
}

fn started(id: u32) -> Option<u64> {
    let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: the times outlive the call, and the handle is closed once.
    unsafe {
        let program = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
        let read = GetProcessTimes(program, &mut created, &mut exited, &mut kernel, &mut user);
        let _ = CloseHandle(program);
        read.ok()?;
    }
    Some(u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime))
}

/// The programs that have a place in Windows' volume mixer, on any speakers. This thread must have started COM.
pub(crate) fn heard() -> Result<Vec<u32>> {
    let mut programs = Vec::new();
    // SAFETY: plain calls on objects that are held for as long.
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let speakers = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for index in 0..speakers.GetCount()? {
            // Speakers may be unplugged meanwhile.
            let Ok(manager) =
                speakers.Item(index).and_then(|one| one.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None))
            else {
                continue;
            };
            let Ok(sessions) = manager.GetSessionEnumerator() else { continue };
            for index in 0..sessions.GetCount().unwrap_or(0) {
                let Ok(session) = sessions.GetSession(index).and_then(|one| one.cast::<IAudioSessionControl2>()) else {
                    continue;
                };
                if session.GetState().is_ok_and(|state| state == AudioSessionStateExpired) {
                    continue;
                }
                // Windows' own sounds belong to number 0.
                programs.extend(session.GetProcessId().ok().filter(|id| *id != 0));
            }
        }
    }
    Ok(programs)
}

/// Whether this is the window of a program for calls, whose sound is never shared.
pub fn is_for_calls(source: &Source) -> bool {
    let Source::Window { handle, .. } = source else { return false };
    let Ok(programs) = Programs::running() else { return false };
    programs.0.get(&program_of(*handle)).is_some_and(|program| programs.for_calls(program))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: u32 = 100;

    /// Number, parent, name and when it started.
    fn programs(list: &[(u32, u32, &str, u64)]) -> Programs {
        let program = |(id, parent, name, started): &(u32, u32, &str, u64)| Program {
            id: *id,
            parent: *parent,
            name: (*name).to_owned(),
            started: *started,
        };
        Programs::new(list.iter().map(program))
    }

    /// A desktop with Earlybird, a shop that opened a game, and a browser.
    const DESK: [(u32, u32, &str, u64); 6] = [
        (10, 2, "explorer.exe", 1),
        (ME, 10, "earlybird.exe", 5),
        (20, 10, "steam.exe", 3),
        (21, 20, "game.exe", 9),
        (30, 10, "chrome.exe", 4),
        (31, 30, "chrome.exe", 4),
    ];

    fn with(more: &[(u32, u32, &str, u64)]) -> Programs {
        programs(&[&DESK, more].concat())
    }

    #[test]
    fn without_other_calls_a_screen_comes_with_all_but_ours() {
        let heard = || panic!("there is no need to look");
        assert_eq!(with(&[]).taps(Wanted::Everything, ME, heard), [Tap::AllBut(ME)]);
    }

    #[test]
    fn a_screen_leaves_out_other_calls() {
        let discord = [(40, 7, "discord.exe", 2), (41, 40, "discord.exe", 2)];
        let taps = with(&discord).taps(Wanted::Everything, ME, || vec![41, 21, ME, 31, 10, 21, 999]);
        assert_eq!(taps, [Tap::Only(21), Tap::Only(31)]);
    }

    #[test]
    fn a_program_that_comes_with_another_is_heard_once() {
        let discord = [(40, 7, "discord.exe", 2)];
        let taps = with(&discord).taps(Wanted::Everything, ME, || vec![20, 21, 31, 30]);
        assert_eq!(taps, [Tap::Only(20), Tap::Only(30)]);
    }

    #[test]
    fn a_call_in_a_web_view_is_a_call() {
        let teams = [(50, 10, "ms-teams.exe", 2), (51, 50, WEB_VIEW, 2), (52, 51, WEB_VIEW, 2)];
        let widget = [(60, 10, "weather.exe", 2), (61, 60, WEB_VIEW, 2)];
        let taps = with(&[&teams[..], &widget].concat()).taps(Wanted::Everything, ME, || vec![52, 61]);
        assert_eq!(taps, [Tap::Only(61)]);
    }

    #[test]
    fn a_game_comes_with_its_own_sound() {
        let discord = [(40, 7, "discord.exe", 2), (42, 40, "launched.exe", 8)];
        let heard = || panic!("there is no need to look");
        assert_eq!(with(&discord).taps(Wanted::Program(21), ME, heard), [Tap::Only(21)]);
        // Also one that was opened from inside a program for calls.
        assert_eq!(with(&discord).taps(Wanted::Program(42), ME, heard), [Tap::Only(42)]);
    }

    /// Windows counts Earlybird as a part of the desktop that it was opened from.
    #[test]
    fn a_folders_window_does_not_bring_the_call_along() {
        assert_eq!(with(&[]).taps(Wanted::Program(10), ME, || vec![ME, 21, 31, 10]), []);
        // Nor what else was opened from there, when Earlybird was not.
        let elsewhere = programs(&[(10, 2, "explorer.exe", 1), (21, 10, "game.exe", 3), (ME, 7, "earlybird.exe", 5)]);
        assert_eq!(elsewhere.taps(Wanted::Program(10), ME, || vec![21]), []);
    }

    #[test]
    fn a_program_that_opened_a_call_keeps_its_own_sound() {
        let shop = [(70, 10, "shop.exe", 2), (71, 70, "shop.exe", 2), (72, 70, "discord.exe", 3)];
        assert_eq!(with(&shop).taps(Wanted::Program(70), ME, || vec![71, 72, 21]), [Tap::Only(71)]);
    }

    #[test]
    fn a_call_shares_no_sound() {
        let discord = [(40, 7, "discord.exe", 2)];
        assert_eq!(with(&discord).taps(Wanted::Program(40), ME, || vec![40]), []);
        assert_eq!(with(&[]).taps(Wanted::Program(ME), ME, || vec![ME]), []);
    }

    /// The program that started Discord is gone, and a game has its number now.
    #[test]
    fn a_number_used_again_does_not_silence_a_game() {
        let again = [(80, 10, "game2.exe", 50), (40, 80, "discord.exe", 2)];
        let heard = || panic!("there is no need to look");
        assert_eq!(with(&again).taps(Wanted::Program(80), ME, heard), [Tap::Only(80)]);
    }

    #[test]
    fn parents_in_a_circle_end() {
        let circle = programs(&[(1, 2, "a.exe", 0), (2, 1, "b.exe", 0), (ME, 1, "earlybird.exe", 0)]);
        assert_eq!(circle.taps(Wanted::Program(2), ME, Vec::new), []);
    }

    #[test]
    fn what_runs_here_can_be_listed() {
        let programs = Programs::running().unwrap();
        let us = &programs.0[&std::process::id()];
        assert!(us.name.ends_with(".exe") && us.started > 0, "{us:?}");
        assert!(programs.parent(us).is_some(), "whatever runs the test is still there");
    }
}
