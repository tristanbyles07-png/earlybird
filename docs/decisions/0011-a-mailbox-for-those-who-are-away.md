# 11. A mailbox for those who are away

Status: chosen. Adds to [2](0002-friends-hold-private-messages.md) and [4](0004-files-come-from-the-sharer.md).

## What for

Two people who are never online together heard nothing from each other, unless a third held it for them. A shared file could
only be fetched while whoever shared it was there.

## Chosen

A small mailbox online, where Earlybird leaves what someone who is away has yet to get. It is locked on the sender's PC, for
each person it is for, and thrown away once all of them have it, or after 30 days. Files up to 100 MB wait there too, in
locked pieces. The others fetch those by themselves, into a folder of Earlybird's own, until they save them.

Whoever publishes Earlybird runs it, at Cloudflare, within what is free there. Only they, people they know, and
people those know leave things in it. How it works and what fits is in [The mailbox](../mailbox.md).

Everything still goes straight when both are online, and all of it works without a mailbox. Friends on 0.1.1 do not look
there, so nothing is left for them and they get things as before.

## Considered

- **Only staying open by the clock.** Nobody else is involved, but both PCs have to be on at the same time.
- **Friends hold files too, as they hold private messages.** It fills the disks of people who have nothing to do with it, and
  still needs a third who is there at the right moment.
- **A PC at someone's home that is always on.** Free and entirely one's own, but that person has to keep it running.
- **Everyone brings a mailbox of their own.** Nobody would see everything, but each friend would need an account.

## Costs

- Someone runs it, and Cloudflare with them. They cannot read anything or see names of files, but do see who leaves something
  for whom, when, how much, and IP addresses. Anyone can turn it off for what they send.
- There is no forward secrecy, as with held messages: whoever has someone's identity key and a locked parcel can open it.
- It is full at some point. Then things wait for both to be online, and the window says so.
- Its address is in the program. If the mailbox moves, those with an old version go on without one.
- Files arrive on a disk without a click. Nothing opens them, they take 5 GB at most, and it can be turned off.
