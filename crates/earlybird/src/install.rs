//! Being a program like any other on this PC: a place of its own, an icon on the desktop and in the Start menu, and a
//! line in Windows' list of apps to remove it again. All of it is for this Windows account, so it needs no admin.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow};
use earlybird_net::Reach;
use earlybird_net::update::Version;
use gpui_kit::component::WindowExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::switch::Switch;
use gpui_kit::prelude::*;
use gpui_kit::*;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    IPersistFile,
};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, REG_SZ, REG_VALUE_TYPE, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegDeleteTreeW,
    RegGetValueW, RegSetKeyValueW,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_UserProgramFiles, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
    ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_ICONINFORMATION, MB_ICONQUESTION, MB_ICONWARNING, MB_OK, MB_YESNO, MESSAGEBOX_STYLE, MessageBoxW,
};
use windows::core::{GUID, HSTRING, Interface, PCWSTR, w};

use crate::app::Earlybird;
use crate::theme::palette;
use crate::{notices, tray};

/// What Windows starts to remove the program.
pub const REMOVE: &str = "--remove";
/// Told to a copy that takes over from one that is still closing.
pub const TAKE_OVER: &str = "--take-over";
/// Told to a copy that Windows starts by itself: it waits by the clock.
pub const HIDDEN: &str = "--hidden";
const PROGRAM: &str = "earlybird.exe";
/// What its line is called among what Windows starts.
const NAME: PCWSTR = w!("Earlybird");
/// The setting for the last version that asked whether to install it.
const ASKED: &str = "install/asked";

/// Where an installed program goes.
#[derive(Clone)]
pub struct Places {
    home: PathBuf,
    /// The icons on the desktop and in the Start menu.
    links: [PathBuf; 2],
    /// Its line in the list of apps, under the current account in the registry.
    entry: String,
    /// Where Windows looks for what to start when someone signs in, also in the registry.
    starts: String,
}

/// A text as the registry keeps it.
fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

pub fn known(id: &GUID) -> Result<PathBuf> {
    // SAFETY: Windows gives a text that is ours to free, which happens once it has been copied.
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)?;
        let text = path.to_string();
        CoTaskMemFree(Some(path.0.cast()));
        Ok(text?.into())
    }
}

impl Places {
    /// Tests have places of their own.
    pub fn new() -> Result<Self> {
        if cfg!(feature = "driver") {
            let test = std::env::var_os("EARLYBIRD_TEST_PLACES").context("tests that install say where")?;
            return Ok(Self::within(Path::new(&test)));
        }
        Ok(Self {
            home: known(&FOLDERID_UserProgramFiles)?.join("Earlybird"),
            links: [known(&FOLDERID_Desktop)?, known(&FOLDERID_Programs)?].map(|place| place.join("Earlybird.lnk")),
            entry: r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Earlybird".into(),
            starts: r"Software\Microsoft\Windows\CurrentVersion\Run".into(),
        })
    }

    fn within(folder: &Path) -> Self {
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        Self {
            home: folder.join("Programs").join("Earlybird"),
            links: ["Desktop", "Start menu"].map(|place| folder.join(place).join("Earlybird.lnk")),
            entry: format!(r"Software\EarlybirdTests\{name}"),
            starts: format!(r"Software\EarlybirdTests\{name}\Run"),
        }
    }

    pub fn program(&self) -> PathBuf {
        self.home.join(PROGRAM)
    }

    /// Whether this program is the one that is installed.
    pub fn hold(&self, program: &Path) -> bool {
        let real = |path: &Path| fs::canonicalize(path).ok();
        real(program).is_some_and(|program| Some(program) == real(&self.program()))
    }

    /// Whether Windows starts it when they sign in.
    pub fn starts_with_windows(&self) -> bool {
        // SAFETY: a plain call, with texts that outlive it.
        let found = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(&self.starts), NAME, RRF_RT_REG_SZ, None, None, None)
        };
        found == ERROR_SUCCESS
    }

    pub fn start_with_windows(&self, on: bool) -> Result<()> {
        let key = HSTRING::from(&self.starts);
        if !on {
            // SAFETY: as above. Only our own line goes.
            let gone = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, NAME) };
            return if gone == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                gone.ok().context("Windows would not change it")
            };
        }
        let units = wide(&format!("\"{}\" {HIDDEN}", self.program().display()));
        // SAFETY: Windows reads exactly what `units` holds.
        let done = unsafe {
            RegSetKeyValueW(HKEY_CURRENT_USER, &key, NAME, REG_SZ.0, Some(units.as_ptr().cast()), units.len() as u32)
        };
        done.ok().context("Windows would not start it by itself")
    }

    /// The version in the list of apps, if its program is there.
    fn installed(&self) -> Option<Version> {
        let mut text = [0u16; 64];
        let mut bytes = size_of_val(&text) as u32;
        // SAFETY: Windows writes no more than `bytes`, and ends it with a zero.
        let found = unsafe {
            let (entry, into) = (HSTRING::from(&self.entry), Some(text.as_mut_ptr().cast()));
            let name = w!("DisplayVersion");
            RegGetValueW(HKEY_CURRENT_USER, &entry, name, RRF_RT_REG_SZ, None, into, Some(&mut bytes))
        };
        let text = String::from_utf16_lossy(&text);
        let version = Version::read(text.trim_end_matches('\0'));
        version.filter(|_| found == ERROR_SUCCESS && self.program().exists())
    }

    fn note(&self, name: &str, kind: REG_VALUE_TYPE, value: &[u8]) -> Result<()> {
        // SAFETY: Windows reads exactly what `value` holds.
        let done = unsafe {
            let (entry, name) = (HSTRING::from(&self.entry), HSTRING::from(name));
            RegSetKeyValueW(HKEY_CURRENT_USER, &entry, &name, kind.0, Some(value.as_ptr().cast()), value.len() as u32)
        };
        done.ok().context("Windows would not add it to the list of apps")
    }

    /// Writes its line in the list of apps.
    fn list(&self) -> Result<()> {
        let program = self.program();
        let quoted = format!("\"{}\"", program.display());
        for (name, text) in [
            ("DisplayName", "Earlybird".to_owned()),
            ("DisplayVersion", env!("CARGO_PKG_VERSION").to_owned()),
            ("DisplayIcon", program.display().to_string()),
            ("InstallLocation", self.home.display().to_string()),
            ("UninstallString", format!("{quoted} {REMOVE}")),
        ] {
            self.note(name, REG_SZ, &wide(&text))?;
        }
        let kilobytes = fs::metadata(&program).map_or(0, |about| about.len() / 1024) as u32;
        for (name, number) in [("NoModify", 1), ("NoRepair", 1), ("EstimatedSize", kilobytes)] {
            self.note(name, REG_DWORD, &number.to_le_bytes())?;
        }
        Ok(())
    }

    /// Puts `program` in its place, with its icons. Gives where it is now.
    fn install(&self, program: &Path) -> Result<PathBuf> {
        let (new, place) = (self.home.join("earlybird.new"), self.program());
        fs::create_dir_all(&self.home).with_context(|| format!("cannot make {}", self.home.display()))?;
        fs::write(&new, fs::read(program)?).with_context(|| format!("cannot write {}", new.display()))?;
        put_in_place(&new, &place)?;
        for link in &self.links {
            fs::create_dir_all(link.parent().context("an icon goes in a folder")?)?;
            make_link(link, &place)?;
        }
        self.list()?;
        Ok(place)
    }

    /// Takes away all that `install` left. What the program keeps, such as messages, is somewhere else and stays.
    fn remove(&self) -> Result<()> {
        // A program that runs cannot be deleted, and this may be that one. It can be moved out of the way, to where
        // Windows clears up.
        let away = std::env::temp_dir().join(format!("earlybird-removed-{}.exe", std::process::id()));
        let program = self.program();
        if program.exists() && fs::remove_file(&program).is_err() {
            fs::rename(&program, away).context("its program is in use")?;
        }
        for link in &self.links {
            let _ = fs::remove_file(link);
        }
        for left in ["old", "new"] {
            let _ = fs::remove_file(program.with_extension(left));
        }
        let _ = self.start_with_windows(false);
        // Only if there is nothing else in it.
        let _ = fs::remove_dir(&self.home);
        // SAFETY: the name is one of our own.
        let gone = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&self.entry)) };
        gone.ok().context("Windows would not take it off the list of apps")
    }
}

/// Makes an icon that starts `program`. In a thread of its own, as Windows wants to know how a thread will be used.
fn make_link(at: &Path, program: &Path) -> Result<()> {
    let make = || -> Result<()> {
        // SAFETY: COM is started before it is used, and everything made with it is gone before it stops.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let made = (|| -> windows::core::Result<()> {
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                let path = HSTRING::from(program);
                link.SetPath(&path)?;
                link.SetIconLocation(&path, 0)?;
                link.SetWorkingDirectory(&HSTRING::from(program.parent().unwrap_or(program)))?;
                link.cast::<IPersistFile>()?.Save(&HSTRING::from(at), true)
            })();
            CoUninitialize();
            made.with_context(|| format!("cannot make {}", at.display()))
        }
    };
    std::thread::scope(|scope| scope.spawn(make).join()).map_err(|_| anyhow!("making an icon failed"))?
}

/// Puts `new` where `program` is. That may be running: Windows lets it be renamed then, though not written over.
pub fn put_in_place(new: &Path, program: &Path) -> Result<()> {
    let old = program.with_extension("old");
    if program.exists() {
        fs::rename(program, &old).context("cannot move the old version out of the way")?;
    }
    if let Err(error) = fs::rename(new, program) {
        let _ = fs::rename(&old, program);
        return Err(error).context("cannot put the new version in its place");
    }
    Ok(())
}

/// Puts `new` where `program` is and starts it. If Windows will not have it, everything is as it was.
pub fn change_to(new: &Path, program: &Path, start: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    let placed = put_in_place(new, program);
    let changed = placed.and_then(|()| {
        start(program).inspect_err(|_| {
            let _ = fs::rename(program, new);
            let _ = fs::rename(program.with_extension("old"), program);
        })
    });
    if changed.is_err() {
        let _ = fs::remove_file(new);
    }
    changed
}

/// Starts a copy that waits for this one to close.
pub fn hand_over(program: &Path) -> Result<()> {
    Command::new(program).arg(TAKE_OVER).spawn().context("the new version would not start")?;
    Ok(())
}

/// Waits for the copy that started us to close, but not forever.
pub fn take_over(data: &Path) {
    let free = || fs::File::create(data.join("lock")).is_ok_and(|lock| lock.try_lock().is_ok());
    let tries = std::iter::repeat_with(free).take(150);
    let _ = tries
        .inspect(|free| {
            if !free {
                std::thread::sleep(Duration::from_millis(100))
            }
        })
        .any(|free| free);
    if cfg!(feature = "driver") {
        // What tests talk to is only let go of a moment later.
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// Clears up after an update, and corrects the version in the list of apps. Waits a little, so not for the thread that
/// draws.
pub fn tidy() {
    let Ok(program) = std::env::current_exe() else { return };
    // Half a download, if it was closed during one.
    let _ = fs::remove_file(program.with_extension("new"));
    let old = program.with_extension("old");
    let gone = || !old.exists() || fs::remove_file(&old).is_ok();
    let _ = std::iter::repeat_with(gone).take(50).any(|gone| {
        if !gone {
            std::thread::sleep(Duration::from_millis(200));
        }
        gone
    });
    if let Ok(places) = Places::new()
        && places.hold(&program)
        && places.installed() != Some(Version::ours())
    {
        let _ = places.list();
    }
}

fn say(text: &str, style: MESSAGEBOX_STYLE) -> bool {
    // SAFETY: both texts live until it closes.
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("Earlybird"), style) == IDYES }
}

/// What Windows starts from its list of apps.
pub fn remove_for_good(data: &Path) {
    let open = if tray::runs(data) { "Earlybird is still running. This closes it.\n\n" } else { "" };
    let about = "Your identity, servers and messages stay on this PC.";
    if !say(&format!("Remove Earlybird from this PC?\n\n{open}{about}"), MB_YESNO | MB_ICONQUESTION) {
        return;
    }
    if tray::runs(data) && !tray::end_other(data) {
        say(
            "Earlybird did not close. Right-click the crow by the clock to quit, then try again.",
            MB_OK | MB_ICONWARNING,
        );
        return;
    }
    if !cfg!(feature = "driver") {
        notices::forget();
    }
    match Places::new().and_then(|places| places.remove()) {
        Ok(()) => {
            let kept = data.display();
            let text =
                format!("Earlybird is removed.\n\nWhat it kept is still in {kept}. Delete that yourself if you want.");
            say(&text, MB_OK | MB_ICONINFORMATION)
        }
        Err(error) => say(&format!("That did not work: {error:#}."), MB_OK | MB_ICONWARNING),
    };
}

/// Where it is installed, if this copy is that one.
pub fn installed_here() -> Option<Places> {
    let places = Places::new().ok()?;
    places.hold(&std::env::current_exe().ok()?).then_some(places)
}

/// The places to install to, if this copy is not the installed one, or older than that.
pub fn could(reach: Reach) -> Option<Places> {
    let real = !cfg!(debug_assertions) && reach == Reach::Internet;
    if !real && !cfg!(feature = "driver") {
        return None;
    }
    let (places, program) = (Places::new().ok()?, std::env::current_exe().ok()?);
    let newer = places.installed().is_none_or(|there| there < Version::ours());
    (!places.hold(&program) && newer).then_some(places)
}

/// Whether to ask now: once for each version.
pub fn should_ask(app: &Earlybird) -> bool {
    app.client.node().setting(ASKED).is_none_or(|asked| asked != env!("CARGO_PKG_VERSION"))
        && could(app.reach).is_some()
}

struct Offer {
    places: Places,
    /// Whether an older version is there already.
    again: bool,
    /// Whether Windows is to start it.
    with_windows: bool,
    busy: bool,
    problem: Option<SharedString>,
}

pub fn offer(app: &mut Earlybird, window: &mut Window, cx: &mut Context<Earlybird>) {
    let _ = app.client.node().set_setting(ASKED, env!("CARGO_PKG_VERSION"));
    let Some(places) = could(app.reach) else { return };
    let again = places.installed().is_some();
    let offer =
        cx.new(|_| Offer { with_windows: places.starts_with_windows(), places, again, busy: false, problem: None });
    window.open_dialog(cx, move |dialog, _, _| dialog.title("Install Earlybird?").w(px(440.)).child(offer.clone()));
}

impl Offer {
    fn install(&mut self, cx: &mut Context<Self>) {
        self.busy = true;
        cx.notify();
        let (places, with_windows) = (self.places.clone(), self.with_windows);
        let work = cx.background_executor().spawn(async move {
            let installed = places.install(&std::env::current_exe()?)?;
            places.start_with_windows(with_windows)?;
            hand_over(&installed)
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(()) => cx.quit(),
                Err(error) => {
                    this.busy = false;
                    this.problem = Some(format!("That did not work: {error:#}.").into());
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

impl Render for Offer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let about = match self.again {
            true => "An older version is installed on this PC. This one takes its place. Everything you have stays.",
            false => {
                "It gets a place of its own, with an icon on your desktop and in the Start menu. You can then delete the \
                 file you downloaded."
            }
        };
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(div().text_color(p.secondary).child(about))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        Switch::new("start-with-windows")
                            .checked(self.with_windows)
                            .accessibility_label("Start with Windows")
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                this.with_windows = *on;
                                cx.notify();
                            })),
                    )
                    .child("Start with Windows, out of sight by the clock"),
            )
            .children(self.problem.clone().map(|problem| div().text_color(p.danger).child(problem)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("not-now")
                            .ghost()
                            .label("Not now")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("install")
                            .primary()
                            .label("Install")
                            .loading(self.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.install(cx))),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use anyhow::bail;

    use super::{Places, Version, change_to, put_in_place};

    #[test]
    fn a_program_is_installed_updated_and_removed() {
        let folder = tempfile::tempdir().unwrap();
        let (places, download) = (Places::within(folder.path()), folder.path().join("download.exe"));
        fs::write(&download, "one").unwrap();
        assert!(places.installed().is_none());
        let program = places.install(&download).unwrap();
        assert_eq!((fs::read(&program).unwrap().as_slice(), places.installed()), (&b"one"[..], Some(Version::ours())));
        assert!(places.links.iter().all(|link| link.exists()));
        assert!(places.hold(&program) && !places.hold(&download));

        // Over what is there, even while it is in use.
        fs::write(&download, "two").unwrap();
        places.install(&download).unwrap();
        assert_eq!(fs::read(&program).unwrap(), b"two");
        assert_eq!(fs::read(program.with_extension("old")).unwrap(), b"one");

        // Off until asked for, and gone with the rest.
        assert!(!places.starts_with_windows());
        places.start_with_windows(false).unwrap();
        places.start_with_windows(true).unwrap();
        assert!(places.starts_with_windows());

        places.remove().unwrap();
        assert!(!places.starts_with_windows());
        assert!(!places.home.exists() && places.links.iter().all(|link| !link.exists()));
        assert!(places.installed().is_none() && places.remove().is_err(), "nothing is left to remove");
    }

    #[test]
    fn an_update_that_cannot_be_placed_leaves_the_old_one() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("earlybird.exe");
        fs::write(&program, "old").unwrap();
        assert!(put_in_place(&folder.path().join("missing"), &program).is_err());
        assert_eq!(fs::read(&program).unwrap(), b"old");
    }

    #[test]
    fn an_update_that_does_not_start_is_taken_back() {
        let folder = tempfile::tempdir().unwrap();
        let (program, new) = (folder.path().join("earlybird.exe"), folder.path().join("earlybird.new"));
        let is = |path: &std::path::Path, text: &str| fs::read_to_string(path).is_ok_and(|there| there == text);
        fs::write(&program, "old").unwrap();
        fs::write(&new, "new").unwrap();
        let refused = change_to(&new, &program, |started| {
            assert!(is(started, "new"));
            bail!("Windows blocked it")
        });
        assert_eq!(refused.unwrap_err().to_string(), "Windows blocked it");
        assert!(is(&program, "old") && !new.exists() && !program.with_extension("old").exists());

        fs::write(&new, "new").unwrap();
        change_to(&new, &program, |_| Ok(())).unwrap();
        assert!(is(&program, "new") && is(&program.with_extension("old"), "old"));
    }
}
