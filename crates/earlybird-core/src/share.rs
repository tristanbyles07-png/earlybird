//! Folders and files people hand each other. They stay where they are, on the computer of whoever shares them; the
//! message holds a card with their name and size. Whoever may read the message can fetch them from there, however large.

use std::collections::HashSet;
use std::fmt;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Seek, SeekFrom};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail, ensure};
use data_encoding::BASE32_NOPAD;
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    FILE_ALLOCATION_INFO, FILE_FLAG_SEQUENTIAL_SCAN, FileAllocationInfo, GetDiskFreeSpaceExW,
    SetFileInformationByHandle,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_Downloads, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
use windows::core::HSTRING;

/// The hash of the list of what is in it, so nobody can hand over something else.
pub type ShareId = [u8; 32];

/// Files and folders in one, and the size of the list of them.
const MAX_ENTRIES: usize = 1_000_000;
pub const MAX_CONTENTS_BYTES: usize = 256 * 1024 * 1024;
/// What Windows allows in one name, and in a whole path.
const MAX_NAME: usize = 255;
const MAX_PATH: usize = 30_000;
/// Ends the name of a file that has not arrived entirely.
pub const PART: &str = ".earlybird-part";
/// How many of the things left out are listed.
const MAX_LISTED: usize = 100;

/// The card, as it stands in a message: `<d:id:bytes:files:name>`, or `<f:…>` for a file by itself.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Shared {
    pub id: ShareId,
    pub folder: bool,
    pub name: String,
    pub bytes: u64,
    pub files: u64,
}

impl fmt::Display for Shared {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mark = if self.folder { 'd' } else { 'f' };
        let id = BASE32_NOPAD.encode(&self.id).to_lowercase();
        // Names cannot have a `>` in them, nor a `:`.
        write!(f, "<{mark}:{id}:{}:{}:{}>", self.bytes, self.files, self.name)
    }
}

impl Shared {
    /// Reads one that `text` is, from start to end.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.strip_prefix('<')?.strip_suffix('>')?.split(':');
        let folder = match parts.next()? {
            "d" => true,
            "f" => false,
            _ => return None,
        };
        let id = BASE32_NOPAD.decode(parts.next()?.to_uppercase().as_bytes()).ok()?.try_into().ok()?;
        let (bytes, files) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
        let name = parts.next()?.to_owned();
        check_name(&name).ok()?;
        parts.next().is_none().then_some(Self { id, folder, name, bytes, files })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Entry {
    /// One with nothing in it. The others follow from the files.
    Folder(String),
    File {
        /// From the folder shared, with `/` between names.
        path: String,
        bytes: u64,
        changed_ms: u64,
    },
}

/// The list of what is in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contents {
    /// Makes each share its own, even of the same folder.
    salt: [u8; 16],
    pub entries: Vec<Entry>,
}

impl Contents {
    /// Reads a list we made ourselves.
    pub fn read_own(bytes: &[u8]) -> Result<Self> {
        postcard::from_bytes(bytes).context("the list of files is damaged")
    }

    /// Reads the list someone sent, which may not lead anywhere outside the folder it is put in.
    pub fn read(shared: &Shared, bytes: &[u8]) -> Result<Self> {
        ensure!(blake3::hash(bytes).as_bytes() == &shared.id, "that is not the list we asked for");
        let contents: Self = postcard::from_bytes(bytes).context("the list of files is damaged")?;
        ensure!(contents.entries.len() <= MAX_ENTRIES, "there are too many files");
        let (mut total, mut files) = (0u64, 0);
        let mut seen = HashSet::with_capacity(contents.entries.len());
        for entry in &contents.entries {
            let path = match entry {
                Entry::Folder(path) => path,
                Entry::File { path, bytes, .. } => {
                    total = total.checked_add(*bytes).context("the sizes make no sense")?;
                    files += 1;
                    path
                }
            };
            check_path(path)?;
            // Windows takes these for the same file.
            ensure!(seen.insert(path.to_lowercase()), "\"{path}\" is in it twice");
        }
        ensure!((total, files) == (shared.bytes, shared.files), "the list of files does not match the message");
        ensure!(shared.folder || (files == 1 && contents.entries.len() == 1), "the list of files does not match");
        Ok(contents)
    }
}

/// Refuses names that Windows would take for something else than a plain file or folder.
fn check_name(name: &str) -> Result<()> {
    ensure!(!name.is_empty() && name.encode_utf16().count() <= MAX_NAME, "a name is empty or too long");
    ensure!(!name.contains(|c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c)), "a name has odd characters in it");
    // They turn what follows around, so that a program can look like a picture: "photo-gpj.exe" shows as "photo-exe.jpg".
    let turns = |c: char| matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    ensure!(!name.contains(turns), "a name has signs in it that hide how it ends");
    ensure!(!name.ends_with(['.', ' ']), "a name ends with a dot or a space");
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    let numbered = |start: &str| {
        let digit = stem.strip_prefix(start).and_then(|rest| {
            let mut rest = rest.chars();
            rest.next().filter(|_| rest.next().is_none())
        });
        digit.is_some_and(|c| c.is_ascii_digit() || "¹²³".contains(c))
    };
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$");
    ensure!(!device && !numbered("COM") && !numbered("LPT"), "\"{name}\" is not a name for a file");
    Ok(())
}

fn check_path(path: &str) -> Result<()> {
    ensure!(path.len() <= MAX_PATH, "a path is too long");
    path.split('/').try_for_each(check_name)?;
    ensure!(!path.ends_with(PART), "\"{path}\" has not arrived entirely");
    Ok(())
}

/// Where an entry goes, or is, under `root`.
pub fn place(root: &Path, path: &str) -> PathBuf {
    path.split('/').fold(root.to_owned(), |at, name| at.join(name))
}

fn changed_ms(metadata: &Metadata) -> u64 {
    let since = metadata.modified().ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok());
    since.unwrap_or_default().as_millis() as u64
}

pub fn from_ms(ms: u64) -> SystemTime {
    // Whoever sends it can claim any date. Windows knows none past the year 30828.
    UNIX_EPOCH.checked_add(Duration::from_millis(ms)).unwrap_or(UNIX_EPOCH)
}

/// Opens a file that was shared, if it is still what it was then.
pub fn open_shared(root: &Path, path: &str, bytes: u64, changed: u64) -> Result<File> {
    let at = place(root, path);
    ensure!(is_still(&fs::symlink_metadata(&at)?, bytes, changed), "it has changed since it was shared");
    Ok(OpenOptions::new().read(true).custom_flags(IN_ORDER).open(at)?)
}

/// Whether nobody wrote to it since it was shared.
pub fn is_still(now: &Metadata, bytes: u64, changed: u64) -> bool {
    now.is_file() && now.len() == bytes && changed_ms(now) == changed
}

/// Tells Windows that a file is read or written from start to end, so that a huge one does not push everything else out of
/// memory.
const IN_ORDER: u32 = FILE_FLAG_SEQUENTIAL_SCAN.0;
/// From this size on, room is set aside on the disk.
const LARGE: u64 = 1024 * 1024;

/// Opens the file that something arrives in, to go on after the first `here` of its `bytes`. A large one gets its room on the
/// disk at once, so that it ends up in one piece. What stays unused of it is given back on closing.
pub fn open_part(path: &Path, here: u64, bytes: u64) -> io::Result<File> {
    let mut options = OpenOptions::new();
    let mut file = options.create(true).truncate(false).write(true).custom_flags(IN_ORDER).open(path)?;
    file.set_len(here)?;
    file.seek(SeekFrom::End(0))?;
    if bytes.saturating_sub(here) >= LARGE {
        let room = FILE_ALLOCATION_INFO { AllocationSize: bytes as i64 };
        // SAFETY: the handle is open and `room` is what is asked for. It is no more than a help: some disks cannot.
        let _ = unsafe {
            let (handle, size) = (HANDLE(file.as_raw_handle()), size_of_val(&room) as u32);
            SetFileInformationByHandle(handle, FileAllocationInfo, (&raw const room).cast(), size)
        };
    }
    Ok(file)
}

/// What is about to be shared.
#[derive(Clone, Debug)]
pub struct Gathered {
    pub shared: Shared,
    /// What the paths in the list start from.
    pub(crate) root: PathBuf,
    pub(crate) contents: Vec<u8>,
    /// What cannot be shared: links, and files that cannot be read. The first of them, and how many there are.
    pub left_out: Vec<String>,
    pub left_out_count: usize,
}

struct Walk<'a> {
    keep_out: PathBuf,
    entries: Vec<Entry>,
    bytes: u64,
    files: u64,
    left_out: Vec<String>,
    left_out_count: usize,
    /// Told how many files and bytes there are so far. False stops it.
    progress: &'a mut dyn FnMut(u64, u64) -> bool,
}

impl Walk<'_> {
    fn leave_out(&mut self, path: String) {
        self.left_out_count += 1;
        if self.left_out.len() < MAX_LISTED {
            self.left_out.push(path);
        }
    }

    /// Adds what is at `at`, to go by `path`.
    fn add(&mut self, at: &Path, path: String) -> Result<()> {
        ensure!((self.progress)(self.files, self.bytes), "stopped");
        let Ok(metadata) = fs::symlink_metadata(at) else {
            self.leave_out(path);
            return Ok(());
        };
        let fine = path.is_empty() || check_path(&path).is_ok();
        // Links can lead out of the folder, or round in circles.
        if !fine || metadata.is_symlink() || at == self.keep_out {
            self.leave_out(path);
            return Ok(());
        }
        ensure!(
            self.entries.len() < MAX_ENTRIES,
            "that has more than a million files in it. Share a part, or a zip file"
        );
        if metadata.is_file() {
            self.files += 1;
            self.bytes += metadata.len();
            self.entries.push(Entry::File { path, bytes: metadata.len(), changed_ms: changed_ms(&metadata) });
            return Ok(());
        }
        let Ok(inside) = fs::read_dir(at) else {
            self.leave_out(path);
            return Ok(());
        };
        let mut names: Vec<_> = inside.filter_map(|one| Some(one.ok()?.file_name())).collect();
        names.sort();
        if names.is_empty() && !path.is_empty() {
            self.entries.push(Entry::Folder(path));
            return Ok(());
        }
        for name in names {
            let below = if path.is_empty() { String::new() } else { format!("{path}/") };
            self.add(&at.join(&name), format!("{below}{}", name.to_string_lossy()))?;
        }
        Ok(())
    }
}

/// Lists a folder, a file or several that lie side by side. `keep_out` is our own data, which is never shared.
pub fn gather(paths: &[PathBuf], keep_out: &Path, progress: &mut dyn FnMut(u64, u64) -> bool) -> Result<Gathered> {
    let first = paths.first().context("nothing was chosen")?;
    let parent = first.parent().map(Path::to_owned);
    ensure!(paths.iter().all(|path| path.parent() == parent.as_deref()), "choose things from one folder at a time");
    let real = |path: &Path| fs::canonicalize(path).with_context(|| format!("cannot open {}", path.display()));
    let keep_out = real(keep_out).unwrap_or_else(|_| keep_out.to_owned());
    let mut walk =
        Walk { keep_out, entries: Vec::new(), bytes: 0, files: 0, left_out: Vec::new(), left_out_count: 0, progress };
    let own_name = |path: &Path| path.file_name().map(|name| name.to_string_lossy().into_owned());
    let whole_folder = paths.len() == 1 && first.is_dir();
    for path in paths {
        let at = real(path)?;
        ensure!(!at.starts_with(&walk.keep_out), "that is where Earlybird keeps your messages and your identity");
        let name = if whole_folder { String::new() } else { own_name(path).context("that cannot be shared")? };
        walk.add(&at, name)?;
    }
    let name = match paths.len() {
        // The root of a drive has no name.
        1 => own_name(first).unwrap_or_else(|| {
            let letter = first.to_string_lossy().chars().next().unwrap_or('?');
            format!("Drive {letter}")
        }),
        many => format!("{many} items"),
    };
    check_name(&name)?;
    ensure!(walk.files > 0 || whole_folder, "that cannot be shared");
    let mut salt = [0; 16];
    getrandom::fill(&mut salt).map_err(|e| anyhow!("no random numbers: {e}"))?;
    let contents = postcard::to_stdvec(&Contents { salt, entries: walk.entries })?;
    ensure!(contents.len() <= MAX_CONTENTS_BYTES, "that has too many files in it");
    let folder = whole_folder || paths.len() > 1;
    let shared = Shared { id: *blake3::hash(&contents).as_bytes(), folder, name, bytes: walk.bytes, files: walk.files };
    let root = if whole_folder { first.clone() } else { parent.context("that cannot be shared")? };
    Ok(Gathered { shared, root, contents, left_out: walk.left_out, left_out_count: walk.left_out_count })
}

/// A path in `folder` that nothing has yet: the name, or "name (2)" and so on.
pub fn free_place(folder: &Path, name: &str, is_folder: bool) -> Result<PathBuf> {
    check_name(name)?;
    let taken = |path: &Path| {
        let mut part = path.as_os_str().to_owned();
        part.push(PART);
        fs::symlink_metadata(path).is_ok() || fs::symlink_metadata(part).is_ok()
    };
    let (stem, end) = match name.rsplit_once('.') {
        Some((stem, end)) if !is_folder && !stem.is_empty() => (stem, format!(".{end}")),
        _ => (name, String::new()),
    };
    for n in 1..10_000 {
        let path = folder.join(if n == 1 { name.to_owned() } else { format!("{stem} ({n}){end}") });
        if !taken(&path) {
            return Ok(path);
        }
    }
    bail!("there are too many copies of it there already")
}

/// Bytes that still fit on the disk this folder is on.
pub fn free_space(folder: &Path) -> Result<u64> {
    let mut free = 0;
    // SAFETY: both pointers are good for as long as the call takes.
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(folder), Some(&mut free), None, None)? };
    Ok(free)
}

/// Where Windows keeps this person's downloads.
pub fn downloads_folder() -> Result<PathBuf> {
    // SAFETY: Windows hands over a string that ends with a zero, ours to free.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None)?;
        let text = path.to_string();
        CoTaskMemFree(Some(path.0.cast()));
        Ok(PathBuf::from(text?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: PathBuf, data: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }

    fn gathered(paths: &[PathBuf], keep_out: &Path) -> Result<Gathered> {
        gather(paths, keep_out, &mut |_, _| true)
    }

    #[test]
    fn a_name_cannot_hide_how_it_ends() {
        for sign in ['\u{202E}', '\u{202D}', '\u{2067}', '\u{2069}'] {
            assert!(check_name(&format!("photo-{sign}gpj.exe")).is_err());
        }
        // Names in languages written from right to left are fine.
        assert!(check_name("\u{5EA}\u{5DE}\u{5D5}\u{5E0}\u{5D4}\u{200F}.jpg").is_ok());
    }

    #[test]
    fn any_date_someone_claims_is_taken() {
        assert_eq!(from_ms(1_000), UNIX_EPOCH + Duration::from_secs(1));
        assert_eq!(from_ms(u64::MAX), UNIX_EPOCH);
    }

    #[test]
    fn a_folder_is_listed_without_our_own_data_or_links() {
        let dir = tempfile::tempdir().unwrap();
        let (root, ours) = (dir.path().join("Trip"), dir.path().join("Trip/earlybird"));
        write(root.join("a.txt"), b"hello");
        write(root.join("sub/é b.bin"), &[1; 1000]);
        write(ours.join("earlybird.db"), b"secret");
        fs::create_dir(root.join("empty")).unwrap();
        // A junction, which needs no special rights to make.
        let link = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([root.join("loop"), dir.path().to_owned()])
            .output()
            .unwrap();
        assert!(link.status.success());

        let found = gathered(std::slice::from_ref(&root), &ours).unwrap();
        assert_eq!((found.shared.name.as_str(), found.shared.files, found.shared.bytes), ("Trip", 2, 1005));
        assert_eq!((found.left_out.as_slice(), found.left_out_count), (&["earlybird".into(), "loop".into()][..], 2));
        let contents = Contents::read(&found.shared, &found.contents).unwrap();
        let paths: Vec<_> = contents
            .entries
            .iter()
            .map(|e| match e {
                Entry::Folder(p) | Entry::File { path: p, .. } => p.as_str(),
            })
            .collect();
        assert_eq!(paths, ["a.txt", "empty", "sub/é b.bin"]);
        assert_eq!(Shared::parse(&found.shared.to_string()), Some(found.shared.clone()));
        // Shared again, it is something else: whoever has the one cannot fetch the other.
        assert_ne!(gathered(std::slice::from_ref(&root), &ours).unwrap().shared.id, found.shared.id);

        assert!(gathered(std::slice::from_ref(&ours), &ours).is_err());
        assert!(gathered(&[ours.join("earlybird.db")], &ours).is_err());
        assert!(gather(std::slice::from_ref(&root), &ours, &mut |_, _| false).is_err());

        let one = gathered(&[root.join("a.txt")], &ours).unwrap();
        assert!(!one.shared.folder && one.shared.name == "a.txt" && one.root == root);
        let two = gathered(&[root.join("a.txt"), root.join("sub")], &ours).unwrap();
        assert!(two.shared.folder && two.shared.name == "2 items" && two.shared.files == 2);

        // Files are only handed out as they were.
        let Entry::File { path, bytes, changed_ms } = &contents.entries[0] else { panic!() };
        assert!(open_shared(&root, path, *bytes, *changed_ms).is_ok());
        write(root.join("a.txt"), b"hello again");
        assert!(open_shared(&root, path, *bytes, *changed_ms).is_err());
    }

    #[test]
    fn a_list_cannot_lead_out_of_the_folder() {
        let read = |paths: &[&str]| {
            let file = |path: &&str| Entry::File { path: (*path).to_owned(), bytes: 1, changed_ms: 0 };
            let list = Contents { salt: [0; 16], entries: paths.iter().map(file).collect() };
            let bytes = postcard::to_stdvec(&list).unwrap();
            let n = paths.len() as u64;
            let shared =
                Shared { id: *blake3::hash(&bytes).as_bytes(), folder: true, name: "x".into(), bytes: n, files: n };
            assert!(Contents::read(&Shared { bytes: n + 1, ..shared.clone() }, &bytes).is_err());
            assert!(Contents::read(&Shared { id: [0; 32], ..shared.clone() }, &bytes).is_err());
            Contents::read(&shared, &bytes)
        };
        assert!(read(&["a", "b/c.txt", "b/console.txt", "com/0", ".hidden", "COM"]).is_ok());
        for bad in [
            "..",
            "../a",
            "a/../b",
            "/a",
            "a//b",
            "a/",
            "",
            "C:/a",
            "C:a",
            "a\\b",
            "a:stream",
            "a.",
            "a ",
            "nul",
            "NUL.txt",
            "b/con",
            "com1",
            "LPT9.log",
            "COM¹",
            "a\nb",
            "a*",
            "x.earlybird-part",
        ] {
            assert!(read(&[bad]).is_err(), "{bad:?}");
        }
        assert!(read(&["a", "A"]).is_err());
    }

    #[test]
    fn nothing_there_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        assert_eq!(free_place(at, "a.tar.gz", false).unwrap(), at.join("a.tar.gz"));
        fs::write(at.join("a.tar.gz"), b"").unwrap();
        fs::write(at.join("a.tar (2).gz.earlybird-part"), b"").unwrap();
        assert_eq!(free_place(at, "a.tar.gz", false).unwrap(), at.join("a.tar (3).gz"));
        fs::create_dir(at.join("v1.2")).unwrap();
        assert_eq!(free_place(at, "v1.2", true).unwrap(), at.join("v1.2 (2)"));
        assert!(free_place(at, "..", true).is_err());
        assert!(free_space(at).unwrap() > 0);
        assert!(downloads_folder().unwrap().is_absolute());
    }
}
