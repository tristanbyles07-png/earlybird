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

/// Where ours is. There is none yet.
const ADDRESS: Option<&str> = None;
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
}
