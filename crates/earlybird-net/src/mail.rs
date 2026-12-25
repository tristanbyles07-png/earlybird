//! Asking the mailbox, which keeps things for people who are away. What it is, and what it may do, is in
//! `earlybird-mailbox`.

use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::task::{Context as Turn, Poll, ready};
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use bytes::Bytes;
use data_encoding::BASE64URL_NOPAD;
use earlybird_core::{Key, SecretKey, now_ms};
use earlybird_mailbox::{Answer, Ask, ParcelId, Signed, local};
use sha2::{Digest, Sha256};

use crate::Reach;

/// Where ours is. How it got there is in `docs/mailbox.md`.
const ADDRESS: Option<&str> = Some("https://earlybird-mailbox.earlybird-chat.workers.dev");
/// The folder of the one to use when nothing outside this computer may be contacted.
const TEST_MAILBOX: &str = "EARLYBIRD_TEST_MAILBOX";
/// No answer is longer than a list of parcels, and no piece than this.
const MAX_ANSWER: usize = 16 * 1024 * 1024;
const CONNECT: Duration = Duration::from_secs(15);
const ANSWER: Duration = Duration::from_secs(30);
/// For a piece of 8 MB, over a slow line.
const PIECE: Duration = Duration::from_secs(15 * 60);
/// Has what is asked, signed, while the body is a piece.
const ASKED: &str = "x-earlybird";
/// What comes back from `get` is an answer, and no piece.
const NO_PIECE: u16 = 409;

/// Where to leave things for people who are away.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mailbox {
    /// Nowhere. Everyone has to be here at once.
    None,
    /// In a folder on this computer, for tests. Without an `owner`, everybody may leave things there.
    Folder {
        path: PathBuf,
        owner: Option<Key>,
    },
    Online(String),
}

impl Mailbox {
    pub(crate) fn usual(reach: Reach) -> Self {
        match reach {
            Reach::Internet => ADDRESS.map_or(Self::None, |address| Self::Online(address.into())),
            _ => std::env::var_os(TEST_MAILBOX)
                .map_or(Self::None, |path| Self::Folder { path: path.into(), owner: None }),
        }
    }
}

enum Way {
    Folder(PathBuf, Box<local::Mailbox>),
    Online(reqwest::Client, String),
}

/// The mailbox, asked by us.
pub(crate) struct Mail {
    secret: SecretKey,
    way: Way,
    /// How far the mailbox's clock is ahead of ours.
    ahead: AtomicI64,
}

impl Mail {
    pub fn new(mailbox: &Mailbox, secret: SecretKey) -> Result<Option<Self>> {
        let way = match mailbox {
            Mailbox::None => return Ok(None),
            Mailbox::Folder { path, owner } => {
                Way::Folder(path.clone(), Box::new(local::open(path, *owner).context("cannot open the test mailbox")?))
            }
            Mailbox::Online(address) => {
                // Only the first one counts, and they are all the same.
                let _ = Arc::unwrap_or_clone(iroh::tls::default_provider()).install_default();
                // Only a test runs one on this computer.
                let here = address.starts_with("http://127.0.0.1:");
                let asker = reqwest::Client::builder().user_agent("Earlybird").https_only(!here);
                Way::Online(asker.connect_timeout(CONNECT).build()?, address.trim_end_matches('/').to_owned())
            }
        };
        Ok(Some(Self { secret, way, ahead: AtomicI64::new(0) }))
    }

    pub fn secret(&self) -> &SecretKey {
        &self.secret
    }

    /// The time, as the mailbox has it.
    pub fn now(&self) -> u64 {
        now_ms().saturating_add_signed(self.ahead.load(Ordering::Relaxed))
    }

    fn sign(&self, ask: &Ask) -> Result<Signed> {
        let sign = |input: &[u8]| self.secret.sign(input).to_bytes().to_vec();
        Signed::new(*self.secret.public().as_bytes(), self.now(), ask, sign)
    }

    /// Whether the answer was that our clock is off. It is right from now on.
    fn put_right(&self, answer: &Answer) -> bool {
        let Answer::Clock(theirs) = answer else { return false };
        self.ahead.store(theirs.wrapping_sub(now_ms()) as i64, Ordering::Relaxed);
        true
    }

    /// Asks something, once more if our clock was off.
    pub async fn ask(&self, ask: &Ask) -> Result<Answer> {
        for _ in 0..2 {
            let signed = self.sign(ask)?;
            let answer = match &self.way {
                Way::Folder(path, mailbox) => {
                    is_open(path).await?;
                    mailbox.ask(&signed, now_ms()).await?
                }
                Way::Online(asker, address) => {
                    let ask = asker.post(format!("{address}/ask")).timeout(ANSWER).body(postcard::to_stdvec(&signed)?);
                    postcard::from_bytes(&whole(ask).await?).context("the mailbox's answer makes no sense")?
                }
            };
            if !self.put_right(&answer) {
                return Ok(answer);
            }
        }
        bail!("the mailbox does not agree with this computer's clock")
    }

    /// Leaves a piece of a file. It goes slowly for as long as `in_call` says so, to leave room for voices.
    pub async fn put(
        &self,
        id: ParcelId,
        piece: u32,
        data: Vec<u8>,
        in_call: impl Fn() -> bool + Send + Sync + Clone + Unpin + 'static,
    ) -> Result<Answer> {
        let ask = Ask::Put { id, piece, bytes: data.len() as u32, sha256: Sha256::digest(&data).into() };
        let data = Bytes::from(data);
        for _ in 0..2 {
            let signed = self.sign(&ask)?;
            let answer = match &self.way {
                Way::Folder(path, mailbox) => {
                    is_open(path).await?;
                    has_piece(path, piece)?;
                    mailbox.take(&signed, data.to_vec(), now_ms()).await?
                }
                Way::Online(asker, address) => {
                    let asked = BASE64URL_NOPAD.encode(&postcard::to_stdvec(&signed)?);
                    let body = reqwest::Body::wrap(Slowed::new(data.clone(), in_call.clone()));
                    let ask = asker.post(format!("{address}/put")).timeout(PIECE).header(ASKED, asked).body(body);
                    postcard::from_bytes(&whole(ask).await?).context("the mailbox's answer makes no sense")?
                }
            };
            if !self.put_right(&answer) {
                return Ok(answer);
            }
        }
        bail!("the mailbox does not agree with this computer's clock")
    }

    /// A piece of a file, unless it is no longer there.
    pub async fn get(&self, id: ParcelId, piece: u32) -> Result<Option<Vec<u8>>> {
        for _ in 0..2 {
            let signed = self.sign(&Ask::Get { id, piece })?;
            let answer = match &self.way {
                Way::Folder(path, mailbox) => {
                    is_open(path).await?;
                    has_piece(path, piece)?;
                    match mailbox.hand_out(&signed, now_ms()).await? {
                        Ok(piece) => return Ok(Some(piece)),
                        Err(answer) => answer,
                    }
                }
                Way::Online(asker, address) => {
                    let ask = asker.post(format!("{address}/get")).timeout(PIECE).body(postcard::to_stdvec(&signed)?);
                    let answer = ask.send().await.context("the mailbox does not answer")?;
                    let is_piece = answer.status().is_success();
                    ensure!(is_piece || answer.status() == NO_PIECE, "the mailbox says {}", answer.status());
                    let body = all_of(answer).await?;
                    if is_piece {
                        return Ok(Some(body));
                    }
                    postcard::from_bytes(&body).context("the mailbox's answer makes no sense")?
                }
            };
            if !self.put_right(&answer) {
                ensure!(answer == Answer::Gone, "the mailbox does not hand it out: {answer:?}");
                return Ok(None);
            }
        }
        bail!("the mailbox does not agree with this computer's clock")
    }
}

/// The answer to a request, all of it.
async fn whole(ask: reqwest::RequestBuilder) -> Result<Vec<u8>> {
    let answer = ask.send().await.context("the mailbox does not answer")?;
    ensure!(answer.status().is_success(), "the mailbox says {}", answer.status());
    all_of(answer).await
}

async fn all_of(mut answer: reqwest::Response) -> Result<Vec<u8>> {
    let mut whole = Vec::new();
    while let Some(part) = answer.chunk().await? {
        whole.extend_from_slice(&part);
        ensure!(whole.len() <= MAX_ANSWER, "the mailbox's answer is too long");
    }
    Ok(whole)
}

/// Tests put these files in the folder, to see what we do about a mailbox that fails.
async fn is_open(folder: &Path) -> Result<()> {
    if folder.join("slow").exists() {
        tokio::time::sleep(ANSWER).await;
    }
    ensure!(!folder.join("closed").exists(), "the mailbox does not answer");
    Ok(())
}

/// A piece on its way out. During a call it goes slowly, as a line at home that is full holds up the voices.
struct Slowed<F> {
    left: Bytes,
    in_call: F,
    wait: Option<Pin<Box<tokio::time::Sleep>>>,
}

impl<F> Slowed<F> {
    const CHUNK: usize = 16 * 1024;
    /// Bytes a second during a call.
    const SLOW: f64 = 128_000.0;

    fn new(left: Bytes, in_call: F) -> Self {
        Self { left, in_call, wait: None }
    }
}

impl<F: Fn() -> bool + Unpin> http_body::Body for Slowed<F> {
    type Data = Bytes;
    type Error = std::convert::Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        turn: &mut Turn<'_>,
    ) -> Poll<Option<Result<http_body::Frame<Bytes>, Self::Error>>> {
        if let Some(wait) = &mut self.wait {
            ready!(wait.as_mut().poll(turn));
            self.wait = None;
        }
        if self.left.is_empty() {
            return Poll::Ready(None);
        }
        let some = self.left.len().min(Self::CHUNK);
        if (self.in_call)() {
            self.wait = Some(Box::pin(tokio::time::sleep(Duration::from_secs_f64(some as f64 / Self::SLOW))));
        }
        let some = self.left.split_to(some);
        Poll::Ready(Some(Ok(http_body::Frame::data(some))))
    }

    fn is_end_stream(&self) -> bool {
        self.left.is_empty()
    }

    /// Said beforehand, as the mailbox has to know.
    fn size_hint(&self) -> http_body::SizeHint {
        http_body::SizeHint::with_exact(self.left.len() as u64)
    }
}

/// The file `few` says how many pieces of a file work.
fn has_piece(folder: &Path, piece: u32) -> Result<()> {
    let few = std::fs::read_to_string(folder.join("few")).ok().and_then(|few| few.trim().parse::<u32>().ok());
    ensure!(few.is_none_or(|few| piece < few), "the connection broke");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_wrong_clock_is_put_right() {
        let folder = tempfile::tempdir().unwrap();
        let mailbox = Mailbox::Folder { path: folder.path().into(), owner: None };
        let mail = Mail::new(&mailbox, SecretKey::generate()).unwrap().unwrap();
        mail.ahead.store(-3 * 60 * 60 * 1000, Ordering::Relaxed);
        let nothing = Answer::Waiting { parcels: Vec::new(), let_in: true };
        assert_eq!(mail.ask(&Ask::Waiting).await.unwrap(), nothing);
        assert!(mail.now().abs_diff(now_ms()) < 1000);
        std::fs::write(folder.path().join("closed"), "").unwrap();
        assert!(mail.ask(&Ask::Waiting).await.is_err());
    }

    /// The Worker keeps the same rules as the one on this PC. Start it first, see `docs/mailbox.md`.
    #[tokio::test]
    #[ignore = "needs the Worker to run on this computer"]
    async fn a_worker_does_the_same() {
        let address = std::env::var("EARLYBIRD_TEST_WORKER").unwrap_or("http://127.0.0.1:8787".into());
        let address = Mailbox::Online(address);
        let someone = || Mail::new(&address, SecretKey::generate()).unwrap().unwrap();
        let key = |mail: &Mail| *mail.secret.public().as_bytes();
        let ([ada, bo, eve], [first, second]) = ([someone(), someone(), someone()], [rand_id(), rand_id()]);
        // The first to come finds no tables yet, and makes them.
        let _ = eve.ask(&Ask::Waiting).await;
        ada.ahead.store(-3 * 60 * 60 * 1000, Ordering::Relaxed);
        let to = vec![(key(&bo), vec![1, 2, 3])];
        let leave = Ask::Leave { id: first, to: to.clone(), contents: vec![7; 200_000] };
        assert_eq!(ada.ask(&leave).await.unwrap(), Answer::Done);
        assert_eq!(ada.ask(&leave).await.unwrap(), Answer::Done, "the second time comes to the same");
        let waiting = async |who: &Mail| match who.ask(&Ask::Waiting).await.unwrap() {
            Answer::Waiting { parcels, .. } => parcels.into_iter().map(|one| one.id).collect::<Vec<_>>(),
            other => panic!("{other:?}"),
        };
        assert_eq!((waiting(&bo).await, waiting(&eve).await), (vec![first], vec![]));
        assert_eq!(bo.ask(&Ask::Open { id: first }).await.unwrap(), Answer::Contents(vec![7; 200_000]));
        assert_eq!(eve.ask(&Ask::Open { id: first }).await.unwrap(), Answer::Gone);
        let known = ada.ask(&Ask::Known { people: vec![key(&bo), [9; 32]] }).await.unwrap();
        assert_eq!(known, Answer::Known(vec![key(&bo)]));

        // A file, in two pieces.
        let pieces = [vec![5; earlybird_mailbox::PIECE + 40], vec![6; 100]];
        let bytes = pieces.iter().map(|piece| piece.len() as u64).sum();
        let file = Ask::LeaveFile { id: second, to, contents: vec![8], pieces: 2, bytes };
        assert_eq!(ada.ask(&file).await.unwrap(), Answer::Done);
        assert_eq!(ada.put(second, 0, pieces[0].clone(), || false).await.unwrap(), Answer::Done);
        assert_eq!(waiting(&bo).await, [first], "it is not whole");
        assert!(matches!(ada.ask(&Ask::Finish { id: second }).await.unwrap(), Answer::Refused(_)));
        assert_eq!(eve.put(second, 1, pieces[1].clone(), || false).await.unwrap(), Answer::Gone);
        // Damaged on the way.
        let sha256 = Sha256::digest(&pieces[1]).into();
        let signed = ada.sign(&Ask::Put { id: second, piece: 1, bytes: 100, sha256 }).unwrap();
        let asked = BASE64URL_NOPAD.encode(&postcard::to_stdvec(&signed).unwrap());
        let Way::Online(asker, at) = &ada.way else { panic!() };
        let damaged = asker.post(format!("{at}/put")).header(ASKED, asked).body(vec![0; 100]);
        let answer: Answer = postcard::from_bytes(&whole(damaged).await.unwrap()).unwrap();
        assert!(matches!(answer, Answer::Refused(_)), "{answer:?}");
        let started = std::time::Instant::now();
        assert_eq!(ada.put(second, 1, pieces[1].clone(), || true).await.unwrap(), Answer::Done);
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(ada.ask(&Ask::Finish { id: second }).await.unwrap(), Answer::Done);
        for (number, piece) in pieces.iter().enumerate() {
            assert!(bo.get(second, number as u32).await.unwrap().as_ref() == Some(piece));
        }
        assert_eq!(eve.get(second, 0).await.unwrap(), None);
        let still = ada.ask(&Ask::StillThere { ids: vec![first, second] }).await.unwrap();
        let Answer::StillThere(left) = still else { panic!() };
        assert!(left.len() == 2 && left.iter().all(|left| left.whole && left.waiting == [key(&bo)]));

        assert_eq!(bo.ask(&Ask::Collected { ids: vec![first] }).await.unwrap(), Answer::Done);
        assert_eq!(ada.ask(&Ask::TakeBack { ids: vec![second] }).await.unwrap(), Answer::Done);
        assert!(waiting(&bo).await.is_empty() && bo.get(second, 0).await.unwrap().is_none());
    }

    fn rand_id() -> ParcelId {
        *SecretKey::generate().to_bytes().first_chunk().unwrap()
    }
}
