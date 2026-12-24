use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

use super::*;
use crate::local::{self, Mailbox};
use crate::{FRESH_MS, Signed};

const ADA: Key = [1; 32];
const BO: Key = [2; 32];
const CY: Key = [3; 32];
const EVE: Key = [9; 32];
const NOW: u64 = 1_800_000_000_000;

fn mailbox(owner: Option<Key>) -> (TempDir, Mailbox) {
    let folder = TempDir::new().unwrap();
    let mailbox = local::open(folder.path(), owner).unwrap();
    (folder, mailbox)
}

fn to(people: &[Key]) -> Vec<(Key, Vec<u8>)> {
    people.iter().map(|key| (*key, vec![key[0]; 72])).collect()
}

async fn ask(mailbox: &Mailbox, who: Key, ask: Ask) -> Answer {
    mailbox.answer(&who, ask, NOW).await.unwrap()
}

async fn leave(mailbox: &Mailbox, who: Key, id: u8, people: &[Key], bytes: usize) -> Answer {
    ask(mailbox, who, Ask::Leave { id: [id; 16], to: to(people), contents: vec![id; bytes] }).await
}

async fn waiting(mailbox: &Mailbox, who: Key) -> Vec<Waiting> {
    match ask(mailbox, who, Ask::Waiting).await {
        Answer::Waiting { parcels, .. } => parcels,
        other => panic!("{other:?}"),
    }
}

async fn announce(mailbox: &Mailbox, who: Key, id: u8, people: &[Key], pieces: u32, bytes: u64) -> Answer {
    ask(mailbox, who, Ask::LeaveFile { id: [id; 16], to: to(people), contents: vec![id], pieces, bytes }).await
}

async fn put(mailbox: &Mailbox, who: Key, id: u8, piece: u32, data: &[u8]) -> Answer {
    let sha256 = Sha256::digest(data).into();
    mailbox.put(&who, [id; 16], piece, data.len() as u32, sha256, data.to_vec()).await.unwrap()
}

fn pieces_on_disk(folder: &TempDir) -> usize {
    std::fs::read_dir(folder.path().join("pieces")).unwrap().count()
}

#[tokio::test]
async fn what_is_left_is_there_until_everyone_has_it() {
    let (_folder, mailbox) = mailbox(None);
    assert_eq!(leave(&mailbox, ADA, 7, &[BO, CY], 10).await, Answer::Done);
    // Left again, as when the answer got lost.
    assert_eq!(leave(&mailbox, ADA, 7, &[BO, CY], 10).await, Answer::Done);
    let found = waiting(&mailbox, BO).await;
    let expected = Waiting { id: [7; 16], from: ADA, key: vec![2; 72], pieces: 0, bytes: 14, left_ms: NOW };
    assert_eq!(found, [expected]);
    assert_eq!(ask(&mailbox, BO, Ask::Open { id: [7; 16] }).await, Answer::Contents(vec![7; 10]));

    assert_eq!(ask(&mailbox, BO, Ask::Collected { ids: vec![[7; 16]] }).await, Answer::Done);
    assert!(waiting(&mailbox, BO).await.is_empty());
    assert_eq!(waiting(&mailbox, CY).await.len(), 1);
    let left = Left { id: [7; 16], waiting: vec![CY], whole: true, pieces: vec![] };
    assert_eq!(ask(&mailbox, ADA, Ask::StillThere { ids: vec![[7; 16]] }).await, Answer::StillThere(vec![left]));

    ask(&mailbox, CY, Ask::Collected { ids: vec![[7; 16]] }).await;
    assert_eq!(ask(&mailbox, ADA, Ask::StillThere { ids: vec![[7; 16]] }).await, Answer::StillThere(vec![]));
    assert!(mailbox.table.rows("SELECT id FROM parcels", &[]).await.unwrap().is_empty());

    leave(&mailbox, ADA, 8, &[BO], 10).await;
    ask(&mailbox, ADA, Ask::TakeBack { ids: vec![[8; 16]] }).await;
    assert!(waiting(&mailbox, BO).await.is_empty());
}

#[tokio::test]
async fn a_file_is_seen_once_it_is_whole() {
    let (folder, mailbox) = mailbox(None);
    assert_eq!(announce(&mailbox, ADA, 5, &[BO], 2, 7).await, Answer::Done);
    assert_eq!(put(&mailbox, ADA, 5, 0, b"half").await, Answer::Done);
    assert!(waiting(&mailbox, BO).await.is_empty());
    assert!(matches!(ask(&mailbox, ADA, Ask::Finish { id: [5; 16] }).await, Answer::Refused(_)));
    assert!(mailbox.get(&BO, [5; 16], 0).await.unwrap().is_none());
    let there = Left { id: [5; 16], waiting: vec![BO], whole: false, pieces: vec![0] };
    assert_eq!(ask(&mailbox, ADA, Ask::StillThere { ids: vec![[5; 16]] }).await, Answer::StillThere(vec![there]));

    // More than was announced, a piece too many, and one that is not what it should be.
    assert!(matches!(put(&mailbox, ADA, 5, 1, b"four").await, Answer::Refused(_)));
    assert!(matches!(put(&mailbox, ADA, 5, 2, b"x").await, Answer::Refused(_)));
    let damaged = mailbox.put(&ADA, [5; 16], 1, 3, [0; 32], b"end".to_vec()).await.unwrap();
    assert!(matches!(damaged, Answer::Refused(_)));

    assert_eq!(put(&mailbox, ADA, 5, 1, b"end").await, Answer::Done);
    assert_eq!(ask(&mailbox, ADA, Ask::Finish { id: [5; 16] }).await, Answer::Done);
    assert_eq!(waiting(&mailbox, BO).await[0].pieces, 2);
    assert_eq!(mailbox.get(&BO, [5; 16], 1).await.unwrap(), Some(b"end".to_vec()));

    // Cy went away too in the meantime.
    assert_eq!(ask(&mailbox, ADA, Ask::AlsoFor { id: [5; 16], to: to(&[CY]) }).await, Answer::Done);
    ask(&mailbox, BO, Ask::Collected { ids: vec![[5; 16]] }).await;
    assert_eq!(mailbox.get(&CY, [5; 16], 0).await.unwrap(), Some(b"half".to_vec()));
    assert_eq!(pieces_on_disk(&folder), 2);
    ask(&mailbox, CY, Ask::Collected { ids: vec![[5; 16]] }).await;
    assert_eq!(pieces_on_disk(&folder), 0);
    assert_eq!(ask(&mailbox, ADA, Ask::AlsoFor { id: [5; 16], to: to(&[CY]) }).await, Answer::Gone);
}

#[tokio::test]
async fn only_those_let_in_can_leave_things() {
    let (_folder, mailbox) = mailbox(Some(ADA));
    assert_eq!(leave(&mailbox, BO, 1, &[ADA], 5).await, Answer::NotLetIn);
    assert_eq!(announce(&mailbox, BO, 1, &[ADA], 1, 5).await, Answer::NotLetIn);
    assert_eq!(ask(&mailbox, BO, Ask::Vouch { people: vec![EVE] }).await, Answer::NotLetIn);
    // Anyone can be left something, and collect it.
    assert_eq!(leave(&mailbox, ADA, 1, &[BO], 5).await, Answer::Done);
    assert_eq!(waiting(&mailbox, BO).await.len(), 1);

    assert_eq!(ask(&mailbox, ADA, Ask::Vouch { people: vec![BO] }).await, Answer::Done);
    assert_eq!(leave(&mailbox, BO, 2, &[ADA], 5).await, Answer::Done);
    // He has not looked since he was let in.
    let known = || Ask::Known { people: vec![ADA, BO, EVE] };
    assert_eq!(ask(&mailbox, ADA, known()).await, Answer::Known(vec![]));
    waiting(&mailbox, BO).await;
    assert_eq!(ask(&mailbox, ADA, known()).await, Answer::Known(vec![BO]));
    assert_eq!(ask(&mailbox, EVE, known()).await, Answer::NotLetIn);
    assert_eq!(ask(&mailbox, EVE, Ask::Waiting).await, Answer::Waiting { parcels: vec![], let_in: false });
    // And on it goes.
    assert_eq!(ask(&mailbox, BO, Ask::Vouch { people: vec![CY] }).await, Answer::Done);
    assert_eq!(leave(&mailbox, CY, 3, &[ADA], 5).await, Answer::Done);

    let many = |from: u8, count: u8| (from..from + count).map(|n| [n; 32]).collect::<Vec<Key>>();
    assert_eq!(ask(&mailbox, ADA, Ask::Vouch { people: many(20, 199) }).await, Answer::Done);
    assert_eq!(ask(&mailbox, ADA, Ask::Vouch { people: many(20, 199) }).await, Answer::Done, "nobody new");
    assert_eq!(ask(&mailbox, ADA, Ask::Vouch { people: vec![[250; 32]] }).await, Answer::Full);

    mailbox.table.change(vec![("INSERT INTO kept_out VALUES (?1)", vec![hex(&CY)])]).await.unwrap();
    assert_eq!(leave(&mailbox, CY, 4, &[ADA], 5).await, Answer::NotLetIn);
    ask(&mailbox, BO, Ask::Vouch { people: vec![CY] }).await;
    assert_eq!(leave(&mailbox, CY, 4, &[ADA], 5).await, Answer::NotLetIn);
}

#[tokio::test]
async fn nobody_sees_what_is_someone_elses() {
    let (_folder, mailbox) = mailbox(None);
    leave(&mailbox, ADA, 1, &[BO], 5).await;
    announce(&mailbox, ADA, 2, &[BO], 1, 3).await;
    put(&mailbox, ADA, 2, 0, b"abc").await;
    assert_eq!(put(&mailbox, EVE, 2, 0, b"xyz").await, Answer::Gone);
    assert_eq!(ask(&mailbox, EVE, Ask::Finish { id: [2; 16] }).await, Answer::Gone);
    ask(&mailbox, ADA, Ask::Finish { id: [2; 16] }).await;

    let both = || vec![[1; 16], [2; 16]];
    assert!(waiting(&mailbox, EVE).await.is_empty());
    assert_eq!(ask(&mailbox, EVE, Ask::Open { id: [1; 16] }).await, Answer::Gone);
    assert_eq!(mailbox.get(&EVE, [2; 16], 0).await.unwrap(), None);
    assert_eq!(ask(&mailbox, EVE, Ask::AlsoFor { id: [1; 16], to: to(&[EVE]) }).await, Answer::Gone);
    assert_eq!(ask(&mailbox, EVE, Ask::StillThere { ids: both() }).await, Answer::StillThere(vec![]));
    ask(&mailbox, EVE, Ask::Collected { ids: both() }).await;
    ask(&mailbox, EVE, Ask::TakeBack { ids: both() }).await;
    assert!(matches!(leave(&mailbox, EVE, 1, &[BO], 5).await, Answer::Refused(_)));
    assert_eq!(waiting(&mailbox, BO).await.len(), 2);
    assert_eq!(mailbox.get(&BO, [2; 16], 0).await.unwrap(), Some(b"abc".to_vec()));
}

#[tokio::test]
async fn it_never_holds_more_than_it_may() {
    let (_folder, mut mailbox) = mailbox(None);
    // As they are kept: 30 bytes take 40.
    mailbox.limits = Limits { files: 100, files_each: 60, letters: 100, letters_each: 80, vouches: 200 };
    assert_eq!(leave(&mailbox, ADA, 1, &[BO], 30).await, Answer::Done);
    assert_eq!(leave(&mailbox, ADA, 2, &[BO], 30).await, Answer::Done);
    assert_eq!(leave(&mailbox, ADA, 3, &[BO], 30).await, Answer::Full, "her share is used up");
    assert_eq!(leave(&mailbox, CY, 4, &[BO], 30).await, Answer::Full, "there is no room for anyone");
    // Files have a place of their own.
    assert_eq!(announce(&mailbox, ADA, 5, &[BO], 1, 60).await, Answer::Done);
    assert_eq!(announce(&mailbox, ADA, 6, &[BO], 1, 1).await, Answer::Full);
    assert_eq!(announce(&mailbox, CY, 7, &[BO], 1, 41).await, Answer::Full);
    assert_eq!(announce(&mailbox, CY, 7, &[BO], 1, 40).await, Answer::Done);

    ask(&mailbox, BO, Ask::Collected { ids: vec![[1; 16]] }).await;
    assert_eq!(leave(&mailbox, CY, 4, &[BO], 30).await, Answer::Done);
    ask(&mailbox, ADA, Ask::TakeBack { ids: vec![[5; 16]] }).await;
    assert_eq!(announce(&mailbox, ADA, 6, &[BO], 1, 1).await, Answer::Done);

    let nobody = Ask::Leave { id: [8; 16], to: vec![], contents: vec![] };
    assert!(matches!(ask(&mailbox, ADA, nobody).await, Answer::Refused(_)));
    assert!(matches!(leave(&mailbox, ADA, 8, &[BO], MAX_CONTENTS + 1).await, Answer::Refused(_)));
    assert!(matches!(announce(&mailbox, ADA, 8, &[BO], 20, MAX_FILE + 1).await, Answer::Refused(_)));
}

#[tokio::test]
async fn old_parcels_go() {
    let (folder, mailbox) = mailbox(None);
    leave(&mailbox, ADA, 1, &[BO], 5).await;
    for id in [2, 3] {
        announce(&mailbox, ADA, id, &[BO], 1, 3).await;
        put(&mailbox, ADA, id, 0, b"abc").await;
    }
    ask(&mailbox, ADA, Ask::Finish { id: [2; 16] }).await;
    mailbox.tidy(NOW + UNFINISHED_MS - 1).await.unwrap();
    assert_eq!(pieces_on_disk(&folder), 2);
    mailbox.tidy(NOW + UNFINISHED_MS).await.unwrap();
    assert_eq!(pieces_on_disk(&folder), 1, "the one that never arrived entirely");
    mailbox.tidy(NOW + KEEP_MS - 1).await.unwrap();
    assert_eq!(waiting(&mailbox, BO).await.len(), 2);
    assert!(!mailbox.tidy(NOW + KEEP_MS).await.unwrap());
    assert!(waiting(&mailbox, BO).await.is_empty() && pieces_on_disk(&folder) == 0);
    let used = mailbox.table.rows("SELECT sum(bytes) FROM used", &[]).await.unwrap();
    assert_eq!(used, [[Value::Number(0)]]);
}

#[test]
fn asks_are_signed_and_fresh() {
    let secret = SigningKey::from_bytes(&[4; 32]);
    let key = secret.verifying_key().to_bytes();
    let signed = Signed::new(key, NOW, &Ask::Waiting, |input| secret.sign(input).to_bytes().to_vec()).unwrap();
    assert_eq!(signed.check(NOW), Ok(Ask::Waiting));
    assert_eq!(signed.check(NOW - FRESH_MS), Ok(Ask::Waiting));
    assert_eq!(signed.check(NOW + 360_000), Err(Answer::Clock(NOW + 360_000)));

    let someone = SigningKey::from_bytes(&[5; 32]).verifying_key().to_bytes();
    let open = postcard::to_stdvec(&Ask::Open { id: [1; 16] }).unwrap();
    for wrong in [
        Signed { key: someone, ..signed.clone() },
        Signed { at_ms: NOW + 1, ..signed.clone() },
        Signed { ask: open, ..signed.clone() },
        Signed { sig: vec![0; 64], ..signed.clone() },
        Signed { sig: vec![], ..signed.clone() },
    ] {
        assert!(matches!(wrong.check(NOW), Err(Answer::Refused(_))));
    }
}
