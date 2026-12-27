//! A conversation in a window of its own, and the call in a small one that stays on top of everything.
//!
//! A conversation's window is a second `Earlybird` that shows only that one. It shares our copy of everything and the
//! network with the main window, but what is typed, answered or edited in it is its own, so nothing written in one
//! window can end up in the conversation of the other. Only the main window hears from the network. It passes on that
//! something changed.

use earlybird_core::{EventId, Node, ServerId};
use gpui_kit::component::TitleBar;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::design::{is_skies, letters};
use crate::part::Part;
use crate::sidebar::COLUMN;
use crate::simple::line::{self, Shape};
use crate::theme::{palette, within};
use crate::{chat, ease, skies, talks, voice};

const SIZE: Size<Pixels> = size(px(520.), px(640.));
const SMALLEST: Size<Pixels> = size(px(380.), px(320.));

/// The main window, for a window with one conversation.
#[derive(Clone)]
pub struct Main {
    app: WeakEntity<Earlybird>,
    window: AnyWindowHandle,
    kind: Kind,
}

/// Where a conversation is, if it is not the one that the main window itself shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Window,
    /// A column in the main window: see `simple::beside`.
    Column,
    /// At the right edge of the main window: see `aside`.
    Aside,
}

impl Main {
    pub fn column(app: WeakEntity<Earlybird>, window: AnyWindowHandle) -> Self {
        Self { app, window, kind: Kind::Column }
    }

    pub fn aside(app: WeakEntity<Earlybird>, window: AnyWindowHandle) -> Self {
        Self { app, window, kind: Kind::Aside }
    }

    pub fn is_column(&self) -> bool {
        self.kind == Kind::Column
    }

    pub fn is_aside(&self) -> bool {
        self.kind == Kind::Aside
    }

    /// Whether it is in the main window, and not in one of its own.
    pub fn is_inside(&self) -> bool {
        self.kind != Kind::Window
    }
}

/// Whether a conversation is still there for us to read.
pub fn is_there(node: &Node, (server, channel): &(ServerId, EventId)) -> bool {
    let ours = node.my_servers().contains(server) || node.talks().contains(server);
    ours && node.server(server).is_some_and(|state| state.channel(channel).is_some())
}

/// A window with one conversation, for the main one.
pub struct Outside {
    place: (ServerId, EventId),
    app: WeakEntity<Earlybird>,
    pub window: AnyWindowHandle,
}

/// What a conversation is called: a channel, or the people in it.
fn title(app: &Earlybird) -> String {
    let node = app.client.node();
    let Some((server, channel)) = app.server.zip(app.channel) else { return "Earlybird".to_owned() };
    if node.talk(&server).is_some() {
        return talks::title(&node, &server);
    }
    let name =
        node.server(&server).and_then(|state| Some(format!("{} · {}", state.channel(&channel)?.name, state.name)));
    name.unwrap_or_else(|| "Earlybird".to_owned())
}

impl Earlybird {
    /// Opens what is on screen in a window of its own: a conversation or the screen we watch. If a conversation has one
    /// already, brings that forward.
    pub fn pop_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.on_stage() {
            return self.pop_out_stage(window, cx);
        }
        let Some(place) = self.server.zip(self.channel).filter(|_| self.main.is_none()) else { return };
        if let Some(there) = self.outside.iter().find(|outside| outside.place == place)
            && there.window.update(cx, |_, window, _| window.activate_window()).is_ok()
        {
            return;
        }
        let main = Main { app: cx.weak_entity(), window: window.window_handle(), kind: Kind::Window };
        let (client, data_dir, reach) = (self.client.clone(), self.data_dir.clone(), self.reach);
        let name = title(self);
        cx.spawn_in(window, async move |this, cx| {
            let opened = cx.update(|_, cx| {
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, SIZE, cx))),
                    window_min_size: Some(SMALLEST),
                    titlebar: Some(TitlebarOptions { title: Some(name.into()), ..TitleBar::title_bar_options() }),
                    ..TitleBar::window_options()
                };
                gpui_kit::open_window(options, cx, move |window, cx| {
                    cx.new(|cx| Earlybird::beside_main(client, data_dir, reach, main, place, window, cx))
                })
            });
            let opened = match opened {
                Ok(opened) => opened.await,
                Err(_) => return,
            };
            let _ = this.update_in(cx, |this, window, cx| match opened {
                Ok((window, app)) => this.outside.push(Outside { place, app: app.downgrade(), window }),
                Err(error) => drop(this.report(Err(error.context("no window could be opened")), window, cx)),
            });
        })
        .detach();
    }

    /// In a window with one conversation: does this in the main window instead, and brings that forward. Says whether
    /// it did.
    pub fn in_main(
        &self,
        cx: &mut Context<Self>,
        go: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> bool {
        self.tell_main(cx, |app, window, cx| {
            window.activate_window();
            go(app, window, cx);
        })
    }

    /// The conversation that this window shows, if it is one with only that.
    pub fn shown_beside(&self, window: AnyWindowHandle) -> Option<(ServerId, EventId)> {
        self.outside.iter().find(|outside| outside.window == window).map(|outside| outside.place)
    }

    /// The same, but leaves the windows as they are.
    pub fn tell_main(
        &self,
        cx: &mut Context<Self>,
        go: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> bool {
        let Some(Main { app, window, .. }) = self.main.clone() else { return false };
        // Not now: this may come from something the main window itself is in the middle of.
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| app.update(cx, |app, cx| go(app, window, cx)));
        });
        true
    }

    /// Has the other windows, the columns beside the first and the one at the edge do something too. Those that were closed are forgotten.
    pub fn tell_outside(
        &mut self,
        cx: &mut Context<Self>,
        go: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + Clone + 'static,
    ) {
        self.outside.retain(|outside| outside.app.upgrade().is_some());
        let outside = self.outside.iter().map(|outside| (outside.app.clone(), Some(outside.window)));
        let columns = self.simple.columns.iter().map(|column| (column.app.downgrade(), self.window));
        let aside = self.aside.talk.iter().map(|talk| (talk.app.downgrade(), self.window));
        for (app, window) in outside.chain(columns).chain(aside) {
            let (Some(window), go) = (window, go.clone()) else { continue };
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, cx| app.update(cx, |app, cx| go(app, window, cx)));
            });
        }
    }

    /// Whether the one conversation of this window can still be read.
    pub fn still_there(&self) -> bool {
        self.server.zip(self.channel).is_some_and(|place| is_there(&self.client.node(), &place))
    }

    /// Everything in a window with one conversation.
    pub fn alone(&mut self, server: ServerId, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let skies = is_skies(cx);
        let colours = if skies { None } else { self.page_colours(&server, cx) };
        let p = colours.unwrap_or(p);
        let behind = if skies { transparent_black() } else { p.rail };
        let bar = TitleBar::new().bg(behind).when(skies, |this| this.border_0()).child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap_2()
                .text_size(letters(12., cx))
                .child(self.crow(18., cx))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.secondary)
                        .child(title(self)),
                ),
        );
        let talk = if skies { chat::view(self, server, cx) } else { line::talk(self, server, Shape::Window, cx) };
        let body = div().flex().flex_1().min_h_0().child(talk).when(self.show_members, |this| {
            let wide = if skies { skies::PEOPLE } else { COLUMN };
            this.child(within(colours, || self.parts.members(&self.regions, wide, cx)))
        });
        if skies {
            return skies::alone(self, bar.into_any_element(), body, cx);
        }
        div().size_full().flex().flex_col().child(bar).child(body).into_any_element()
    }

    /// Shows who is in the call in a small window that stays on top, or closes that window.
    pub fn toggle_small_call(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(small) = self.small_call.take()
            && small.update(cx, |_, window, _| window.remove_window()).is_ok()
        {
            return cx.notify();
        }
        if self.call.is_none() {
            return;
        }
        let app = cx.entity();
        cx.spawn_in(window, async move |this, cx| {
            let opened = cx.update(|_, cx| {
                let size = SmallCall::size(1);
                // In the corner, clear of the taskbar.
                let screen = cx.primary_display().map_or_else(Bounds::default, |display| display.bounds());
                let corner = screen.bottom_right() - point(size.width + px(24.), size.height + px(320.));
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(corner, size))),
                    titlebar: Some(TitlebarOptions { title: Some("Call".into()), ..TitleBar::title_bar_options() }),
                    kind: WindowKind::PopUp,
                    is_resizable: false,
                    // What has the keyboard, such as a game, keeps it.
                    focus: false,
                    ..TitleBar::window_options()
                };
                gpui_kit::open_window(options, cx, move |window, cx| cx.new(|cx| SmallCall::new(app, window, cx)))
            });
            let opened = match opened {
                Ok(opened) => opened.await,
                Err(_) => return,
            };
            let _ = this.update_in(cx, |this, window, cx| {
                match opened {
                    Ok((window, _)) => this.small_call = Some(window),
                    Err(error) => drop(this.report(Err(error.context("no window could be opened")), window, cx)),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// The call in a small window. It goes when the call ends.
struct SmallCall {
    people: usize,
    part: Entity<Part>,
    _changes: Subscription,
}

impl SmallCall {
    /// More than this many people scroll.
    const MOST: usize = 8;

    fn size(people: usize) -> Size<Pixels> {
        size(px(232.), px(voice::SMALL_AROUND + voice::SMALL_ROW * people.clamp(1, Self::MOST) as f32))
    }

    fn new(app: Entity<Earlybird>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let part = Part::new(&app, "small call", voice::small, cx);
        let changes = cx.observe_in(&app, window, |this, app, window, cx| {
            match app.read(cx).people_in_call() {
                0 => window.remove_window(),
                people if people != this.people => {
                    this.people = people;
                    window.resize(Self::size(people));
                }
                _ => {}
            }
            cx.notify();
        });
        let people = app.read(cx).people_in_call();
        window.resize(Self::size(people));
        ease::follow(window, true);
        Self { people, part, _changes: changes }
    }
}

impl Render for SmallCall {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        div()
            .size_full()
            .bg(p.sidebar)
            .border_1()
            .border_color(p.strong_border)
            .text_color(p.text)
            .child(self.part.clone())
    }
}
