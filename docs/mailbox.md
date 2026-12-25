# The mailbox

Where messages and files wait, locked, for friends who are away. [Decision 11](decisions/0011-a-mailbox-for-those-who-are-away.md)
says why there is one, and [Privacy](privacy.md) what it can see. Earlybird works without it: then friends have to be online
together, or share a server with someone who is.

Its rules are in `crates/earlybird-mailbox`, once. Tests run them in a folder on this computer. At Cloudflare the same rules
run in `crates/earlybird-mailbox/worker`, which is a workspace of its own as it is built for WebAssembly.

## Who may leave things

The owner, and whoever someone already let in vouches for: their friends, and people on their servers. Earlybird does that by
itself, for up to 200 people each. So it is for a circle of people who know each other, and a stranger who downloads Earlybird
is not in it. Everyone may ask what waits for them, and only gets what is theirs.

Whoever runs it can keep someone out, with their whole key in small letters and digits, as the table `people` has it:
`npx wrangler d1 execute earlybird-mailbox --remote --command "INSERT INTO kept_out VALUES ('…')"`

## Limits

| | |
|---|---|
| A file or folder | 100 MB, 1,000 files |
| All files waiting | 9 GB, 1 GB from one person |
| All messages waiting | 400 MB, 20 MB from one person |
| How long | 30 days, then it is thrown away |

It holds only what someone still has to get. Friends who are online together send things straight to each other. What waits is
deleted as soon as everyone it is for has it on their own PC, where it stays in the chat, and an hourly clearing takes what
nobody came for.

A full mailbox loses nothing: things go straight to a friend once both are online, as without one.

## Trying it on your computer

Needs Node.js 22 or later. Nothing is sent to Cloudflare, and no account is needed.

```powershell
rustup target add wasm32-unknown-unknown
cargo install worker-build --version 0.9.0 --locked
cd crates/earlybird-mailbox/worker
npm ci
"OWNER=everyone" | Out-File -Encoding ascii .dev.vars
npx wrangler dev --local --ip 127.0.0.1 --port 8787
```

Then, in another window:

```powershell
cargo test -p earlybird-net worker -- --ignored
cargo test -p earlybird-net --test mailbox cloudflare -- --ignored
```

To check the one online the same way, its owner has to be someone made up for the test. Run it once with
`EARLYBIRD_TEST_WORKER` set to its address, `EARLYBIRD_TEST_OWNER` to a new folder and `--nocapture`: it says who Ada is, and
fails. Make her the owner (step 5 below), run it again, and then put the real owner back.

## Putting it online

Once, by whoever publishes Earlybird, with an account of their own at Cloudflare. In `crates/earlybird-mailbox/worker`:

1. `npx wrangler login` opens the browser to sign in.
2. `npx wrangler d1 create earlybird-mailbox`, and put the id it shows into `wrangler.toml` as `database_id`.
3. For files, turn on R2 in Cloudflare's dashboard. It may ask for a card, also for the free part. Then
   `npx wrangler r2 bucket create earlybird-mailbox`, and
   `npx wrangler r2 bucket lifecycle add earlybird-mailbox old --expire-days 31`, should the hourly clearing ever fail.
   Without R2, take the last three lines out of `wrangler.toml`: messages work, and files go straight from the sharer.
4. `npx wrangler deploy` shows the address, such as `https://earlybird-mailbox.name.workers.dev`.
5. `npx wrangler secret put OWNER` asks for the owner's key fingerprint: Settings, Identity and backup. Until then it takes
   nothing from anyone.
6. Put the address in `ADDRESS` in `crates/earlybird-net/src/mail.rs`. The next version uses it.

The address is no secret: it opens nothing by itself. A mailbox can be moved by changing it, and what waits in the old one
goes straight to friends instead.

## What it costs

Nothing within Cloudflare's free plan, as it was in December 2026: 100,000 requests a day, which is enough for about 300
people who are always online, and 10 GB of files. The Worker and D1 stop for the day when that is used up. R2 would charge
for more than 10 GB, which is why the mailbox is full at 9.
