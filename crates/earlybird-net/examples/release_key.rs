//! Makes the key that releases are signed with, and signs one. Only for whoever publishes Earlybird, on their own PC: see
//! "Sign a release" in docs/development.md.

use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use earlybird_core::{Backup, SecretKey};
use earlybird_net::update::{self, Version};
use sha2::{Digest, Sha256};

fn main() -> Result<()> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["new", file] => new(Path::new(file)),
        ["sign", file, program, version] => sign(Path::new(file), Path::new(program), version),
        _ => bail!("use it as: new <key file>, or: sign <key file> <earlybird.exe> <version>"),
    }
}

fn ask(what: &str) -> Result<String> {
    print!("{what}: ");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(line.trim().to_owned())
}

fn new(file: &Path) -> Result<()> {
    ensure!(!file.exists(), "{} is there already, and a key cannot be made again", file.display());
    let passphrase = ask("A passphrase of at least 12 characters, such as four unrelated words. It is shown here")?;
    ensure!(ask("The same again")? == passphrase, "those are not the same");
    let secret = SecretKey::generate();
    let sealed = Backup::new(&secret, Some("Earlybird releases".into())).seal(&passphrase)?;
    std::fs::write(file, sealed).with_context(|| format!("cannot write {}", file.display()))?;
    println!("\nThe key is in {}, locked with your passphrase. Keep a copy somewhere else.", file.display());
    println!("Put this line in crates/earlybird-net/src/release.pub. It is not a secret:\n");
    println!("{}", update::public_key(&secret));
    Ok(())
}

fn sign(file: &Path, program: &Path, version: &str) -> Result<()> {
    let version = Version::read(version).context("a version looks like 1.2.3")?;
    let sealed = std::fs::read_to_string(file).with_context(|| format!("cannot read {}", file.display()))?;
    let secret = Backup::open(&sealed, &ask("The passphrase. It is shown here")?)?.secret();
    let data = std::fs::read(program).with_context(|| format!("cannot read {}", program.display()))?;
    let signature = update::sign(&secret, version, &Sha256::digest(&data))?;
    let to = program.with_extension("exe.sig");
    std::fs::write(&to, signature).with_context(|| format!("cannot write {}", to.display()))?;
    println!("Signed as version {version}: {}", to.display());
    Ok(())
}
