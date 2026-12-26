# 10. One app, two looks

Status: chosen. [Decision 14](0014-simple-has-ideas-of-its-own.md) says what Simple is now.

## What for

The first window looked much like other chat apps: a strip of servers, two lists and a chat. It works, but nothing in it is
Earlybird's own. A new look was wanted that is, without taking the plain one from those who prefer it.

## Chosen

Both are in the app. **Skies** is what everyone starts with: every server has a view and fills the window. **Simple** is the
plain look from before, with its themes. Settings, under Look, changes between them at once, without a restart and without
leaving a call. Whoever had Earlybird before is told once, with a button for each.

The choice is kept on this PC and never sent. What friends can see of it is a server's view, which is part of the server like
its name: people in Simple can set it too, so that it is there for the others.

What a feature does, asks and says is written once. The looks share the messages, the pages for settings, the pop-ups, and
all that happens after a click. They differ in where things are, and in how lists, the top bar and a call are drawn. In
`earlybird/src`, `skies/` has the new ones, and `simple.rs` and `sidebar.rs` the plain ones.

Every test of the whole app runs in either look: names for screen readers are the same in both, and those are what the tests
click on.

The views are drawn by the app from a few shapes and colours. No picture is downloaded or stored, and they fit any window.
They are drawn once and kept: typing a message draws neither the view nor the lists again, and a test counts that.

## Considered

- **Only the new look.** Half the work to keep up. But a window people use for hours a day should not change under them
  without a way back.
- **The new look as another theme.** Themes set colours. Here the servers move from a strip to a home screen and the call from
  a corner to a bar, which no list of colours can say.
- **Photos as views.** Larger, someone's property, and harder to read text on.

## Costs

- Whatever changes where things are has to be done, and looked at, twice.
- Themes only work in Simple. Skies has night and day.
- Skies takes about 17 MB more memory. Measured on one PC against the version before it, starting, being in a call, sharing
  and watching take no more than they did. Opening a server takes 12 ms instead of 11.
- Friends on 0.1.1 do not see a server's new name or its view: that version skips what it does not know.
