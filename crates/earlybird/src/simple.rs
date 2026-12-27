//! The plain design. It shows one thing at a time, in one of three ways:
//!
//! - At home, what is new: every message we have not read, by where it was said, to answer right there. See `news`.
//! - One conversation has the whole window, with one line to write in. Writing the name of a place in it goes there.
//!   See `line` and `finder`.
//! - Two conversations or more stand side by side, each in the colour of its server. See `beside`.
//!
//! Everywhere there is to go is in one list, which comes when one asks for it, or stays. See `places`.

pub mod beside;
pub mod finder;
pub mod line;
pub mod news;
pub mod places;

use std::collections::HashMap;

use earlybird_core::{EventId, Node, ServerId};
use gpui_kit::TestSupportExt;
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::design::Design;
use crate::ease::Ease;
use crate::format::colour_among;
use crate::sidebar::COLUMN;
use crate::theme::{self, Palette, coloured, palette, within};
use crate::{aside, chat, friends, home, pages, sidebar, talks, voice};

/// The setting for a list that stays, and that for conversations without the colours of their servers.
const LIST: &str = "simple/list";
const COLOURS: &str = "simple/colours";
/// How wide a window has to be for the list to stay beside a conversation.
const LIST_FITS: f32 = 820.;

/// What only this design keeps.
#[derive(Default)]
pub struct Simple {
    /// Whether the list of places stays, or lies over the window until one has gone somewhere.
    pub kept: bool,
    pub open: bool,
    /// Whether every server has its own colour.
    pub colourful: bool,
    pub columns: Vec<beside::Column>,
    pub across: ScrollHandle,
    pub finding: Option<finder::Finding>,
    /// Whether that was closed for what is being written now.
    pub not_finding: bool,
    /// What was new since we came home, and the boxes to answer it in.
    pub news: Vec<news::Fresh>,
    pub answers: HashMap<EventId, news::Answer>,
}

impl Simple {
    pub fn kept(node: &Node) -> Self {
        let list = node.setting(LIST);
        // Most tests are about what is in the list, and have it stay.
        let colours = node.setting(COLOURS);
        #[cfg(feature = "driver")]
        let list = list.or_else(|| std::env::var("EARLYBIRD_LIST").ok());
        #[cfg(feature = "driver")]
        let colours = colours.or_else(|| std::env::var("EARLYBIRD_COLOURS").ok());
        Self { kept: list.as_deref() == Some("kept"), colourful: colours.as_deref() == Some("on"), ..Self::default() }
    }
}

/// The colour that private conversations have: a quiet one, unlike that of any server. That of paper is mud in the dark.
fn slate() -> Hsla {
    rgb(0x71789C).into()
}

/// The colour of what is new, beside no server in particular.
fn morning() -> Hsla {
    rgb(0x3F7FC4).into()
}

impl Earlybird {
    /// Whether conversations have colours of their own. Not for whoever wants everything to stand out more.
    fn is_colourful(&self, cx: &App) -> bool {
        self.design == Design::Simple && self.simple.colourful && !cx.global::<Ease>().strong
    }

    /// The colour of the place that a conversation is in.
    fn hue_of(&self, server: &ServerId) -> Hsla {
        let node = self.client.node();
        let home = if node.talk(server).is_some() { talks::home_of(&node, server) } else { Some(*server) };
        home.map_or_else(slate, |home| colour_among(&home, &node.my_servers()))
    }

    /// The colours of the page of a conversation, if not those of the theme.
    pub fn page_colours(&self, server: &ServerId, cx: &App) -> Option<Palette> {
        let hue = self.is_colourful(cx).then(|| self.hue_of(server))?;
        Some(theme::usual(cx).page_of(hue, cx.theme().is_dark()))
    }

    /// The colours of the bar one writes in there.
    pub fn bar_colours(&self, server: &ServerId, cx: &App) -> Option<Palette> {
        let hue = self.is_colourful(cx).then(|| self.hue_of(server))?;
        Some(theme::usual(cx).bar_of(hue, cx.theme().is_dark()))
    }

    /// Those of what stands beside no server in particular.
    pub fn home_colours(&self, cx: &App) -> Option<Palette> {
        self.is_colourful(cx).then(|| theme::usual(cx).page_of(morning(), cx.theme().is_dark()))
    }

    /// Whether the list has a place of its own beside a conversation.
    pub fn list_stays(&self) -> bool {
        self.simple.kept && self.room.width >= px(LIST_FITS)
    }

    /// Whether the list is on screen, one way or another.
    pub fn list_shown(&self) -> bool {
        self.list_stays() || self.simple.open || self.server.is_none() && self.pages.is_none()
    }

    pub fn toggle_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.design != Design::Simple || self.list_stays() || self.server.is_none() {
            return;
        }
        self.simple.open = !self.simple.open;
        if !self.simple.open {
            self.focus_composer(window, cx);
        }
        cx.notify();
    }

    pub fn keep_list(&mut self, kept: bool, window: &mut Window, cx: &mut Context<Self>) {
        (self.simple.kept, self.simple.open) = (kept, false);
        let result = self.client.node().set_setting(LIST, if kept { "kept" } else { "comes" });
        self.report(result, window, cx);
    }

    pub fn use_colours(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.simple.colourful = on;
        // Those beside this one, and in windows of their own.
        self.tell_outside(cx, move |app, _, cx| {
            app.simple.colourful = on;
            cx.notify();
        });
        let result = self.client.node().set_setting(COLOURS, if on { "on" } else { "off" });
        self.report(result, window, cx);
    }

    /// Whether what one writes in is all there is, with nothing beside it that shows a call or who we are.
    pub fn is_bare(&self) -> bool {
        self.design == Design::Simple && self.main.is_none() && !self.list_shown()
    }
}

/// Around what is in place of a conversation, for the keyboard to find it.
fn middle(app: &Earlybird) -> Div {
    div().flex_1().min_w_0().h_full().flex().track_focus(&app.regions.page)
}

/// The whole window. `stage` is the screen we watch, if it is shown here.
pub fn frame(app: &mut Earlybird, stage: Option<AnyElement>, cx: &mut Context<Earlybird>) -> AnyElement {
    let full = app.stage_is_full();
    if app.client.node().display_name().is_none() {
        let bar = sidebar::top_bar(app, cx);
        return div().size_full().flex().flex_col().child(bar).child(home::welcome(app, cx)).into_any_element();
    }
    let page = pages::view(app, cx);
    let on_page = page.is_some() && stage.is_none();
    let server = app.server.filter(|_| stage.is_none() && !on_page);
    // The bar at the top belongs to what fills the window.
    let around = match server {
        Some(_) if app.is_side_by_side() => None,
        Some(server) => app.page_colours(&server, cx).filter(|_| chat::is_ours(app, &server)),
        None if stage.is_some() || on_page => None,
        None => app.home_colours(cx),
    };
    let bar = (!full).then(|| within(around, || coloured(around, sidebar::top_bar(app, cx))));
    let body = div().relative().flex().flex_1().min_h_0();
    let list = |app: &Earlybird, cx: &App| app.parts.left(&app.regions, places::WIDE, cx);
    let body = if let Some(stage) = stage {
        // With the list gone, the call is looked after below what we watch.
        let below = (!full && app.is_bare()).then(|| voice::strip(app, cx)).flatten();
        let below = below.map(|strip| div().flex_none().p_2().child(strip));
        body.when(!full && app.list_stays(), |this| this.child(list(app, cx)))
            .child(div().flex_1().min_w_0().h_full().flex().flex_col().child(stage).children(below))
    } else if on_page {
        body.child(app.parts.left(&app.regions, COLUMN, cx)).child(middle(app).children(page))
    } else if let Some(server) = server {
        let body = body.when(app.list_stays(), |this| this.child(within(around, || list(app, cx))));
        let body = if app.is_side_by_side() {
            body.child(beside::view(app, server, cx))
        } else {
            body.child(line::talk(app, server, line::Shape::Whole, cx))
                .when(app.members_shown() && chat::is_ours(app, &server), |this| {
                    this.child(within(around, || app.parts.members(&app.regions, COLUMN, cx)))
                })
        };
        body.when(app.simple.open && !app.list_stays(), |this| {
            this.children(within(around, || over(app, cx)).map(|part| coloured(around, part)))
        })
    } else {
        let page = if app.friends.open { friends::view(app, cx) } else { news::page(app, cx) };
        let colours = app.home_colours(cx);
        body.child(within(colours, || list(app, cx))).child(middle(app).child(page))
    };
    let body = aside::beside(app, body, cx);
    div().size_full().flex().flex_col().children(bar).child(body).into_any_element()
}

/// The list over the window, for as long as one looks at it. A click beside it closes it.
fn over(app: &Earlybird, cx: &mut Context<Earlybird>) -> [AnyElement; 2] {
    let p = palette(cx);
    let away = div()
        .id("beside-the-list")
        .absolute()
        .inset_0()
        .occlude()
        .bg(black().opacity(0.35))
        .on_click(cx.listener(|app, _, window, cx| app.toggle_list(window, cx)));
    let list = div()
        .id("places-over")
        .test_support()
        .absolute()
        .left_0()
        .top_0()
        .bottom_0()
        .occlude()
        .bg(p.sidebar)
        .shadow_lg()
        .child(app.parts.left(&app.regions, places::WIDE, cx));
    [away.into_any_element(), list.into_any_element()]
}
