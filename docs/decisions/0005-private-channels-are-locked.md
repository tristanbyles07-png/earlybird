# 5. Private channels are locked, not hidden

Status: chosen

## What for

A channel that only some members can read, on a server where every member keeps a copy.

## Chosen

A private channel is a group conversation that belongs to a server. What is said in it is locked with a key that only its
people have, and it is not part of what every member keeps. It travels as private messages do, held by other members for
those who are away ([2](0002-friends-hold-private-messages.md)). Who is in it follows from roles. When those change, the
next copy to say something there, or that of an admin before that, makes a new key for the people who should have it now.

## Considered

- **Hide the channel in the window.** Easy, and it would look the same. The messages would be readable on every member's
  disk.
- **Put the locked messages among the server's own.** There would be one way for messages to travel instead of two. Every
  member would store what they can never read, and see how much is said there and by whom.

## Costs

- Someone let in reads what is said from then on, not what was said before.
- Someone put out keeps what they had already read, and may still be sent what is said by those who have not heard of it.
- Members who hold messages for others see who is in the channel, who wrote when, and roughly how much.
- A channel for more than 200 people cannot be private.
