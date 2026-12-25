//! Friends who are never here at the same time, with a mailbox in a folder on this computer.

mod people;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use earlybird_core::{Key, ServerId, Shared, TalkId, share};
use earlybird_mailbox::{Value, local};
use earlybird_net::{Away, Client, DownloadState, Mailbox, Reach};
use people::{channel, friends, join, key, members, say, texts, wait};
use tempfile::TempDir;

/// Where everyone in a test leaves things.
struct Post {
    folder: TempDir,
    owner: Option<Key>,
}

impl Post {
    fn new() -> Self {
        Self { folder: TempDir::new().unwrap(), owner: None }
    }

    fn mailbox(&self) -> Mailbox {
        Mailbox::Folder { path: self.folder.path().into(), owner: self.owner }
    }

    fn open(&self, dir: &Path) -> Client {
        Client::start_with(dir, Reach::ThisComputer, self.mailbox()).unwrap()
    }

    fn person(&self, name: &str) -> (TempDir, Client) {
        let dir = TempDir::new().unwrap();
        let client = self.open(dir.path());
        client.set_display_name(name).unwrap();
        // So that the others know they look here.
        wait("them to look in the mailbox", || {
            self.count(&format!("seen WHERE person = '{}'", hex(&key(&client)))) == 1
        });
        (dir, client)
    }

    fn rows(&self, sql: &str) -> Vec<Vec<Value>> {
        let mailbox = local::open(self.folder.path(), None).unwrap();
        ready(earlybird_mailbox::Table::rows(&mailbox.table, sql, &[])).unwrap()
    }

    fn change(&self, sql: &str) {
        let mailbox = local::open(self.folder.path(), None).unwrap();
        ready(earlybird_mailbox::Table::change(&mailbox.table, vec![(sql, vec![])])).unwrap();
    }

    fn count(&self, what: &str) -> i64 {
        match self.rows(&format!("SELECT count(*) FROM {what}"))[0][0] {
            Value::Number(number) => number,
            Value::Text(_) => unreachable!(),
        }
    }

    fn set(&self, sign: &str, on: bool) {
        let sign = self.folder.path().join(sign);
        if on { std::fs::write(sign, "").unwrap() } else { std::fs::remove_file(sign).unwrap() }
    }

    /// Whether these bytes are anywhere in what the mailbox keeps, as they are or written out.
    fn holds(&self, bytes: &[u8]) -> bool {
        let base64 = data_encoding::BASE64_NOPAD.encode(bytes).into_bytes();
        let looks = [bytes.to_vec(), hex(bytes).into_bytes(), base64[..base64.len() - 2].to_vec()];
        let files = std::fs::read_dir(self.folder.path()).unwrap().flatten().map(|file| file.path());
        let pieces = std::fs::read_dir(self.folder.path().join("pieces")).unwrap().flatten().map(|file| file.path());
        files
            .chain(pieces)
            .filter_map(|path| std::fs::read(path).ok())
            .any(|kept| looks.iter().any(|look| kept.windows(look.len()).any(|part| part == look)))
    }
}

fn hex(bytes: &[u8]) -> String {
    data_encoding::HEXLOWER.encode(bytes)
}

/// The mailbox in a folder never waits for anything.
fn ready<T>(work: impl Future<Output = T>) -> T {
    let mut work = std::pin::pin!(work);
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    match work.as_mut().poll(&mut context) {
        std::task::Poll::Ready(result) => result,
        std::task::Poll::Pending => unreachable!(),
    }
}

fn said(client: &Client, talk: TalkId) -> Vec<String> {
    let node = client.node();
    node.server(&talk).map_or_else(Vec::new, |s| s.messages(&talk).iter().map(|m| m.text.clone()).collect())
}

fn write(client: &Client, talk: TalkId, text: &str) {
    client.act(talk, |node| node.post(talk, talk, text, None)).unwrap();
}

/// Everyone goes, and the others know.
fn part(first: Client, second: &Client) {
    let who = key(&first);
    drop(first);
    wait("them to be gone", || !second.is_online(&who));
}

/// They find each other. Without the internet, someone who starts anew has to say where they are.
fn meet(ada: &Client, bo: &Client, server: ServerId) {
    bo.join(&ada.invite_code(server).unwrap()).unwrap();
    wait("them to meet", || ada.is_online(&key(bo)) && bo.is_online(&key(ada)));
}

#[test]
fn a_private_message_waits_for_someone_who_is_away() {
    let post = Post::new();
    let ((a, ada), (b, bo)) = (post.person("Ada"), post.person("Bo"));
    let server = friends(&[&ada, &bo]);
    part(bo, &ada);
    let bo_key = ada.node().known_members().into_iter().next().unwrap();
    let talk = ada.arrange(|node| node.open_talk(bo_key)).unwrap();
    write(&ada, talk, "meet me at the lighthouse");
    // Without closing anything: it goes there by itself.
    wait("it to be in the mailbox", || ada.node().delivery(&talk).mailed == [bo_key]);
    assert_eq!(ada.node().delivery(&talk).waiting, [bo_key]);
    let first = ada.node().server(&talk).unwrap().messages(&talk)[0].id;
    write(&ada, talk, "wrong place");
    let second = ada.node().server(&talk).unwrap().messages(&talk)[1].id;
    ada.act(talk, |node| node.edit(talk, first, "meet me at the pier")).unwrap();
    ada.act(talk, |node| node.delete(talk, second)).unwrap();
    ada.act(talk, |node| node.toggle_reaction(talk, first, "👍")).unwrap();
    drop(ada);
    assert!(!post.holds(b"lighthouse") && !post.holds(b"pier") && !post.holds(&talk) && !post.holds(&server));

    let bo = post.open(b.path());
    wait("Bo to have all of it", || {
        let node = bo.node();
        let first = node.server(&talk).and_then(|s| s.message(&first));
        first.is_some_and(|m| m.text == "meet me at the pier" && m.reactions.len() == 1)
    });
    assert_eq!(said(&bo, talk), ["meet me at the pier"]);
    write(&bo, talk, "on my way");
    drop(bo);
    // And back. She also learns that he has hers.
    let ada = post.open(a.path());
    wait("the answer", || said(&ada, talk).len() == 2);
    wait("the news", || ada.node().delivery(&talk).waiting.is_empty());
    drop(ada);
    assert_eq!(post.count("parcels JOIN people ON id = parcel"), 0, "all of it is collected");

    // They meet at last, and hand each other everything once more: shown once.
    let (ada, bo) = (post.open(a.path()), post.open(b.path()));
    meet(&ada, &bo, server);
    write(&ada, talk, "there you are");
    wait("it to arrive", || said(&bo, talk).len() == 3);
    assert_eq!(said(&ada, talk), said(&bo, talk));
}

#[test]
fn a_server_goes_on_without_two_people_there_at_once() {
    let post = Post::new();
    let ((a, ada), (b, bo), (c, cy)) = (post.person("Ada"), post.person("Bo"), post.person("Cy"));
    let server = friends(&[&ada, &bo, &cy]);
    part(cy, &ada);
    part(bo, &ada);
    say(&ada, server, "one");
    ada.act(server, |node| node.create_channel(server, "plans")).unwrap();
    let plans = ada.node().server(&server).unwrap().channels.iter().find(|c| c.name == "plans").unwrap().id;
    drop(ada);
    assert!(!post.holds(&server) && !post.holds(b"plans"));
    // A picture of who is where: one copy for the two of them.
    let bo = post.open(b.path());
    wait("the first", || texts(&bo, server) == ["one"]);
    say(&bo, server, "two");
    bo.act(server, |node| node.post(server, plans, "in the new channel", None)).unwrap();
    drop(bo);
    let cy = post.open(c.path());
    wait("both", || texts(&cy, server) == ["one", "two"]);
    wait("the new channel", || cy.node().server(&server).unwrap().messages(&plans).len() == 1);
    say(&cy, server, "three");
    drop(cy);
    let ada = post.open(a.path());
    wait("all of it", || texts(&ada, server) == ["one", "two", "three"]);
}

#[test]
fn someone_who_joined_meanwhile_is_heard() {
    let post = Post::new();
    let ((a, ada), (_b, bo)) = (post.person("Ada"), post.person("Bo"));
    let server = friends(&[&ada, &bo]);
    let ada_key = key(&ada);
    part(ada, &bo);
    let (_c, cy) = post.person("Cy");
    join(&cy, &bo, server);
    say(&cy, server, "hi, I am new");
    drop(cy);
    drop(bo);
    let ada = post.open(a.path());
    wait("Cy's words", || texts(&ada, server) == ["hi, I am new"]);
    assert_eq!((members(&ada, server), key(&ada)), (3, ada_key));
}

#[test]
fn a_group_and_someone_added_to_it() {
    let post = Post::new();
    let ((a, ada), (b, bo), (c, cy)) = (post.person("Ada"), post.person("Bo"), post.person("Cy"));
    friends(&[&ada, &bo, &cy]);
    let (bo_key, cy_key) = (key(&bo), key(&cy));
    part(bo, &ada);
    part(cy, &ada);
    let group = ada.arrange(|node| node.start_group("trip", &[bo_key], None)).unwrap();
    write(&ada, group, "just us");
    drop(ada);
    let bo = post.open(b.path());
    wait("the group", || said(&bo, group) == ["just us"]);
    write(&bo, group, "let us ask Cy");
    bo.arrange(|node| node.add_to_group(group, &[cy_key])).unwrap();
    write(&bo, group, "welcome");
    drop(bo);
    let cy = post.open(c.path());
    wait("what was said since", || said(&cy, group) == ["welcome"]);
    write(&cy, group, "thanks");
    drop(cy);
    let ada = post.open(a.path());
    wait("everything", || said(&ada, group) == ["just us", "let us ask Cy", "welcome", "thanks"]);
}

#[test]
fn someone_put_out_hears_that_and_nothing_after() {
    let post = Post::new();
    let ((_a, ada), (b, bo)) = (post.person("Ada"), post.person("Bo"));
    let server = friends(&[&ada, &bo]);
    let bo_key = key(&bo);
    part(bo, &ada);
    say(&ada, server, "before");
    ada.act(server, |node| node.remove_member(server, bo_key, false, "enough")).unwrap();
    say(&ada, server, "after");
    drop(ada);
    let bo = post.open(b.path());
    wait("the news", || !bo.node().my_servers().contains(&server));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(texts(&bo, server), ["before"]);
}

#[test]
fn a_mailbox_that_fails_loses_nothing() {
    let post = Post::new();
    let ((a, ada), (b, bo)) = (post.person("Ada"), post.person("Bo"));
    let server = friends(&[&ada, &bo]);
    let bo_key = key(&bo);
    part(bo, &ada);
    // It does not answer.
    post.set("closed", true);
    say(&ada, server, "one");
    drop(ada);
    post.set("closed", false);
    // It has no room.
    post.change("INSERT OR REPLACE INTO used VALUES ('', 0, 500000000)");
    let ada = post.open(a.path());
    say(&ada, server, "two");
    drop(ada);
    assert_eq!(post.count("parcels"), 0);
    post.change("UPDATE used SET bytes = 0");
    // It takes forever: nobody waits for that.
    post.set("slow", true);
    let ada = post.open(a.path());
    say(&ada, server, "three");
    let started = Instant::now();
    drop(ada);
    assert!(started.elapsed() < Duration::from_secs(8), "{:?}", started.elapsed());
    post.set("slow", false);
    // It is well again, and what is in it is damaged.
    drop(post.open(a.path()));
    assert_eq!(post.count("parcels"), 1);
    post.change("UPDATE parcels SET contents = replace(contents, 'A', 'B')");
    let bo = post.open(b.path());
    std::thread::sleep(Duration::from_secs(1));
    assert!(texts(&bo, server).is_empty());
    // It still counts as not collected, and comes when they meet.
    assert_eq!(post.count(&format!("people WHERE person = '{}'", hex(&bo_key))), 1);
    let ada = post.open(a.path());
    meet(&ada, &bo, server);
    wait("all of it", || texts(&bo, server) == ["one", "two", "three"]);
}

#[test]
fn only_friends_of_the_owner_leave_things() {
    let mut post = Post::new();
    // Ada's key is not known before she is there.
    let (a, ada) = people::person("Ada");
    post.owner = Some(key(&ada));
    drop(ada);
    let ada = post.open(a.path());
    let ((b, bo), (d, dee), (_e, eve)) = {
        let person = |name: &str| {
            let dir = TempDir::new().unwrap();
            let client = post.open(dir.path());
            client.set_display_name(name).unwrap();
            (dir, client)
        };
        (person("Bo"), person("Dee"), person("Eve"))
    };
    let ours = friends(&[&ada, &bo]);
    let theirs = friends(&[&dee, &eve]);
    let (bo_key, dee_key) = (key(&bo), key(&dee));
    wait("Ada to vouch for Bo", || post.count(&format!("let_in WHERE person = '{}'", hex(&bo_key))) == 1);
    drop((bo, dee));
    // He has looked since, and may leave things.
    let bo = post.open(b.path());
    wait("Bo to look", || post.count("seen") == 2);
    let ada_key = key(&ada);
    part(ada, &bo);
    say(&bo, ours, "thank you");
    drop(bo);
    let from = |who: Key| post.count(&format!("parcels WHERE sender = '{}'", hex(&who)));
    assert!(from(bo_key) >= 1);
    let eve_key = key(&eve);
    // Eve and Dee know nobody here. For them it is as if there were none.
    say(&eve, theirs, "hello?");
    drop(eve);
    assert_eq!((from(eve_key), from(dee_key)), (0, 0));
    assert_eq!(post.count(&format!("let_in WHERE person = '{}'", hex(&dee_key))), 0);
    let dee = post.open(d.path());
    std::thread::sleep(Duration::from_secs(1));
    assert!(texts(&dee, theirs).is_empty());
    let ada = post.open(a.path());
    wait("Bo's words", || texts(&ada, ours) == ["thank you"]);
    assert_eq!(ada_key, key(&ada));
}

#[test]
fn someone_new_is_let_in_while_they_are_here() {
    let mut post = Post::new();
    let (a, ada) = people::person("Ada");
    post.owner = Some(key(&ada));
    drop(ada);
    let ada = post.open(a.path());
    let b = TempDir::new().unwrap();
    let bo = post.open(b.path());
    bo.set_display_name("Bo").unwrap();
    // He asks before anyone here knows him, and hears that there is nothing for him.
    std::thread::sleep(Duration::from_secs(1));
    let ours = friends(&[&ada, &bo]);
    let bo_key = key(&bo);
    wait("Bo to look again", || post.count(&format!("seen WHERE person = '{}'", hex(&bo_key))) == 1);
    part(bo, &ada);
    say(&ada, ours, "see you tomorrow");
    wait("it to be left for him", || post.count(&format!("people WHERE person = '{}'", hex(&bo_key))) >= 1);
}

#[test]
fn nothing_is_left_for_someone_who_never_looks() {
    let post = Post::new();
    let (_a, ada) = post.person("Ada");
    // An old version, or one that is told not to.
    let (b, bo) = people::person("Bo");
    let server: ServerId = friends(&[&ada, &bo]);
    part(bo, &ada);
    say(&ada, server, "are you there?");
    std::thread::sleep(Duration::from_secs(4));
    assert_eq!(post.count("parcels"), 0);
    // It arrives as it always did.
    let bo = people::open(b.path());
    wait("them to meet", || texts(&bo, server) == ["are you there?"]);
    let _ = channel(&bo, server);
}

const MB: usize = 1024 * 1024;

/// Something to share, and what it is made of.
fn data(size: usize, seed: u64) -> Vec<u8> {
    let mut at = seed;
    let next = |_| {
        at = at.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (at >> 33) as u8
    };
    (0..size).map(next).collect()
}

fn share(client: &Client, place: ServerId, path: &Path) -> Shared {
    let keep_out = tempfile::tempdir().unwrap();
    let what = share::gather(&[path.to_owned()], keep_out.path(), &mut |_, _| true).unwrap();
    let to = client.node().server(&place).unwrap().channels.first().map_or(place, |channel| channel.id);
    client.act(place, |node| node.share_files(place, to, &what)).unwrap();
    what.shared
}

/// Something that came by itself, once all of it is here.
fn here(client: &Client, what: &Shared) -> Option<PathBuf> {
    let now = client.download_of(&what.id)?;
    (now.by_itself && now.download.state == DownloadState::Done).then_some(now.download.into)
}

fn waits_for(client: &Client, what: &Shared, who: &[Key]) -> bool {
    client.away_with(&what.id) == Some(Away::Waiting(who.to_vec()))
}

#[test]
fn a_file_waits_for_someone_who_is_away() {
    let (post, files) = (Post::new(), TempDir::new().unwrap());
    let ((a, ada), (b, bo)) = (post.person("Ada"), post.person("Bo"));
    let server = friends(&[&ada, &bo]);
    let bo_key = key(&bo);
    part(bo, &ada);
    // Two pieces and a bit.
    let film = data(17 * MB + 5, 1);
    std::fs::write(files.path().join("our film.bin"), &film).unwrap();
    let what = share(&ada, server, &files.path().join("our film.bin"));
    wait("it to be in the mailbox", || waits_for(&ada, &what, &[bo_key]));
    assert!(!ada.is_handing_out());
    assert!(!post.holds(b"our film") && !post.holds(&film[..64]) && !post.holds(&what.id));
    drop(ada);

    let bo = post.open(b.path());
    wait("it to be here", || here(&bo, &what).is_some());
    let at = here(&bo, &what).unwrap();
    assert!(at.starts_with(b.path()) && std::fs::read(&at).unwrap() == film);
    let mark = std::fs::read_to_string(format!("{}:Zone.Identifier", at.display())).unwrap();
    assert!(mark.contains("ZoneId=3"));
    wait("the mailbox to be empty", || post.count("parcels WHERE pieces > 0") == 0 && post.count("pieces") == 0);
    // Saved, it is where one asks for it, and nowhere else.
    let into = files.path().join("Downloads");
    std::fs::create_dir(&into).unwrap();
    let saved = bo.save_kept(what.id, into.clone()).recv_blocking().unwrap().unwrap();
    assert_eq!(saved, into.join("our film.bin"));
    assert!(std::fs::read(&saved).unwrap() == film && !at.exists());
    drop(bo);
    // It is not fetched again, and Ada knows.
    let bo = post.open(b.path());
    let ada = post.open(a.path());
    wait("the news", || ada.away_with(&what.id).is_none());
    std::thread::sleep(Duration::from_millis(1500));
    let now = bo.download_of(&what.id).unwrap();
    assert!(!now.by_itself && now.download.into == saved);
}

#[test]
fn a_folder_does_too_also_after_breaks() {
    let (post, files) = (Post::new(), TempDir::new().unwrap());
    let ((a, ada), (b, bo), (_c, cy)) = (post.person("Ada"), post.person("Bo"), post.person("Cy"));
    let (bo_key, cy_key) = (key(&bo), key(&cy));
    friends(&[&ada, &bo, &cy]);
    part(bo, &ada);
    let talk = ada.arrange(|node| node.open_talk(bo_key)).unwrap();
    let trip = files.path().join("Trip");
    std::fs::create_dir_all(trip.join("day 1/evening")).unwrap();
    std::fs::create_dir(trip.join("empty")).unwrap();
    let inside: Vec<(String, Vec<u8>)> = [(3, 9 * MB), (4, 0), (5, 100), (6, 11 * MB), (7, 1)]
        .iter()
        .map(|(n, size)| (format!("{}{n}.bin", ["", "day 1/", "day 1/evening/"][n % 3]), data(*size, *n as u64)))
        .collect();
    inside.iter().for_each(|(name, data)| std::fs::write(trip.join(name), data).unwrap());
    // The line breaks after the first piece, on both ends.
    let few = post.folder.path().join("few");
    std::fs::write(&few, "1").unwrap();
    let what = share(&ada, talk, &trip);
    wait("the first piece", || post.count("pieces") == 1);
    assert!(matches!(ada.away_with(&what.id), Some(Away::Leaving(..))) && ada.is_handing_out());
    drop(ada);
    let bo = post.open(b.path());
    wait("the card", || said(&bo, talk).len() == 1);
    std::thread::sleep(Duration::from_secs(2));
    assert!(here(&bo, &what).is_none(), "nobody sees half of it");
    drop(bo);

    std::fs::write(&few, "2").unwrap();
    let ada = post.open(a.path());
    wait("another", || post.count("pieces") == 2);
    std::fs::remove_file(&few).unwrap();
    wait("all of it", || waits_for(&ada, &what, &[bo_key]));
    assert_eq!(post.count("parcels WHERE pieces > 0"), 1, "it went on with the same one");
    drop(ada);
    std::fs::write(&few, "1").unwrap();
    let bo = post.open(b.path());
    wait("some of it", || bo.download_of(&what.id).is_some_and(|now| now.done >= 7 * MB as u64));
    drop(bo);
    std::fs::remove_file(&few).unwrap();
    let bo = post.open(b.path());
    wait("the rest", || here(&bo, &what).is_some());
    let at = here(&bo, &what).unwrap();
    inside.iter().for_each(|(name, data)| assert!(std::fs::read(at.join(name)).unwrap() == *data, "{name}"));
    assert!(at.join("empty").is_dir());
    assert!(cy.download_of(&what.id).is_none() && key(&cy) == cy_key, "it was between two of them");
}

#[test]
fn whoever_is_here_gets_it_without_a_click() {
    let (post, files) = (Post::new(), TempDir::new().unwrap());
    let ((_a, ada), (_b, bo), (c, cy)) = (post.person("Ada"), post.person("Bo"), post.person("Cy"));
    let server = friends(&[&ada, &bo, &cy]);
    let (cy_key, ada_key) = (key(&cy), key(&ada));
    cy.set_fetches_files(false).unwrap();
    let picture = data(3 * MB, 2);
    let path = files.path().join("picture.bin");
    std::fs::write(&path, &picture).unwrap();
    let what = share(&ada, server, &path);
    wait("Bo to have it", || here(&bo, &what).is_some());
    // Cy wants to be asked. It waits for them all the same.
    std::thread::sleep(Duration::from_millis(1500));
    assert!(cy.download_of(&what.id).is_none() && ada.away_with(&what.id).is_none());
    part(cy, &ada);
    wait("Cy's to be left", || waits_for(&ada, &what, &[cy_key]));
    // One that is too large stays with whoever shares it.
    let large = files.path().join("large.bin");
    std::fs::File::create(&large).unwrap().set_len(100 * MB as u64 + 1).unwrap();
    let large = share(&ada, server, &large);
    wait("the card", || texts(&bo, server).len() == 2);
    // And one that has changed since.
    let changed = files.path().join("changed.bin");
    std::fs::write(&changed, "as it was").unwrap();
    let changed_card = {
        let keep_out = TempDir::new().unwrap();
        let what = share::gather(std::slice::from_ref(&changed), keep_out.path(), &mut |_, _| true).unwrap();
        std::fs::write(&changed, "something else").unwrap();
        let general = channel(&ada, server);
        ada.act(server, |node| node.share_files(server, general, &what)).unwrap();
        what.shared
    };
    std::thread::sleep(Duration::from_secs(5));
    assert!(bo.download_of(&large.id).is_none() && ada.away_with(&large.id).is_none());
    assert!(bo.download_of(&changed_card.id).is_none() && ada.away_with(&changed_card.id).is_none());
    assert_eq!(post.count("parcels WHERE pieces > 0"), 1);
    drop(ada);
    // They click, and get it from the mailbox.
    let cy = post.open(c.path());
    wait("the card", || texts(&cy, server).len() == 3);
    std::thread::sleep(Duration::from_millis(1500));
    assert!(cy.download_of(&what.id).is_none());
    let into = files.path().join("Downloads");
    std::fs::create_dir(&into).unwrap();
    cy.download(ada_key, what.clone(), &into).unwrap();
    wait("it", || cy.download_of(&what.id).unwrap().download.state == DownloadState::Done);
    assert!(std::fs::read(into.join("picture.bin")).unwrap() == picture);
}

#[test]
fn a_deleted_message_takes_its_file_along() {
    let (post, files) = (Post::new(), TempDir::new().unwrap());
    let ((_a, ada), (b, bo)) = (post.person("Ada"), post.person("Bo"));
    let server = friends(&[&ada, &bo]);
    let into = files.path().join("Downloads");
    std::fs::create_dir(&into).unwrap();
    let [first, second, third] = ["1.bin", "2.bin", "3.bin"].map(|name| {
        std::fs::write(files.path().join(name), data(MB, 9)).unwrap();
        share(&ada, server, &files.path().join(name))
    });
    let all = [&first, &second, &third];
    wait("all of them", || all.iter().all(|what| here(&bo, what).is_some()));
    let at = all.map(|what| here(&bo, what).unwrap());
    let saved = bo.save_kept(second.id, into).recv_blocking().unwrap().unwrap();
    let general = channel(&ada, server);
    let posted: Vec<_> = ada.node().server(&server).unwrap().messages(&general).iter().map(|m| m.id).collect();
    ada.act(server, |node| node.delete(server, posted[0])).unwrap();
    ada.act(server, |node| node.delete(server, posted[1])).unwrap();
    wait("the first to go", || !at[0].exists() && bo.download_of(&first.id).is_none());
    assert!(saved.exists() && at[2].exists());
    // Also out of the mailbox. Without word that Bo has the third, that would be left there as well.
    wait("Ada to know who has it", || ada.node().lacks_file(&third.id, earlybird_core::now_ms()).is_empty());
    part(bo, &ada);
    let path = files.path().join("4.bin");
    std::fs::write(&path, data(MB, 10)).unwrap();
    let what = share(&ada, server, &path);
    wait("it to be left", || post.count("parcels WHERE whole = 1 AND pieces > 0") == 1);
    ada.node().stop_sharing_files(&what.id).unwrap();
    let last = ada.node().server(&server).unwrap().messages(&general).last().unwrap().id;
    ada.act(server, |node| node.delete(server, last)).unwrap();
    wait("it to be taken back", || post.count("pieces") == 0);
    drop(ada);
    let bo = post.open(b.path());
    wait("Bo to hear of it", || bo.node().server(&server).unwrap().messages(&general).len() == 1);
    assert!(bo.download_of(&what.id).is_none() && at[2].exists());
}

#[test]
fn someone_who_leaves_halfway_gets_the_rest() {
    let (post, files) = (Post::new(), TempDir::new().unwrap());
    let ((_a, ada), (b, bo)) = (post.person("Ada"), post.person("Bo"));
    let server = friends(&[&ada, &bo]);
    let film = data(60 * MB, 3);
    std::fs::write(files.path().join("film.bin"), &film).unwrap();
    let what = share(&ada, server, &files.path().join("film.bin"));
    wait("some of it", || bo.download_of(&what.id).is_some_and(|now| now.done > 0));
    let bo_key = key(&bo);
    part(bo, &ada);
    wait("it to be left", || waits_for(&ada, &what, &[bo_key]));
    drop(ada);
    let bo = post.open(b.path());
    wait("the rest", || here(&bo, &what).is_some());
    assert!(std::fs::read(here(&bo, &what).unwrap()).unwrap() == film);
}

/// Copies that use the Worker, running on this computer or online. Start it first, see `docs/mailbox.md`.
fn at_cloudflare(dir: &std::path::Path) -> Client {
    let address = std::env::var("EARLYBIRD_TEST_WORKER").unwrap_or("http://127.0.0.1:8787".into());
    Client::start_with(dir, Reach::ThisComputer, Mailbox::Online(address)).unwrap()
}

/// Where Ada keeps her things. She has to be the owner, or nothing is taken from her: given a folder, she is the same person
/// each time.
fn owner(temporary: &TempDir) -> std::path::PathBuf {
    std::env::var_os("EARLYBIRD_TEST_OWNER").map_or(temporary.path().into(), std::path::PathBuf::from)
}

/// Ada and Bo know each other, and Bo has left.
fn bo_has_left(hers: &std::path::Path, his: &std::path::Path) -> (Client, ServerId, Key) {
    let [ada, bo] = [hers, his].map(at_cloudflare);
    println!("Ada is {}", data_encoding::HEXLOWER.encode(&key(&ada)[..16]));
    ada.set_display_name("Ada").unwrap();
    bo.set_display_name("Bo").unwrap();
    let server = friends(&[&ada, &bo]);
    let bo_key = key(&bo);
    std::thread::sleep(Duration::from_secs(4));
    wait("Bo to be let in", || bo.has_mailbox());
    part(bo, &ada);
    (ada, server, bo_key)
}

#[test]
#[ignore = "needs the Worker to run"]
fn messages_wait_at_cloudflare() {
    let dirs = [TempDir::new().unwrap(), TempDir::new().unwrap()];
    let (ada, server, bo_key) = bo_has_left(&owner(&dirs[0]), dirs[1].path());
    let talk = ada.arrange(|node| node.open_talk(bo_key)).unwrap();
    write(&ada, talk, "meet me at the lighthouse");
    say(&ada, server, "hello all");
    wait("all of it to be left", || ada.node().delivery(&talk).mailed == [bo_key] && !ada.is_leaving(&server));
    drop(ada);
    let bo = at_cloudflare(dirs[1].path());
    wait("the messages", || said(&bo, talk) == ["meet me at the lighthouse"] && texts(&bo, server) == ["hello all"]);
}

#[test]
#[ignore = "needs the Worker to run, with R2"]
fn files_wait_at_cloudflare() {
    let files = TempDir::new().unwrap();
    let dirs = [TempDir::new().unwrap(), TempDir::new().unwrap()];
    let hers = owner(&dirs[0]);
    let (ada, server, bo_key) = bo_has_left(&hers, dirs[1].path());
    let film = data(17 * MB + 5, 1);
    std::fs::write(files.path().join("film.bin"), &film).unwrap();
    let what = share(&ada, server, &files.path().join("film.bin"));
    wait("all of it to be left", || waits_for(&ada, &what, &[bo_key]) && !ada.is_leaving(&server));
    drop(ada);
    let bo = at_cloudflare(dirs[1].path());
    wait("the file", || here(&bo, &what).is_some());
    assert!(std::fs::read(here(&bo, &what).unwrap()).unwrap() == film);
    drop(bo);
    let ada = at_cloudflare(&hers);
    wait("the news", || ada.away_with(&what.id).is_none() && !ada.is_handing_out());
}
