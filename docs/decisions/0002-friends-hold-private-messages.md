# 2. Friends hold private messages for whoever is offline

Status: chosen. [11](0011-a-mailbox-for-those-who-are-away.md) adds a mailbox to this.

## What for

In a private conversation there are only two people, who may never be online together. A server's members pass on its
messages, but nobody else has a private one.

## Chosen

The message is locked for its people. Whoever is on a server with both of them may hold the locked copy, and hands it over
when the other one appears. It is kept for 30 days at most, up to 8 MB from one person and 64 MB in all.

## Considered

- **Wait until both are online.** Nobody else is involved at all. Friends in different time zones would never hear from each
  other.
- **A public mailbox.** It always works, but someone has to run it, and they see who writes to whom.

## Costs

- Those who hold a message cannot read it, but can see who it is from and for, when, and roughly how long it is.
- Friends who are on no server together have nobody to hold it: they do have to meet.
- There is no forward secrecy. Keys that change with every message need both sides to answer each other, which people who
  are never online together cannot do. So whoever gets hold of someone's identity key, and of the locked messages, can read
  them.
