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

Three screen tests also only run when asked for: they open test windows and play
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

## Pictures for the README

These take new ones from test copies of the app, then crop them into `docs/images`.
Look at them before committing:

```powershell
cargo test -p earlybird --features driver --test pictures -- --ignored --nocapture
```

```powershell
powershell -ExecutionPolicy Bypass -File scripts/pictures.ps1
```

## Measured

The load test below sent a noisy 1080p picture to five watchers for ten minutes
on 23 December 2026: NVIDIA GeForce RTX 4070 Ti (driver 32.0.16.1714), AMD
Ryzen 7 5800X, 32 GB, Windows 11.

| | |
|---|---|
| Encoder | NVIDIA H.264, on the graphics card |
| Sent | 59.1 pictures a second, 9.9 Mbit/s to each watcher |
| Arrived | every picture, at all five; one of them decoded them all |
| Seconds with fewer than 55 pictures | 31 of 598, the slowest with 36 |
| Delay from encoder to arrival | median 8 ms, 99th percentile 25 ms, worst 158 ms |

All six copies ran on that one PC. It shows the sharing side keeps up, not what
an internet connection will do, and the delay leaves out capturing the screen and
showing the picture.

## Publish a new version

1. Raise `version` in the main `Cargo.toml`, and where the crates name each other's version.
2. In `CHANGELOG.md`, give the top section the version number and the date.
3. Run `python scripts/third_party_licenses.py` if a library changed.
4. Merge into `main` once CI passes, then push a tag such as `v0.2.0`.

GitHub then builds `earlybird.exe` and leaves a **draft** release with that
changelog section. Try the file, then press **Publish release**. Nobody sees it
before that. From then on, every copy offers it to whoever uses it, so try it well.
