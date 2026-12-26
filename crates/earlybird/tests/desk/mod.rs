//! Opens copies of the app and uses them as a person would: finding things by what they are called, clicking, typing
//! and taking pictures of the window. The copies keep to a folder of their own and to this computer. They are built
//! with the `driver` feature, so they never open a microphone or look at the screen.
#![allow(dead_code)] // Each test uses some of it.

use std::cell::{Cell, RefCell};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::rc::Rc;
use std::time::{Duration, Instant};

use serde_json::Value;
use tempfile::TempDir;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    GetDC, GetDIBits, ReleaseDC, SelectObject,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClientRect, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WA_ACTIVE,
    WM_ACTIVATE, WM_CHAR,
};
use windows::core::BOOL;

/// Waits until something has happened.
pub fn until(what: &str, mut happened: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !happened() {
        assert!(Instant::now() < deadline, "never happened: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
    println!("ok   {what}");
}

pub fn pause(milliseconds: u64) {
    std::thread::sleep(Duration::from_millis(milliseconds));
}

/// Something found in a window: where it is, and what it is called.
#[derive(Default)]
pub struct Found {
    pub label: String,
    /// What is written in it, if that is what it is for.
    pub value: String,
    /// Whether it is on screen, and not scrolled away.
    pub visible: bool,
    /// Whether it is the one chosen, or switched on.
    pub checked: bool,
    /// Whether it has the keyboard.
    pub focused: bool,
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

/// One running copy of the app. It is closed when this is dropped.
pub struct Desk {
    name: String,
    size: (u32, u32),
    pipe: RefCell<BufReader<File>>,
    address: String,
    process: RefCell<Child>,
    pub pictures: PathBuf,
    taken: Cell<u32>,
    data: Rc<TempDir>,
}

/// The way to a copy's window, once that is open.
fn connect(name: &str, pipe: &str) -> BufReader<File> {
    let mut opened = None;
    until(&format!("{name}'s window opens"), || {
        opened = OpenOptions::new().read(true).write(true).open(format!(r"\\.\pipe\{pipe}")).ok();
        opened.is_some()
    });
    BufReader::new(opened.unwrap())
}

impl Desk {
    /// Opens a copy, with a window of `size`. Its pictures go to `target/tmp/<test>/<name>-…png`.
    pub fn open(test: &str, name: &str, size: (u32, u32), settings: &[(&str, String)]) -> Self {
        Self::open_with(Rc::new(TempDir::new().unwrap()), test, name, size, settings)
    }

    /// The same, but with what an earlier copy kept.
    pub fn open_with(data: Rc<TempDir>, test: &str, name: &str, size: (u32, u32), settings: &[(&str, String)]) -> Self {
        Self::start(Path::new(env!("CARGO_BIN_EXE_earlybird")), data, test, name, size, settings)
    }

    /// The same, but it says itself how large its window is.
    pub fn open_as_it_was(data: Rc<TempDir>, test: &str, name: &str) -> Self {
        Self::open_with(data, test, name, (0, 0), &[])
    }

    /// The same as `open`, but of a copy of the program somewhere else.
    pub fn open_program(program: &Path, test: &str, name: &str, size: (u32, u32), settings: &[(&str, String)]) -> Self {
        Self::start(program, Rc::new(TempDir::new().unwrap()), test, name, size, settings)
    }

    /// The same as `open_with`, but as Windows starts it when someone signs in.
    pub fn open_hidden(data: Rc<TempDir>, test: &str, name: &str, size: (u32, u32)) -> Self {
        Self::start_with(Path::new(env!("CARGO_BIN_EXE_earlybird")), &["--hidden"], data, test, name, size, &[])
    }

    /// Where it keeps its things.
    pub fn data(&self) -> &Path {
        self.data.path()
    }

    fn start(
        program: &Path,
        data: Rc<TempDir>,
        test: &str,
        name: &str,
        size: (u32, u32),
        settings: &[(&str, String)],
    ) -> Self {
        Self::start_with(program, &[], data, test, name, size, settings)
    }

    fn start_with(
        program: &Path,
        words: &[&str],
        data: Rc<TempDir>,
        test: &str,
        name: &str,
        size: (u32, u32),
        settings: &[(&str, String)],
    ) -> Self {
        let pictures = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
        std::fs::create_dir_all(&pictures).unwrap();
        let log = File::create(pictures.join(format!("{name}.log"))).unwrap();
        let pipe = format!("earlybird-{test}-{name}-{}", std::process::id());
        let fixed = (size != (0, 0)).then(|| ("GPUI_KIT_DRIVER_SIZE", format!("{}x{}", size.0, size.1)));
        let process = Command::new(program)
            .args(words)
            .env("EARLYBIRD_DATA_DIR", data.path())
            .env("EARLYBIRD_LOCAL_ONLY", "1")
            // Most tests are about what is in the list of places. In Simple it only comes when asked for.
            .env("EARLYBIRD_LIST", "kept")
            .env("GPUI_KIT_DRIVER", format!("socket:{pipe}"))
            .envs(fixed)
            .envs(settings.iter().map(|(key, value)| (key, value)))
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .unwrap();
        let opened = connect(name, &pipe);
        Self {
            name: name.to_owned(),
            size,
            pipe: RefCell::new(opened),
            address: pipe,
            process: RefCell::new(process),
            pictures,
            taken: Cell::new(0),
            data,
        }
    }

    /// Goes on with the copy that this one started in its place before it closed.
    pub fn reopened(&self) {
        until(&format!("{} closes", self.name), || self.ended());
        *self.pipe.borrow_mut() = connect(&self.name, &self.address);
    }

    /// Closes such a copy, and waits until its program is no longer in use.
    pub fn quit_and_free(&self, program: &Path) {
        let _ = self.ask("quit");
        until(&format!("{} closes", self.name), || std::fs::remove_file(program).is_ok());
    }

    /// Closes it, and gives what it kept.
    pub fn close(self) -> Rc<TempDir> {
        self.data.clone()
    }

    fn ask(&self, command: &str) -> std::io::Result<Value> {
        let mut pipe = self.pipe.borrow_mut();
        pipe.get_mut().write_all(format!("{command}\n").as_bytes())?;
        let mut line = String::new();
        pipe.read_line(&mut line)?;
        Ok(serde_json::from_str(&line)?)
    }

    /// Has the copy do something, which must work.
    pub fn tell(&self, command: &str) -> Value {
        let reply = self.ask(command).unwrap_or_else(|error| panic!("{} is gone: {command}: {error}", self.name));
        assert_eq!(reply["ok"], true, "{}: {command}: {reply}", self.name);
        reply
    }

    pub fn select(&self, selector: &str) -> Vec<Found> {
        let reply = self.ask(&format!("find {selector}")).unwrap();
        let elements = reply["elements"].as_array().cloned().unwrap_or_default();
        let found = |element: &Value| {
            let side = |name| element["bounds"][name].as_f64().unwrap();
            Found {
                label: element["label"].as_str().unwrap_or_default().to_owned(),
                value: element["value"].as_str().unwrap_or_default().to_owned(),
                visible: element["visible"] == true,
                checked: element["checked"] == true,
                focused: element["focused"] == true,
                left: side("x"),
                top: side("y"),
                width: side("width"),
                height: side("height"),
            }
        };
        elements.iter().map(found).collect()
    }

    /// What has this id.
    pub fn part(&self, id: &str) -> Option<Found> {
        self.select(&format!("id:{id}")).pop()
    }

    /// What is called exactly this.
    pub fn called(&self, label: &str) -> Option<Found> {
        self.select(&format!("label:{}", Value::from(label))).pop()
    }

    /// Whether something is called exactly this.
    pub fn shows(&self, label: &str) -> bool {
        !self.select(&format!("label:{}", Value::from(label))).is_empty()
    }

    /// Whether someone is listed below the others, with those who are away.
    pub fn sees_away(&self, name: &str, others: &str) -> bool {
        let top =
            |name| self.select(&format!("label:{}", Value::from(format!("Member {name}")))).pop().map(|it| it.top);
        top(name).zip(top(others)).is_some_and(|(name, others)| name > others)
    }

    /// Whether the copy has written this to its log.
    pub fn said(&self, text: &str) -> bool {
        self.log().contains(text)
    }

    /// How many times it has.
    pub fn said_times(&self, text: &str) -> usize {
        self.log().matches(text).count()
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.pictures.join(format!("{}.log", self.name))).unwrap_or_default()
    }

    /// The columns and views it has drawn so far, one after another.
    pub fn drawn(&self) -> Vec<String> {
        self.log().lines().filter_map(|line| line.strip_prefix("drew: ")).map(str::to_owned).collect()
    }

    /// How often its windows have come to the front or gone from there.
    pub fn turned(&self) -> usize {
        self.log().lines().filter(|line| line.starts_with("turned: ")).count()
    }

    pub fn click(&self, label: &str) {
        self.tell(&format!("click label:{}", Value::from(label)));
    }

    /// Clicks a part of the way across something, from 0 to 1.
    pub fn click_across(&self, label: &str, across: f64) {
        let found = self.called(label).unwrap_or_else(|| panic!("{} does not show {label}", self.name));
        self.tell(&format!("click {} {}", found.left + found.width * across, found.top + found.height / 2.));
    }

    /// Turns the wheel over something, by so many pixels.
    pub fn scroll(&self, label: &str, down: i32) {
        self.tell(&format!("scroll label:{} 0 {}", Value::from(label), -down));
    }

    /// Clicks it if it is still there, or the first of them if there are several.
    pub fn try_click(&self, label: &str) {
        let _ = self.ask(&format!("click label:{} nth=0", Value::from(label)));
    }

    /// What is in the message box.
    pub fn half_written(&self) -> String {
        self.select("role:multilinetextinput").pop().map_or_else(String::new, |found| found.value)
    }

    /// Clicks what has this id.
    pub fn press(&self, id: &str) {
        self.tell(&format!("click id:{id}"));
    }

    pub fn write(&self, text: &str) {
        self.tell(&format!("type {text}"));
    }

    /// Writes as somebody at the keyboard does: letters come from Windows, one after another. `write` has the whole
    /// window drawn again for each of them.
    pub fn write_by_hand(&self, text: &str) {
        let window = self.window("Earlybird");
        for letter in text.encode_utf16() {
            unsafe { PostMessageW(Some(window), WM_CHAR, WPARAM(letter.into()), LPARAM(0)) }.unwrap();
            pause(40);
        }
    }

    pub fn key(&self, keys: &str) {
        self.tell(&format!("key {keys}"));
    }

    pub fn resize(&mut self, size: (u32, u32)) {
        self.tell(&format!("resize {} {}", size.0, size.1));
        self.size = size;
    }

    /// Takes a picture of the window, to be looked at later.
    pub fn picture(&self, name: &str) -> Shot {
        self.taken.set(self.taken.get() + 1);
        let path = self.pictures.join(format!("{}-{:02}-{name}.png", self.name, self.taken.get()));
        self.tell(&format!("screenshot {}", path.display()));
        let picture = image::open(&path).unwrap().to_rgb8();
        Shot { scale: f64::from(picture.width()) / self.shape().0, picture }
    }

    /// The same, but of any window of this copy and as Windows shows it, with what the graphics card draws into it by
    /// itself. There is nothing but that window in it, whatever covers it.
    pub fn photo(&self, window: HWND, name: &str) -> Shot {
        let (mut area, mut pixels) = (RECT::default(), Vec::new());
        // SAFETY: plain calls, with a buffer as large as they are told. All that is made is let go of.
        unsafe {
            GetClientRect(window, &mut area).unwrap();
            let screen = GetDC(None);
            let context = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, area.right, area.bottom);
            let before = SelectObject(context, bitmap.into());
            // Only what is inside its frame (1), with what the graphics card draws (2).
            assert!(PrintWindow(window, context, PRINT_WINDOW_FLAGS(3)).as_bool());
            SelectObject(context, before);
            let header = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: area.right,
                biHeight: -area.bottom,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            };
            let mut about = BITMAPINFO { bmiHeader: header, ..Default::default() };
            pixels.resize((area.right * area.bottom * 4) as usize, 0u8);
            let to = Some(pixels.as_mut_ptr().cast());
            GetDIBits(context, bitmap, 0, area.bottom as u32, to, &mut about, DIB_RGB_COLORS);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(context);
            ReleaseDC(None, screen);
        }
        let colours = pixels.as_chunks::<4>().0.iter().flat_map(|[blue, green, red, _]| [*red, *green, *blue]);
        let picture = image::RgbImage::from_raw(area.right as u32, area.bottom as u32, colours.collect()).unwrap();
        self.taken.set(self.taken.get() + 1);
        picture.save(self.pictures.join(format!("{}-{:02}-{name}.png", self.name, self.taken.get()))).unwrap();
        Shot { scale: f64::from(picture.width()) / self.shape().0, picture }
    }

    fn open_windows(&self) -> Vec<Value> {
        self.ask("windows").ok().and_then(|reply| reply["windows"].as_array().cloned()).unwrap_or_default()
    }

    pub fn windows(&self) -> usize {
        self.open_windows().len()
    }

    /// Has the program take its window for the one in front, whatever is. Somebody may be using this PC.
    pub fn in_front(&self) {
        let window = self.window("Earlybird");
        // SAFETY: the message carries no pointers, and a window that has gone does not get it.
        unsafe { PostMessageW(Some(window), WM_ACTIVATE, WPARAM(WA_ACTIVE as usize), LPARAM(0)) }.unwrap();
        pause(200);
    }

    /// Goes on in another window. They count from 0, in the order they were opened.
    pub fn turn_to(&self, window: usize) {
        self.tell(&format!("target {}", self.open_windows()[window]["id"]));
    }

    /// Points at a message until its buttons are there, and presses one of them.
    pub fn tool(&self, message: &str, tool: &str) {
        // The list may still be moving, so keep pointing, as a hand would.
        until("its tools show", || {
            self.tell(&format!("move label:{}", Value::from(message)));
            pause(50);
            self.part(tool).is_some()
        });
        self.press(tool);
        pause(250);
    }

    /// The same for what is behind the three dots.
    pub fn more(&self, message: &str, item: &str) {
        self.tool(message, "more-of-message");
        self.choose(item);
    }

    /// Picks something from the menu that is open.
    pub fn choose(&self, item: &str) {
        let item = format!("label:{} within=popup-menu", Value::from(item));
        until("there is a menu", || !self.select(&item).is_empty());
        pause(150);
        self.tell(&format!("click {item}"));
        pause(300);
    }

    /// Clicks something with the right button, near its top left: what is in the middle may have a menu of its own.
    pub fn right_click(&self, label: &str) {
        let there = self.called(label).unwrap_or_else(|| panic!("{} does not show {label}", self.name));
        let (x, y) = (there.left + there.width.min(80.) / 2., there.top + (there.height / 2.).min(24.));
        self.tell(&format!("click {x} {y} right"));
        until("there is a menu", || self.part("popup-menu").is_some());
        pause(250);
    }

    /// The same with a message, clear of who wrote it.
    pub fn right_click_message(&self, message: &str) {
        let there = self.called(message).unwrap_or_else(|| panic!("{} does not show {message}", self.name));
        self.tell(&format!("click {} {} right", there.left + 100., there.top + there.height - 20.));
        until("there is a menu", || self.part("popup-menu").is_some());
        pause(250);
    }

    /// Whether the menu that is open has this.
    pub fn offers(&self, item: &str) -> bool {
        !self.select(&format!("label:{} within=popup-menu", Value::from(item))).is_empty()
    }

    /// Opens what is behind something in the menu that is open.
    pub fn point_at(&self, item: &str) {
        self.tell(&format!("move label:{} within=popup-menu", Value::from(item)));
        pause(400);
    }

    /// How wide and high the window is.
    pub fn shape(&self) -> (f64, f64) {
        let windows = self.open_windows();
        let window = windows.iter().find(|window| window["target"] == true).unwrap();
        (window["width"].as_f64().unwrap(), window["height"].as_f64().unwrap())
    }

    pub fn process_id(&self) -> u32 {
        self.process.borrow().id()
    }

    /// The window that Windows knows by this title. A copy can be talked to a moment before its window is shown.
    pub fn window(&self, title: &str) -> HWND {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let windows = self.windows_called(|called| called == title);
            if let [window] = windows[..] {
                return window;
            }
            assert!(Instant::now() < deadline, "{} windows are called {title}", windows.len());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The windows on the desktop with such a title.
    pub fn windows_called(&self, wanted: impl Fn(&str) -> bool) -> Vec<HWND> {
        unsafe extern "system" fn note(window: HWND, windows: LPARAM) -> BOOL {
            // SAFETY: `windows` is the list below, which outlives the enumeration.
            unsafe { (*(windows.0 as *mut Vec<HWND>)).push(window) };
            true.into()
        }
        let mut windows: Vec<HWND> = Vec::new();
        // SAFETY: plain calls, with buffers that outlive them.
        unsafe { EnumWindows(Some(note), LPARAM(&raw mut windows as isize)) }.unwrap();
        windows.retain(|window| {
            let (mut owner, mut text) = (0, [0; 64]);
            // SAFETY: as above.
            let length = unsafe {
                GetWindowThreadProcessId(*window, Some(&mut owner));
                GetWindowTextW(*window, &mut text)
            };
            let shown = unsafe { IsWindowVisible(*window) }.as_bool();
            owner == self.process_id() && shown && wanted(&String::from_utf16_lossy(&text[..length as usize]))
        });
        windows
    }

    /// Whether the copy has closed.
    pub fn ended(&self) -> bool {
        self.process.borrow_mut().try_wait().is_ok_and(|ended| ended.is_some())
    }

    /// The first page, where a name is asked for.
    pub fn go_by(&self, name: &str) {
        until(&format!("{name} is asked for a name"), || self.shows("Your name"));
        self.click("Your name");
        self.write(name);
        self.key("enter");
        until(&format!("{name} is home"), || self.shows("Create a server"));
    }

    /// Whether it is the design with the skies that is on, and not the plain one. It shows once they have a name.
    pub fn in_skies(&self) -> bool {
        self.shows("Find anything")
    }

    /// Starts a server (`add-create`), joins one (`add-join`) or brings one back (`add-saved`). In the plain design
    /// that is behind a button beside the servers, and in Skies it is at home.
    pub fn add(&self, way: &str) {
        if self.shows("Create or join") {
            self.click("Create or join");
        } else {
            if self.part("add-create").is_none() {
                self.go_home();
            }
            // One that was saved is opened from where a server is started.
            if way == "add-saved" {
                until("a server can be started", || self.part("add-create").is_some());
                self.press("add-create");
            }
        }
        until("they can choose", || self.part(way).is_some());
        self.press(way);
        pause(300);
    }

    /// Clicks whatever is there.
    pub fn click_at(&self, x: f64, y: f64) {
        self.tell(&format!("click {x} {y}"));
    }

    /// Goes home, from wherever they are. In Skies a click on the crow has the servers slide out, and two go home.
    pub fn go_home(&self) {
        if self.in_skies() {
            self.tell("click id:home count=2");
        } else {
            // A page of the settings only has the way back.
            if !self.shows("Home") {
                self.key("escape");
                until("the page has closed", || self.shows("Home"));
            }
            self.click("Home");
        }
    }

    /// Goes to a server, from wherever they are.
    pub fn go_to(&self, server: &str) {
        let server = format!("Server {server}");
        if !self.shows(&server) {
            self.go_home();
            until("it is there to go to", || self.shows(&server));
        }
        // At its top, clear of whoever is in the middle of it.
        let there = self.select(&format!("label:{}", Value::from(server))).pop().unwrap();
        self.tell(&format!("click {} {}", there.left + there.width / 2., there.top + (there.height / 2.).min(24.)));
    }

    /// Makes an invite to the server that is open, and gives its code.
    pub fn invite(&self) -> String {
        if !self.shows("Invite people") {
            self.click("Server menu");
            until("there is a menu", || self.shows("Invite people"));
        }
        self.click("Invite people");
        until("there is an invite", || self.part("invite-code").is_some());
        let code = self.part("invite-code").unwrap().label;
        self.key("escape");
        code
    }

    /// Makes a server and brings `other` to it.
    pub fn meet(&self, other: &Desk) {
        self.add("add-create");
        self.write("Friends");
        self.key("enter");
        until("there is a server", || self.shows("Voice channel Lounge"));
        pause(500);
        let code = self.invite();
        other.add("add-join");
        other.write(&code);
        other.key("enter");
        until("the other has joined", || other.shows("Voice channel Lounge"));
        pause(400);
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        // What it looked like when a test went wrong.
        if std::thread::panicking() {
            let _ =
                self.ask(&format!("screenshot {}", self.pictures.join(format!("{}-failed.png", self.name)).display()));
        }
        let _ = self.ask("quit");
        let mut process = self.process.borrow_mut();
        let deadline = Instant::now() + Duration::from_secs(8);
        while process.try_wait().is_ok_and(|ended| ended.is_none()) {
            if Instant::now() > deadline {
                println!("{} did not close by itself", self.name);
                let _ = process.kill();
                let _ = process.wait();
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// A picture of a window.
pub struct Shot {
    picture: image::RgbImage,
    scale: f64,
}

impl Shot {
    /// All of it.
    pub fn whole(&self) -> Found {
        let (width, height) = self.picture.dimensions();
        Found { width: f64::from(width) / self.scale, height: f64::from(height) / self.scale, ..Default::default() }
    }

    /// The colour at a part of the way across and down something, both from 0 to 1.
    pub fn at(&self, found: &Found, across: f64, down: f64) -> [u8; 3] {
        let x = (found.left + found.width * across) * self.scale;
        let y = (found.top + found.height * down) * self.scale;
        self.picture.get_pixel(x as u32, y as u32).0
    }
}

pub fn alike(one: [u8; 3], other: [u8; 3]) -> bool {
    one.iter().zip(other).all(|(a, b)| a.abs_diff(b) <= 12)
}
