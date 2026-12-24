# Architecture

How the code is laid out and worked on, so that the rest of the [roadmap](../ROADMAP.md) can be added quickly without
breaking friends' copies. "Target" is where it is going: the table under [Order of work](#order-of-work) says how far it is.

## Goals

1. Adding a feature mostly means adding files, not editing ones that every other feature also edits.
2. A friend on an older version keeps chatting, whatever a newer version adds.
3. Two people (or two coding sessions) can work on different features without touching the same lines.
4. Most checks take a minute or two, and the slow ones still run before anything is published.

## What we have

The split into crates is good, and stays:

| Crate | Does | May use |
|---|---|---|
| `earlybird-core` | identity, signed events, rules, storage | no other crate of ours |
| `earlybird-mailbox` | the [mailbox](mailbox.md): what may wait in it, for whom, how long | no other crate of ours |
| `earlybird-net` | connections, syncing, carrying calls, using the mailbox | core, mailbox |
| `earlybird-voice` | microphone, speakers, [noise](decisions/0009-noise-is-taken-out-by-a-network.md), Opus | no other crate of ours |
| `earlybird-screen` | capture, H.264, viewer | core (net in tests only) |
| `earlybird` | the window | all of them |

What gets in the way is inside the crates:

| Problem | Where | Effect |
|---|---|---|
| An unknown message closes the connection | `wire.rs` `read_frame`, `hub.rs` `serve` | A later version that adds a message would cut off this one (step 1) |
| Every feature edits the same files | `event.rs`, `state.rs`, `node.rs`, `sidebar.rs` | Scheduled events touched 8 files, AutoMod 8; parallel work collides |
| The window keeps everything in one struct | `app.rs`, 32 fields | Any change can redraw every part |
| Tables are only ever created, never changed | `store.rs` | No safe way to change a table that friends already have |

## Target

### A feature is one module in each layer it needs

Same name everywhere, so everything about it is easy to find:

```text
earlybird-core/src/server/gatherings.rs   its state, its rules, its limits, its tests
earlybird-net/src/hub/<feature>.rs        only if it sends something of its own
earlybird/src/<feature>.rs                what it looks like (already done this way)
```

In core, each feature owns a small state with the same two functions:

```rust
#[derive(Default)]
pub struct Gatherings { list: Vec<Scheduled> }

impl Gatherings {
    /// May this happen now? Changes nothing.
    pub(super) fn check(&self, server: &Server, by: &Author, act: &Act) -> Result<()>;
    /// Only after `check`.
    pub(super) fn apply(&mut self, id: EventId, by: &Author, act: &Act);
}
```

`ServerState` keeps one field for each feature, and its `check` and `apply` become lists of one-line calls. `Action` stays
one flat list, because an action's position in it is what is stored on disk and sent to friends.

Sharing a file stays, but it shrinks to one line in each of `event.rs`, `state.rs` and a menu.

### Permissions are asked in one place

```rust
state.may(&person, Power::Channels, at_ms)
```

`role.rs` lists the powers. The app asks this to decide which buttons to show, and core to decide what counts, so the two
cannot disagree. Comparing someone's rank anywhere else is a mistake, unless it is about the rank itself.

### The network is split by job

`hub.rs` keeps finding, dialing and accepting. The rest is in `hub/`: `messages.rs`, `peers.rs`, `invites.rs`, `guests.rs`,
`calls.rs`, `screens.rs` and `files.rs`. The lock order written at the top of `hub.rs` holds for all of them. `pacing.rs`
decides [how fast each connection sends](decisions/0007-files-make-room.md).

Queues to a peer get a limit. A peer too slow to keep up is disconnected and syncs again later, rather than filling memory.

### The window is split into views that own their state

`Earlybird` keeps which server and channel are open. The composer, the call and the gallery become entities of their own
that redraw by themselves, which carries on what `part.rs` started. Settings become typed values in one file instead of text
keys spread over the app.

The window comes in [two looks](decisions/0010-two-designs.md). What a feature does and says is written once, in its own
file. Only where things are, and what they are drawn with, differs: `skies/` has Skies, while `simple.rs` and `sidebar.rs`
have Simple. Both use the same pages for settings (`pages.rs`).

## Rules that keep old copies working

These matter more than the layout. There is no server to update, so what one release does, later ones have to live with.

1. **Unknown is skipped, never fatal.** That goes for messages between copies, datagrams, and actions.
2. **Never send a peer what it cannot use.** Copies agree on a protocol when they connect. It is `earlybird/2` from the
   version after 0.1.0, which is left behind. If a later one cannot be read by it, that one offers `earlybird/3` and
   `earlybird/2`, and keeps to what the other side knows. iroh supports this (`ConnectOptions::with_additional_alpns`,
   `Connection::alpn`).
3. **Never change the shape of something already released.** Adding a field to an existing action, or a kind to a list used
   inside one (such as `AssetKind`), makes older copies reject the whole event. Add a new action at the end instead.
4. **Never change the rule for an existing action.** Every copy replays history with its own rules, so two versions with
   different rules end up showing different histories. A new rule needs a new action that turns it on, as AutoMod does.
5. **Storage has a version number** (`PRAGMA user_version`). Each step up is a numbered function that runs once, in a
   transaction, after copying the database file.
6. **Each release leaves samples behind**: its messages, events and a small database, saved in `tests/compat/<version>/`.
   Tests check that newer code still reads them and arrives at the same state.

## How to work on it

**One feature, one branch, one worktree.** Two sessions never share a folder. `main` always builds. A branch is merged
through a pull request once CI passes.

**Order inside a feature:** core rules and their tests, then network, then window. Each is a commit that builds.

**Checks at three speeds:**

| When | What |
|---|---|
| While working | `cargo test -p` for the crate being changed |
| Before each commit | formatting, clippy and all tests that need no devices: one script, `scripts/check.ps1` |
| Before publishing | also the tests marked `#[ignore]`, two copies of the app, and the new version talking to the last release |

CI lints and tests side by side.

**GitHub builds what friends download.** Pushing a version's tag makes a draft release with the file, its checksum and that
version's part of `CHANGELOG.md`. A person tries it and publishes it.

**Costly decisions get a page** in `docs/decisions/`: what was chosen, what else was considered, and why. That is also the
roadmap's "written proposals for bigger changes".

### Checklist for a new feature

- [ ] New actions are at the end of `Action`, and `KNOWN_ACTIONS` counts them
- [ ] No released shape or rule has changed
- [ ] Limits on size and number, checked in core
- [ ] Who may do it goes through `may`
- [ ] Tests: allowed, refused, arriving out of order, and an older copy that does not know it
- [ ] `CHANGELOG.md` says what is new, and what older versions will miss
- [ ] Ticked in `ROADMAP.md`
- [ ] Looked at in [both looks](decisions/0010-two-designs.md), by day and by night, and in a small window

## Order of work

Each step is useful by itself and leaves the app working. Steps 4 to 6 only move code: the tests must pass unchanged.

| # | Step | Done when | |
|---|---|---|---|
| 1 | Skip the unknown, and move to `earlybird/2` | a test sends an unknown message, then a chat message, and it arrives | before the release |
| 2 | Storage version, samples of this release | a folder from 0.1.0 opens and shows the same messages | before the release |
| 3 | `may` | core asks nothing else about who may do what | built, with roles |
| 4 | Core features in modules of their own | `check` and `apply` hold one line per action | when a feature is next changed |
| 5 | Split `hub.rs` | no part of it is over about 500 lines | built |
| 6 | Views that own their state, typed settings | a test shows typing does not redraw the member list | bit by bit |

## Considered and not chosen

- **A crate for each feature, or plugins.** Better walls, but slower builds and much more ceremony. Features here share the
  same history of events, so they would still depend on one another.
- **Leaving the layout as it is.** Nothing to do now, but the shared files grow with each of the roadmap's many items left,
  and only one of them can be worked on at a time.
- **A flexible format such as JSON for events.** Old copies could ignore new fields, but events are signed and stored byte
  for byte, so those already sent would need the present format forever as well.
