# 13. Releases can be signed

Status: proposed. Everything for it is built, and it is off until whoever publishes Earlybird makes a key

## What for

With [updates from GitHub](0006-updates-come-from-github.md), someone who gets into the GitHub account can give everyone a
program of their own.

## Proposal

A key is made on the publisher's PC and stays off GitHub, locked with a passphrase. Its public half goes into the program, as
`crates/earlybird-net/src/release.pub`. From then on a release is only offered if `earlybird.exe.sig` was made with that key
for that very program and version. An old version cannot be passed off as a new one either.
[How to turn it on](../development.md#sign-a-release).

Older copies do not know the key. They take the first version that has it as they always did.

## Considered

- **A certificate that Windows knows.** It would also end the warning when someone first opens Earlybird. It costs money every
  year, and proves a name rather than guarding updates. Both can be had together.
- **Having GitHub sign it while building.** Then whoever has the account has the signature too.

## Costs

- The key must never be lost. Every copy trusts only that one, so without it people have to fetch the next version by hand.
- One more step for each release.
- What is signed is still built by GitHub. Try it before signing.
