# Earlybird

A small, peer-to-peer chat app for you and your friends, written in Rust, for
Windows. There is no server to run: every member keeps a copy of the
conversation, and the apps send it to each other.

This is an early version. It has not had a security review.

## What works

- Servers, text channels, invite codes
- Replies, reactions, editing, deleting, code blocks
- Owner and admin roles, kick, ban and unban
- Unread markers, quick switch (Ctrl+K), dark and light themes
- Catching up on messages sent while you were away, from any member who has
  them and is online
- Voice channels: click one to join, mute or deafen (Ctrl+Shift+M,
  Ctrl+Shift+D), see who is talking, and pick a microphone and speakers. It
  cancels echo, suppresses noise and levels volume, and sends when it hears you
  (there is no push-to-talk key)
- Screen sharing in a voice channel: a screen or one window, with its sound, at
  up to 1080p, 60 pictures a second (Smooth motion) or 30 (Sharp text), at 4 to
  10 Mbit/s, encoded on the graphics card where there is one

Not built yet: direct messages, file uploads, search, audit log, webcam, and an
installer.

## Get it

**[Download earlybird.exe](../../releases/latest/download/earlybird.exe)** for
64-bit Windows and run it. There is nothing to install. It has only been tried on
one Windows 11 PC.

- Windows warns that it does not recognise the app, because it is not signed. If
  you got the link from someone you trust, choose **More info**, then **Run
  anyway**.
- Windows may ask whether to let it through the firewall. Allow it, so friends
  can connect to you directly.
- Screen sharing uses Windows' own video components, so on a Windows "N" edition
  it also needs Microsoft's Media Feature Pack, or the app will not start.
- Everyone needs the same version.

## First steps

1. Pick a name. There is no account or password: you are a key stored on your
   computer.
2. Create a server, then **Invite people** and send them the code. They choose
   **Join with an invite** and paste it.
3. Keep Earlybird open until they have joined for the first time.

Your data is in `%APPDATA%\Earlybird`.

### Voice

A new server has a voice channel called Lounge. On a server made before voice,
an owner or admin adds one with **+** next to VOICE. Everyone needs this version
to use it: an older copy still chats, but does not see voice channels.

Voice has been tried between two copies on one computer with a made-up voice. It
has not yet carried a real conversation, so expect to find problems with real
microphones and speakers. Use headphones if the others hear an echo.
If the call panel says the microphone cannot be used, check that Windows lets
desktop apps use it (Settings, Privacy & security, Microphone).

### Screen sharing

Join a voice channel, press the screen button in the call panel (or
Ctrl+Shift+S) and click what to share. Others in the channel get a **Watch**
button beside your name. The picture opens in its own window: double-click or
F11 fills the screen, Esc leaves full screen, closing the window stops
watching.

- Each person watching gets their own copy, so three people at 6 Mbit/s need
  18 Mbit/s of your upload. Everyone gets the same quality: someone whose
  connection cannot keep up skips ahead, without slowing the others.
- A screen is sent with everything the computer plays except Earlybird; a
  window with only that program's sound. Windows documents the feature used for
  this from build 20348 (Windows 11); where it is missing, the picture is shared
  without sound and the panel says so.
- Use headphones while sharing sound, or your microphone picks it up too and the
  others hear it twice.
- Windows draws a yellow border around what is being shared.
- The call panel shows the size, frame rate, bitrate, encoder and loss of what
  you send; the viewer's title shows what arrives.
- H.264 only (no AV1).

Sharing has been tried between copies on one computer with a made-up picture.
Capturing a window, and capturing one program's sound, have been tested.
Capturing a whole screen and its sound has not, and no real screen has crossed
between two computers yet.

## What you should know

- **In transit:** messages are encrypted between the two computers talking, and
  signed by their author.
- **Voice** goes between the people in a channel, encrypted on the way and
  through the same relays as messages when they cannot connect directly. It is
  never recorded or stored. Each person sends their voice to every other one, so
  it suits a handful of friends rather than a crowd.
- **Shared screens** go straight to the people watching, encrypted on the way,
  and are not recorded. Anyone in your voice channel can watch. If two computers
  cannot connect directly, the picture goes through iroh's public relays, which
  are [rate-limited](https://docs.iroh.computer/relays/rate-limiting), so it may
  stutter or not arrive.
- Incoming sound is decoded by a machine translation of the Opus library into
  Rust that uses `unsafe` code. Only members in your channel can send it audio.
  Pictures are decoded by Windows' own H.264 decoder, and only from the person
  you chose to watch.
- **On disk:** nothing is encrypted, including your identity key. Anyone who
  copies your data folder can read it and act as you. If you lose it, your
  identity cannot be recovered.
- **Who sees what:** to find each other, apps use public relays and address
  lookup run by the makers of [iroh](https://www.iroh.computer). They can see who
  connects to whom and when, not what is said. People you connect to can see your
  IP address.
- **Invite codes** work for 7 days for anyone who has one, and contain your
  computer's network addresses. Send them only to people you trust.
- **Copies stay made:** deleting, kicking or banning stops well-behaved copies
  from showing or sending things. It cannot erase what someone already received.
- There are no limits yet on how much a member can send, so a hostile member
  could fill your disk.
- The app may ask your router to open a port (UPnP) so friends can reach you
  directly.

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

## Build it yourself

You need [Rust](https://rustup.rs) and the Visual Studio C++ build tools.

```powershell
cargo run --release -p earlybird
```

The build leaves a single file, `target\release\earlybird.exe`, with the C
runtime built in.

## Develop

```powershell
cargo test --workspace
```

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

## Publish a new version

Raise the version numbers in the `Cargo.toml` files, then build a copy that does
not carry your user folder's path inside it (setting `RUSTFLAGS` replaces the
flags in `.cargo/config.toml`, so the C runtime flag is repeated):

```powershell
$env:RUSTFLAGS = "-C target-feature=+crt-static --remap-path-prefix=$env:USERPROFILE=~"
cargo build --release -p earlybird --target-dir target/dist
python scripts/third_party_licenses.py
gh release create v0.1.1 target/dist/release/earlybird.exe THIRD_PARTY_LICENSES.txt
```

Use the new version number in the last line.

## Layout

- `crates/earlybird-core`: identities, signed events, permissions, storage
- `crates/earlybird-net`: finding friends, syncing with them, carrying voice and
  screens
- `crates/earlybird-voice`: microphone, speakers, Opus and echo cancelling
- `crates/earlybird-screen`: capturing screens and their sound, H.264, and the
  viewer window
- `crates/earlybird`: the window

Licence: MIT. See `THIRD_PARTY_NOTICES.md`.
