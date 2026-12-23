//! What someone is doing on this PC, for those who choose to show it: the game that is open and the music that plays.

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager, GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::PWSTR;

use crate::mf::Media;
use crate::sources::{Source, program_of, sources};

/// Folders that game shops install into: the game's own folder comes right after.
const SHELVES: [&str; 8] = [
    "\\steamapps\\common\\",
    "\\epic games\\",
    "\\riot games\\",
    "\\xboxgames\\",
    "\\gog games\\",
    "\\gog galaxy\\games\\",
    "\\ubisoft game launcher\\games\\",
    "\\ea games\\",
];
/// What is found there that is not a game.
const NOT_GAMES: [&str; 8] = [
    "launcher",
    "directxredist",
    "riot client",
    "wallpaper_engine",
    "steamvr",
    "steamworks shared",
    "epic online services",
    "steamlinuxruntime",
];

/// The game that is open, by the folder it is installed in.
pub fn game() -> Option<String> {
    // Front-most first.
    sources().into_iter().find_map(|source| match source {
        Source::Window { handle, title, .. } => game_at(&program_path(program_of(handle))?, &title),
        _ => None,
    })
}

fn program_path(process: u32) -> Option<String> {
    let mut path = [0u16; 1024];
    let mut length = path.len() as u32;
    // SAFETY: the buffer is as long as we say, and the handle is closed once.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let read = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut length);
        let _ = CloseHandle(handle);
        read.ok()?;
    }
    Some(String::from_utf16_lossy(&path[..length as usize]))
}

fn game_at(path: &str, title: &str) -> Option<String> {
    // Letters keep their places this way, unlike with full lower case.
    let small = path.to_ascii_lowercase();
    if small.ends_with("\\javaw.exe") && title.starts_with("Minecraft") {
        return Some("Minecraft".into());
    }
    if small.ends_with("\\robloxplayerbeta.exe") {
        return Some("Roblox".into());
    }
    let start = SHELVES.iter().find_map(|shelf| Some(small.find(shelf)? + shelf.len()))?;
    let (folder, _) = path[start..].split_once('\\')?;
    let small = folder.to_ascii_lowercase();
    (!NOT_GAMES.iter().any(|not| small.starts_with(not))).then(|| folder.to_owned())
}

/// The song that plays, with who it is by. Web browsers are left out: what they play may be anything.
pub fn music() -> Option<String> {
    let _media = Media::start().ok()?;
    let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync().ok()?.join().ok()?;
    manager.GetSessions().ok()?.into_iter().find_map(|session| {
        let program = session.SourceAppUserModelId().ok()?.to_string();
        let status = session.GetPlaybackInfo().ok()?.PlaybackStatus().ok()?;
        if status != GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing || !plays_music(&program) {
            return None;
        }
        let song = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
        let (title, artist) = (song.Title().ok()?.to_string(), song.Artist().ok()?.to_string());
        match (title.trim(), artist.trim()) {
            ("", _) => None,
            (title, "") => Some(title.to_owned()),
            (title, artist) => Some(format!("{title} by {artist}")),
        }
    })
}

/// Only programs known to play music.
fn plays_music(program: &str) -> bool {
    let small = program.to_ascii_lowercase();
    let players = [
        "spotify",
        "applemusic",
        "itunes",
        "tidal",
        "deezer",
        "zunemusic",
        "foobar2000",
        "musicbee",
        "winamp",
        "aimp",
        "amazonmusic",
        "amazon music",
        "qobuz",
        "youtube music",
        "youtubemusic",
    ];
    players.iter().any(|player| small.contains(player))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_are_known_by_their_folder() {
        let game = |path: &str| game_at(path, "a window");
        let steam = r"D:\SteamLibrary\steamapps\common\Deep Rock Galactic\FSD\Binaries\Win64\FSD-Win64-Shipping.exe";
        assert_eq!(game(steam).as_deref(), Some("Deep Rock Galactic"));
        assert_eq!(game(r"C:\Program Files\Epic Games\RocketLeague\x.exe").as_deref(), Some("RocketLeague"));
        assert_eq!(game(r"C:\Program Files (x86)\Epic Games\Launcher\Portal\x.exe"), None);
        assert_eq!(game(r"C:\Program Files (x86)\Steam\steamapps\common\wallpaper_engine\wallpaper32.exe"), None);
        assert_eq!(game(r"C:\Users\someone\secret project\report.exe"), None);
        assert_eq!(game(r"C:\é\XboxGames\Forza é\Content\x.exe").as_deref(), Some("Forza é"));
        let java = r"C:\Program Files\Java\bin\javaw.exe";
        assert_eq!(game_at(java, "Minecraft 1.21").as_deref(), Some("Minecraft"));
        assert_eq!(game_at(java, "Tax returns"), None);
    }

    #[test]
    fn browsers_are_not_music() {
        assert!(plays_music("Spotify.exe") && plays_music("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"));
        assert!(!plays_music("Chrome") && !plays_music("MSEdge") && !plays_music("308046B0AF4A39CB"));
    }
}
