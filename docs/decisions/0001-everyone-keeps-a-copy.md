# 1. Everyone keeps a copy of a server

Status: chosen

## What for

Friends want a server without renting a machine, and without one of them having to leave a PC on.

## Chosen

Each member's PC keeps the whole server. Everything that happens is a small signed event, and copies hand each other the
events they lack. Each copy works out from the events, by the same rules, who may do what and what the server looks like.
Nobody's copy is the real one, and a server lives as long as one member keeps it.

## Considered

- **One friend hosts.** Simpler, and that friend can enforce anything. The server is gone whenever they are, and they can
  read and change all of it.
- **A rented machine.** Always there. Someone has to pay for it, look after it and be trusted with it, and that is what we
  want to be rid of.
- **Copies that agree by voting.** It settles every dispute over order. It also needs most members to be online, which
  friends rarely are.

## Costs

- Two people have to be online at the same time, or have a friend online in between, for a message to get across.
- What was said cannot be taken back from someone who has it. Deleting asks copies to forget, and a modified one can refuse.
- Every copy replays the past with its own rules, so the rules for something already released can never change. A new rule
  needs a new kind of event.
- Everyone stores everything, which suits friends, not thousands of strangers.
