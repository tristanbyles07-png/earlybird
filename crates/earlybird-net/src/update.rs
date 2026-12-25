//! Looking for a newer version of Earlybird among its releases on GitHub, and fetching it.
//!
//! What is fetched is checked against the SHA-256 that GitHub gives for it. That shows it arrived whole, not who made
//! it. For that a release is signed with a key that is not on GitHub, once `release.pub` says which: from then on nothing
//! else is offered. While that file is empty, whoever can publish a release there decides what is offered here.

use std::fmt;
use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use data_encoding::HEXLOWER_PERMISSIVE;
use earlybird_core::SecretKey;
use iroh::{PublicKey, Signature};
use serde::Deserialize;
use sha2::{Digest, Sha256};

/// Where to get it by hand.
pub const PAGE: &str = "https://github.com/tristanbyles07-png/earlybird/releases/latest";
const FEED: &str = "https://api.github.com/repos/tristanbyles07-png/earlybird/releases/latest";
const FILES: &str = "https://github.com/tristanbyles07-png/earlybird/releases/download/";
/// What the program is called in a release.
const PROGRAM: &str = "earlybird.exe";

/// The signature that belongs to it.
const SIGNATURE: &str = "earlybird.exe.sig";
/// The public half of the key that releases are signed with, or nothing yet.
const KEY: &str = include_str!("release.pub");
/// Starts everything that key signs.
const DOMAIN: &str = "earlybird release 1";

/// No answer about a release is longer, and no program is larger.
const MAX_FEED: u64 = 1 << 20;
const MAX_PROGRAM: u64 = 1 << 30;
const MAX_SIGNATURE: u64 = 1000;
const CONNECT: Duration = Duration::from_secs(15);
/// The most time there may be between two parts of an answer.
const SILENCE: Duration = Duration::from_secs(30);

/// Such as 1.2.3.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version([u32; 3]);

impl Version {
    /// Reads 1.2.3, or v1.2.3 as releases are called. Nothing else is a version.
    pub fn read(text: &str) -> Option<Self> {
        let mut numbers = text.strip_prefix('v').unwrap_or(text).split('.').map(|number| number.parse().ok());
        let version = [numbers.next()??, numbers.next()??, numbers.next()??];
        numbers.next().is_none().then_some(Self(version))
    }

    pub fn ours() -> Self {
        Self::read(env!("CARGO_PKG_VERSION")).expect("our own version is one")
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

/// Where releases are.
#[derive(Clone, Debug)]
pub struct Source {
    feed: String,
    /// What the address of every file starts with.
    files: String,
    encrypted: bool,
    /// Who has to have signed what is offered, as text.
    key: String,
}

/// The public half of a key, as `release.pub` has it.
pub fn public_key(secret: &SecretKey) -> String {
    HEXLOWER_PERMISSIVE.encode(secret.public().as_bytes())
}

/// What is signed: the version too, so that an old release cannot be offered as a new one.
fn statement(version: Version, sha256: &[u8]) -> Vec<u8> {
    [format!("{DOMAIN}\n{version}\n").as_bytes(), sha256].concat()
}

/// Signs a release, for `earlybird.exe.sig`. Refused with a key that copies out there would not believe.
pub fn sign(secret: &SecretKey, version: Version, sha256: &[u8]) -> Result<String> {
    ensure!(public_key(secret) == KEY.trim(), "that is not the key in release.pub");
    Ok(signature(secret, version, sha256))
}

fn signature(secret: &SecretKey, version: Version, sha256: &[u8]) -> String {
    HEXLOWER_PERMISSIVE.encode(&secret.sign(&statement(version, sha256)).to_bytes())
}

fn verify(key: &str, version: Version, sha256: &[u8], signature: &[u8]) -> Result<()> {
    let wrong = "the new version is not signed by whoever makes Earlybird, so it is not offered";
    let key: Option<[u8; 32]> = HEXLOWER_PERMISSIVE.decode(key.as_bytes()).ok().and_then(|key| key.try_into().ok());
    let key = PublicKey::from_bytes(&key.context("release.pub makes no sense")?)?;
    let signature = HEXLOWER_PERMISSIVE.decode(signature.trim_ascii()).ok().and_then(|bytes| bytes.try_into().ok());
    let signature = Signature::from_bytes(&signature.context(wrong)?);
    key.verify(&statement(version, sha256), &signature).ok().context(wrong)
}

impl Source {
    pub fn github() -> Self {
        Self { feed: FEED.into(), files: FILES.into(), encrypted: true, key: KEY.trim().into() }
    }

    /// A stand-in on this computer, such as `http://127.0.0.1:8000`, for tests.
    pub fn stand_in(address: &str) -> Self {
        Self {
            feed: format!("{address}/latest"),
            files: format!("{address}/files/"),
            encrypted: false,
            key: String::new(),
        }
    }
}

/// A version that can be fetched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    /// What changed, as it was written for the release.
    pub notes: String,
    pub bytes: u64,
    address: String,
    sha256: Vec<u8>,
}

#[derive(Deserialize)]
struct Feed {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    browser_download_url: String,
    #[serde(default)]
    digest: Option<String>,
}

/// Makes sense of GitHub's answer. Nothing if it is not newer than `than`. With it comes where its signature is.
fn read(answer: &[u8], source: &Source, than: Version) -> Result<Option<(Release, Option<String>)>> {
    let feed: Feed = serde_json::from_slice(answer).context("the answer makes no sense")?;
    let version = Version::read(&feed.tag_name).context("the newest release has no version")?;
    if version <= than {
        return Ok(None);
    }
    let signed = feed.assets.iter().find(|asset| asset.name == SIGNATURE).map(|asset| &asset.browser_download_url);
    let signed = signed.filter(|address| address.starts_with(&source.files)).cloned();
    let program = feed.assets.into_iter().find(|asset| asset.name == PROGRAM);
    let program = program.context("the newest release has no program yet")?;
    ensure!(program.browser_download_url.starts_with(&source.files), "the program is somewhere else than expected");
    ensure!((1..=MAX_PROGRAM).contains(&program.size), "the program has an odd size");
    let sha256 = program.digest.as_deref().and_then(|digest| digest.strip_prefix("sha256:"));
    let sha256 = sha256.and_then(|digits| HEXLOWER_PERMISSIVE.decode(digits.as_bytes()).ok());
    let sha256 = sha256.filter(|hash| hash.len() == 32).context("the program has no checksum")?;
    let notes = feed.body.unwrap_or_default();
    let release = Release { version, notes, bytes: program.size, address: program.browser_download_url, sha256 };
    Ok(Some((release, signed)))
}

fn asker(source: &Source) -> Result<reqwest::Client> {
    // Only the first one counts, and they are all the same.
    let _ = Arc::unwrap_or_clone(iroh::tls::default_provider()).install_default();
    let asker = reqwest::Client::builder()
        .user_agent("Earlybird")
        .https_only(source.encrypted)
        .connect_timeout(CONNECT)
        .read_timeout(SILENCE);
    Ok(asker.build()?)
}

/// Runs something that needs the network, here and now.
fn wait_for<T>(work: impl Future<Output = Result<T>>) -> Result<T> {
    tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(work)
}

/// The newest release, if it is newer than `than`. Waits for the answer, so not for the thread that draws.
pub fn newer(source: &Source, than: Version) -> Result<Option<Release>> {
    wait_for(async {
        let ask = asker(source)?.get(&source.feed).header("Accept", "application/vnd.github+json");
        let mut answer = ask.send().await.context("GitHub does not answer")?;
        if answer.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        ensure!(answer.status().is_success(), "GitHub says {}", answer.status());
        let Some((release, signed)) = read(&whole(&mut answer, MAX_FEED).await?, source, than)? else {
            return Ok(None);
        };
        if !source.key.is_empty() {
            let signed = signed.context("the newest release is not signed yet")?;
            let mut answer = asker(source)?.get(signed).send().await.context("GitHub does not answer")?;
            ensure!(answer.status().is_success(), "GitHub says {}", answer.status());
            verify(&source.key, release.version, &release.sha256, &whole(&mut answer, MAX_SIGNATURE).await?)?;
        }
        Ok(Some(release))
    })
}

async fn whole(answer: &mut reqwest::Response, most: u64) -> Result<Vec<u8>> {
    let mut whole = Vec::new();
    while let Some(part) = answer.chunk().await? {
        whole.extend_from_slice(&part);
        ensure!(whole.len() as u64 <= most, "GitHub's answer is too long");
    }
    Ok(whole)
}

/// Fetches the program of a release into `to`, and checks it. `so_far` counts its bytes. If this fails, there is
/// nothing left there. Waits until it is done, so not for the thread that draws.
pub fn fetch(source: &Source, release: &Release, to: &Path, so_far: &AtomicU64) -> Result<()> {
    let mut file = File::create(to).with_context(|| format!("cannot write {}", to.display()))?;
    let fetched = wait_for(async {
        let mut answer = asker(source)?.get(&release.address).send().await.context("GitHub does not answer")?;
        ensure!(answer.status().is_success(), "GitHub says {}", answer.status());
        let (mut hash, mut bytes) = (Sha256::new(), 0);
        while let Some(part) = answer.chunk().await.context("the connection broke")? {
            bytes += part.len() as u64;
            ensure!(bytes <= release.bytes, "more arrived than there should be");
            hash.update(&part);
            file.write_all(&part).context("cannot write the new version")?;
            so_far.store(bytes, Ordering::Relaxed);
        }
        ensure!(bytes == release.bytes, "not all of it arrived");
        ensure!(hash.finalize()[..] == release.sha256[..], "it was damaged on the way");
        file.sync_all().context("cannot write the new version")
    });
    drop(file);
    if fetched.is_err() {
        let _ = std::fs::remove_file(to);
    }
    fetched
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    use super::*;

    fn version(text: &str) -> Version {
        Version::read(text).unwrap()
    }

    #[test]
    fn versions_have_an_order() {
        assert!(version("v0.1.10") > version("0.1.9") && version("1.0.0") > version("0.99.99"));
        assert_eq!(version("v1.2.3").to_string(), "1.2.3");
        assert!(["", "v", "1.2", "1.2.3.4", "1.2.3-beta", "a.b.c"].iter().all(|text| Version::read(text).is_none()));
    }

    fn answer(tag: &str, name: &str, at: &str, bytes: usize, digest: &str) -> String {
        format!(
            r#"{{"tag_name":"{tag}","body":"What changed","draft":false,"assets":[{{"name":"notes.txt","size":3,
            "browser_download_url":"x"}},{{"name":"{name}","size":{bytes},"browser_download_url":"{at}",
            "digest":"{digest}"}}]}}"#
        )
    }

    #[test]
    fn only_a_newer_whole_release_is_offered() {
        let (source, hash) = (Source::github(), format!("sha256:{}", "ab".repeat(32)));
        let at = format!("{FILES}v0.2.0/earlybird.exe");
        let ask = |answer: String| read(answer.as_bytes(), &source, version("0.1.0"));
        let (found, signed) = ask(answer("v0.2.0", PROGRAM, &at, 7, &hash)).unwrap().unwrap();
        assert_eq!(signed, None);
        assert_eq!((found.version, found.notes.as_str(), found.bytes), (version("0.2.0"), "What changed", 7));
        assert_eq!(ask(answer("v0.1.0", PROGRAM, &at, 7, &hash)).unwrap(), None);
        assert_eq!(ask(answer("v0.0.9", PROGRAM, &at, 7, &hash)).unwrap(), None);
        for wrong in [
            answer("newest", PROGRAM, &at, 7, &hash),
            answer("v0.2.0", "other.exe", &at, 7, &hash),
            answer("v0.2.0", PROGRAM, "https://example.com/earlybird.exe", 7, &hash),
            answer("v0.2.0", PROGRAM, &at, 0, &hash),
            answer("v0.2.0", PROGRAM, &at, 7, ""),
            answer("v0.2.0", PROGRAM, &at, 7, "sha256:abcd"),
            "<html>".into(),
        ] {
            assert!(ask(wrong.clone()).is_err(), "{wrong}");
        }
    }

    /// Answers `count` times with what `paths` has for what is asked.
    fn serve(count: usize, paths: impl Fn(&str, &str) -> Vec<u8> + Send + 'static) -> Source {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let ours = address.clone();
        std::thread::spawn(move || {
            for _ in 0..count {
                let (mut stream, _) = listener.accept().unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok);
                let asked = lines.next().unwrap();
                lines.find(String::is_empty);
                let body = paths(&ours, asked.split(' ').nth(1).unwrap());
                let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                stream.write_all(&[head.as_bytes(), &body].concat()).unwrap();
            }
        });
        Source::stand_in(&address)
    }

    #[test]
    fn a_release_is_fetched_and_checked() {
        let program = b"a new program".repeat(9000);
        let hash = data_encoding::HEXLOWER.encode(&Sha256::digest(&program));
        let (bytes, sent) = (program.len(), program.clone());
        let source = serve(5, move |address, path| match path {
            "/latest" => {
                answer("v9.0.0", PROGRAM, &format!("{address}/files/it"), bytes, &format!("sha256:{hash}")).into()
            }
            _ => sent.clone(),
        });
        let release = newer(&source, Version::ours()).unwrap().unwrap();
        assert_eq!(newer(&source, version("9.0.0")).unwrap(), None);

        let folder = tempfile::tempdir().unwrap();
        let (to, so_far) = (folder.path().join("new"), AtomicU64::new(0));
        fetch(&source, &release, &to, &so_far).unwrap();
        assert_eq!((std::fs::read(&to).unwrap(), so_far.into_inner()), (program, release.bytes));
        // What is not what was promised is not kept.
        for wrong in [Release { sha256: vec![0; 32], ..release.clone() }, Release { bytes: 10, ..release.clone() }] {
            assert!(fetch(&source, &wrong, &to, &AtomicU64::new(0)).is_err() && !to.exists());
        }
        // Without encryption, only for tests.
        assert!(newer(&Source { encrypted: true, ..source }, Version::ours()).is_err());
    }

    #[test]
    fn only_what_our_key_signed_is_offered() {
        let (ours, other) = (SecretKey::generate(), SecretKey::generate());
        let program = b"a new program";
        let hash = Sha256::digest(program);
        let new = version("9.0.0");
        let looks = |signature: Option<String>, key: &SecretKey| {
            let sha256 = format!("sha256:{}", data_encoding::HEXLOWER.encode(&hash));
            let source = serve(2, move |address, path| match path {
                "/latest" => {
                    let all = answer("v9.0.0", PROGRAM, &format!("{address}/files/it"), program.len(), &sha256);
                    let sig = format!(
                        r#""assets":[{{"name":"{SIGNATURE}","size":128,"browser_download_url":"{address}/files/sig"}},"#
                    );
                    let all = if signature.is_some() { all.replace(r#""assets":["#, &sig) } else { all };
                    all.into()
                }
                _ => signature.clone().unwrap_or_default().into(),
            });
            newer(&Source { key: public_key(key), ..source }, Version::ours())
        };
        assert_eq!(looks(Some(signature(&ours, new, &hash)), &ours).unwrap().unwrap().version, new);
        // By someone else, for another version, for another program, not at all, and nonsense.
        let wrong = [
            Some(signature(&other, new, &hash)),
            Some(signature(&ours, version("8.0.0"), &hash)),
            Some(signature(&ours, new, &[1; 32])),
            None,
            Some("no".into()),
        ];
        for signature in wrong {
            assert!(looks(signature.clone(), &ours).is_err(), "{signature:?}");
        }
    }

    #[test]
    fn the_key_in_the_program_is_one_or_is_not_there_yet() {
        let key = KEY.trim();
        assert!(key.is_empty() || PublicKey::from_bytes(&hex(key)).is_ok());
        assert!(sign(&SecretKey::generate(), Version::ours(), &[0; 32]).is_err());
    }

    fn hex(text: &str) -> [u8; 32] {
        HEXLOWER_PERMISSIVE.decode(text.as_bytes()).unwrap().try_into().unwrap()
    }

    /// Asks the real GitHub, so only when wanted.
    #[test]
    #[ignore = "contacts GitHub"]
    fn github_lists_our_releases() {
        let found = newer(&Source::github(), version("0.0.1")).unwrap().unwrap();
        println!("{} with {} bytes", found.version, found.bytes);
        assert!(found.version >= version("0.1.0"));
    }
}
