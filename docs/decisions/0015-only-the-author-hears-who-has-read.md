# 15. Only the author hears who has read a message

Status: chosen

## What for

Whoever writes wants to know whether it was read, by whom and when.

## Chosen

Whoever reads a message tells its author, straight from one computer to the other, with the id of the message and the time.
What could not be told waits until both are online, and is sent again until the other says that it arrived.

- It is **not an event**. Everyone keeps every event for good, and everyone on a server would know who read what.
- It names **each message**, not "all up to this one". Messages may arrive late, and one that did would look read.
- It is **not signed**. It is taken from the connection of whoever says so, and nobody passes it on.
- It goes **both ways or not at all**. Whoever turns it off neither tells nor hears.
- What was marked as read without opening it is not told.

It works in the same way in private messages, groups and on servers. A friend with 0.3.0 or older skips the message about
it, as they do with all that they do not know, and never says anything.

## Considered

- **Through the mailbox, or friends who hold messages.** It would arrive sooner, but tell more people who reads what when.
- **Only in private messages.** Simpler to explain, but the wish was for any message.
- **Off at first.** Then hardly anyone would find it. The settings and the changes say plainly that it is on.

## Costs

- Until both have been online at the same time, a message that was read does not say so. The list of who has seen it says
  "Not seen yet" about them, and why that may not be so.
- Up to 200 messages wait for each person. Those with an old version never fetch them, so older ones are dropped.
