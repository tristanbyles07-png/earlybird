use super::compat::{FILE, open_copy, samples};
use super::*;
use crate::store::locking::{BEFORE, STORAGE_KEY, TO_SCRUB};

/// Whether any file in there has these words in it.
fn shows(dir: &Path, words: &str) -> bool {
    std::fs::read_dir(dir).unwrap().flatten().any(|file| {
        let bytes = std::fs::read(file.path()).unwrap_or_default();
        bytes.windows(words.len()).any(|part| part == words.as_bytes())
    })
}

#[test]
fn a_copy_of_the_folder_shows_nobody_what_was_said() {
    let (dir, mut ada, _b, mut bo, server) = two_members();
    let channel = general(&ada, server);
    ada.post(server, channel, "the cat is on the roof", None).unwrap();
    bo.post(server, channel, "then get a ladder", None).unwrap();
    sync(&bo, &mut ada, server);
    ada.set_setting("folder", "somewhere private").unwrap();
    let id = ada.add_picture(b"a picture of the cat").unwrap();
    ada.keep_half_written(&channel, "I was about to say").unwrap();
    let check = |ada: &Node| {
        assert_eq!(texts(ada, server), ["the cat is on the roof", "then get a ladder"]);
        assert_eq!(ada.setting("folder").as_deref(), Some("somewhere private"));
        assert_eq!(ada.picture(&id).as_deref(), Some(&b"a picture of the cat"[..]));
        assert_eq!(ada.held[&id], 20);
    };
    check(&ada);
    for words in ["on the roof", "a ladder", "private", "of the cat", "about to say", "Friends", "Ada"] {
        assert!(!shows(dir.path(), words), "{words}");
    }
    drop(ada);
    assert!(!shows(dir.path(), "on the roof"));
    ada = Node::open(dir.path()).unwrap();
    // It is only kept for what shows it.
    let photo = ada.add_picture(b"a picture of the cat").ok();
    ada.set_my_pictures(Pictures { photo, banner: None }).unwrap();
    check(&ada);
}

#[test]
fn what_an_earlier_version_left_in_the_clear_is_locked() {
    for release in ["0.1.0", "0.1.1", "0.2.0", "0.2.1"] {
        let said = if release == "0.1.0" { "hello from 0.1.0" } else { "in the thread" };
        let sample = samples().join(release);
        assert!(shows(&sample, said));
        let (dir, ada) = open_copy(&sample.join(FILE));
        assert!(!shows(dir.path(), said), "{release}");
        assert!(!dir.path().join(BEFORE).exists());
        assert_eq!(ada.store.meta(TO_SCRUB).unwrap(), None);
        assert_ne!(ada.store.meta(STORAGE_KEY).unwrap().unwrap().len(), 32);
    }
}

#[test]
fn it_goes_on_after_the_power_went_out_in_the_middle() {
    let sample = samples().join("0.2.1").join(FILE);
    let dir = TempDir::new().unwrap();
    std::fs::copy(&sample, dir.path().join(FILE)).unwrap();
    // While the copy was being made.
    std::fs::write(dir.path().join(BEFORE), "half a copy").unwrap();
    let ada = Node::open(dir.path()).unwrap();
    let server = ada.my_servers()[0];
    assert_eq!(texts(&ada, server), ["one", "two", "to both"]);
    assert!(!dir.path().join(BEFORE).exists());
    // Once it was locked, but before the traces were gone.
    ada.store.set_meta(TO_SCRUB, &[]).unwrap();
    drop(ada);
    std::fs::copy(&sample, dir.path().join(BEFORE)).unwrap();
    let ada = Node::open(dir.path()).unwrap();
    assert_eq!(texts(&ada, server), ["one", "two", "to both"]);
    assert!(!shows(dir.path(), "in the thread"));
}

#[test]
fn without_its_key_a_folder_is_refused_and_left_as_it_is() {
    let (dir, ada) = person("Ada");
    let key = ada.store.meta(STORAGE_KEY).unwrap().unwrap();
    ada.store.remove_meta(STORAGE_KEY).unwrap();
    drop(ada);
    let error = Node::open(dir.path()).err().unwrap().to_string();
    assert!(error.contains("key to this data folder is missing"), "{error}");
    let db = rusqlite::Connection::open(dir.path().join(FILE)).unwrap();
    db.execute("INSERT INTO meta VALUES (?1, ?2)", rusqlite::params![STORAGE_KEY, key]).unwrap();
    drop(db);
    assert_eq!(Node::open(dir.path()).unwrap().display_name().as_deref(), Some("Ada"));
}

#[test]
fn a_value_put_in_another_place_does_not_open() {
    let (dir, ada) = person("Ada");
    ada.set_setting("one", "yes").unwrap();
    ada.set_setting("two", "no").unwrap();
    drop(ada);
    let db = rusqlite::Connection::open(dir.path().join(FILE)).unwrap();
    let swap = "UPDATE meta SET value = (SELECT value FROM meta WHERE key = 'setting/one') WHERE key = 'setting/two'";
    assert_eq!(db.execute(swap, []).unwrap(), 1);
    drop(db);
    let ada = Node::open(dir.path()).unwrap();
    assert_eq!((ada.setting("one").as_deref(), ada.setting("two")), (Some("yes"), None));
}
