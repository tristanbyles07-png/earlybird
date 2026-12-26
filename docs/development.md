# Development

You need Windows, [Rust](https://rustup.rs) and the Visual Studio C++ build tools.

```powershell
cargo run --release -p earlybird
```

The build leaves a single file, `target\release\earlybird.exe`, with the C
runtime built in. How the code is laid out, and the rules that keep copies able to
talk to each other, are in [Architecture](architecture.md).

## Checks

Before each commit, this runs the formatting check, the linter and the tests:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/check.ps1
```

Add `-Package earlybird-core` to check only one crate while you work on it.

## Tests that only run when asked for

Two tests use this computer's audio devices and only run when asked for. They
open every microphone and speaker, and record a few seconds from your default
microphone, which is thrown away:

```powershell
cargo test -p earlybird-voice -- --ignored --nocapture
```

Some screen tests also only run when asked for: they open test windows and play
a quiet tone on a virtual speaker, if there is one. Nothing else on the screen is
captured:

```powershell
cargo test -p earlybird-screen -- --ignored --test-threads=1 --skip five_watchers
```

The load test streams a noisy 1080p picture at 60 a second and 10 Mbit/s to five
watchers on this computer for ten minutes (`EARLYBIRD_LOAD_SECONDS` changes
that):

```powershell
cargo test --release -p earlybird-screen five_watchers -- --ignored --nocapture
```

Two more tests use the real public relays and address lookup, so they only run
when asked for. They need the internet and show those servers your IP address.
Both ends are on one computer, so they cannot show that two home networks can
reach each other.

```powershell
cargo test -p earlybird-net --test internet -- --ignored --nocapture
```

Two tests check the mailbox as it runs at Cloudflare, on this computer:
[The mailbox](mailbox.md#trying-it-on-your-computer) says how.

To try two copies on one computer, without contacting anything outside it, start
each in its own PowerShell window:

```powershell
$env:EARLYBIRD_LOCAL_ONLY = "1"; $env:EARLYBIRD_DATA_DIR = "$env:TEMP\eb-one"; cargo run -p earlybird
```

```powershell
$env:EARLYBIRD_LOCAL_ONLY = "1"; $env:EARLYBIRD_DATA_DIR = "$env:TEMP\eb-two"; cargo run -p earlybird
```

The `driver` feature (`--features driver`, debug builds only) lets a test script
click and type in the app; see `GPUI_KIT_DRIVER` in the gpui-kit documentation.
Such a build never opens a microphone or speakers: in voice it talks in a made-up
voice. It never looks at your screen either: it can only share a test pattern.

## Tests of the whole app

These open test copies side by side, and click, type and drag files as a person
would. Leave the mouse and keyboard alone until they are done:

```powershell
cargo test -p earlybird --features driver -- --ignored --nocapture --test-threads=1
```

To run one group, add `--test` and its name: `background`, `buttons`, `calls`, `ease`, `files`, `friends`,
`golive`, `looks`, `memory`, `menus`, `popouts`, `private`, `replies`, `search`, `servers`, `simple`, `skies`,
`tags`, `updates` or `watching`.

They run in Skies, the usual look. Run them once more in the other one, as all of them have
to pass in both:

```powershell
$env:EARLYBIRD_DESIGN = "simple"; cargo test -p earlybird --features driver -- --ignored --nocapture --test-threads=1
```

In Simple, the list of places only comes when it is asked for. All groups but `simple` keep it open
(`EARLYBIRD_LIST`), as they are about what is in it. `simple` tests that look as it comes, whichever look is set.

The `skies` group leaves a picture of every screen, in the look that is set, in `target/tmp/skies` and
`target/tmp/skies-settings`: light and dark, in a small and a large window. Look through them
after changing how something is drawn.

## Home connections

These play five kinds of home connection on this computer, from fibre to poor
wireless, and print how a file, a call and a screen get along on each:

```powershell
cargo test --release -p earlybird-net --lib homes -- --ignored --nocapture --test-threads=1
```

Two tests send really large files. The second one needs 50 GB of free space, though
it hardly writes any of it:

```powershell
cargo test --release -p earlybird-net --test sync speed -- --ignored --nocapture
```

```powershell
cargo test --release -p earlybird-net --test sync 50_gb -- --ignored --nocapture
```

And this one opens a server with 100,000 messages:

```powershell
cargo test --release -p earlybird-core long_history -- --ignored --nocapture
```

## Pictures for the README

These take new ones from test copies of the app, then copy them into `docs/images`.
Look at them before committing:

```powershell
cargo test -p earlybird --features driver --test pictures -- --ignored --nocapture
```

```powershell
powershell -ExecutionPolicy Bypass -File scripts/pictures.ps1
```

## Measured

On 23 December 2026, with version 0.1.1 on one PC: NVIDIA GeForce RTX 4070 Ti, AMD Ryzen 7 5800X, 32 GB, Windows 11.
Everything ran on that PC, so this shows what the app can do, not what your internet connection will.

| | |
|---|---|
| 1080p at 60 a second, 10 Mbit/s, to five watchers | 60.00 pictures a second for each over 30 seconds, none lost. From encoder to arrival: median 4 ms, 99th percentile 8 ms |
| A file of 6 GB | 331 MB a second |
| Sharing a file of 50 GB | 12 ms, as nothing is read or uploaded first |
| Opening a server with 100,000 messages | 0.16 seconds, 129 MB of memory. Since everything is locked on disk: 0.18 seconds, 131 MB |

On made-up home connections, with a call, a screen at 8 Mbit/s and a large file all going to one friend at once:

| Connection | Screen | Voice arrives after | File |
|---|---|---|---|
| Fibre, 500 Mbit/s | 59.7 pictures a second | 16 ms | 58.8 MB a second |
| Cable, 20 Mbit/s up | 59.6 | 28 ms | 1.4 MB a second |
| Far away, 100 Mbit/s, 70 ms each way | 59.1 | 77 ms | 10.9 MB a second |
| Poor wireless, 50 Mbit/s, 1% lost | 59.6 | 23 ms | 4.9 MB a second |
| Slow, 5 Mbit/s up | 58.9, at a lower quality | 34 ms | 0.1 MB a second |

Without a call, a file alone used 95 to 96% of each of these lines. What does not fit does not work: three people watching over
the slow line got about 15 pictures a second, more than a second late.

## Publish a new version

1. Raise `version` in the main `Cargo.toml`, and where the crates name each other's version.
2. In `CHANGELOG.md`, give the top section the version number and the date.
3. Run `python scripts/third_party_licenses.py` if a library changed. It writes `third-party/THIRD_PARTY_LICENSES.txt`.
4. Leave samples of what this version stores and sends, and commit them:
   `cargo test -p earlybird-core leave_a_sample -- --ignored` and
   `cargo test -p earlybird-net leave_the_messages -- --ignored`.
5. Take new pictures if the look changed, and say what is new in `README.md`.
6. Merge into `main` once CI passes, then push a tag such as `v0.2.0`.
7. If releases are signed, [sign the draft](#sign-a-release) before publishing it.

GitHub then builds `earlybird.exe` and leaves a **draft** release with that
changelog section. Try the file, then press **Publish release**. Nobody sees it
before that. From then on, every copy offers it to whoever uses it, so try it well.

## Sign a release

With a key of its own, a release can only come from whoever has that key, and not from anyone who gets into the GitHub
account. Copies that know the key take nothing else, so there are two rules: **never lose it, and never put it on GitHub.**

Make it once, on your own PC, in a folder outside this repository. It asks for a passphrase, and prints a line for
`crates/earlybird-net/src/release.pub`:

```powershell
cargo run -p earlybird-net --example release_key -- new "$HOME\earlybird-release.key"
```

Commit that line, and keep a copy of the key file somewhere else, such as on a USB stick. The first version with that line in
it is still taken by every older copy. From the one after, copies want a signature.

For each release, fetch `earlybird.exe` from the draft, try it, and sign it with its version. This leaves
`earlybird.exe.sig` beside it:

```powershell
cargo run -p earlybird-net --example release_key -- sign "$HOME\earlybird-release.key" earlybird.exe 0.3.0
```

Add that file to the draft, then publish it. Without it, copies say that the new version is not signed yet, and wait.
