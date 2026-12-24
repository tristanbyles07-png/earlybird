//! Whole pages in place of the conversation, with all there is to set for a server or for the app itself: a list of them
//! at the left, and the one that is open beside it.

use earlybird_core::{Node, Power, ServerId};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, Icon};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::design::{Design, heading, is_skies, style};
use crate::gallery::Clock;
use crate::profile::small_heading;
use crate::roles::{self, Sight};
use crate::settings::{self, Section};
use crate::theme::palette;
use crate::{about, automod, events, extras, server, sidebar, skies, talks, you};

/// What there is to see and set about a server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    View,
    Roles,
    People,
    Channels,
    Extras,
    Events,
    About,
    Filter,
    Copy,
    Leave,
}

impl Page {
    pub const ALL: [(Self, IconName, &'static str); 10] = [
        (Self::View, IconName::Mountain, "Name and view"),
        (Self::Roles, IconName::Crown, "Roles"),
        (Self::People, IconName::Users, "People"),
        (Self::Channels, IconName::MessagesSquare, "Channels"),
        (Self::Extras, IconName::FaceSlightlySmiling, "Emoji, stickers and sounds"),
        (Self::Events, IconName::Calendar, "Events"),
        (Self::About, IconName::BookOpen, "About and rules"),
        (Self::Filter, IconName::ShieldCheck, "Message filter"),
        (Self::Copy, IconName::Archive, "Save a copy"),
        (Self::Leave, IconName::LogOut, "Leave"),
    ];

    /// Whether somebody has it in their list. What they may read but not change is there too.
    fn is_shown(self, node: &Node, sight: Sight, server: &ServerId) -> bool {
        match self {
            Self::View | Self::Filter => roles::may(node, sight, server, Power::Rules),
            Self::Channels => roles::may(node, sight, server, Power::Channels),
            _ => true,
        }
    }

    /// The first one somebody has.
    pub fn first(node: &Node, sight: Sight, server: &ServerId) -> Self {
        let shown = Self::ALL.into_iter().map(|(page, ..)| page).find(|page| page.is_shown(node, sight, server));
        shown.unwrap_or(Self::Roles)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Server(ServerId, Page),
    App(Section),
}

impl Place {
    fn title(self) -> &'static str {
        let title = match self {
            Self::Server(_, open) => Page::ALL.iter().find(|(page, ..)| *page == open).map(|(.., title)| *title),
            Self::App(open) => Section::ALL.iter().find(|(section, ..)| *section == open).map(|(.., title)| *title),
        };
        title.unwrap_or_default()
    }
}

/// The page that is open.
pub struct Open {
    pub place: Place,
    inside: Inside,
    /// Another one for each page, so that each starts at its top.
    scroll: ScrollHandle,
    /// Whether the screen we watch made way for it.
    over_stage: bool,
}

/// What a page shows.
pub struct Inside {
    page: AnyView,
    /// Stays in sight below it, however far down one is.
    foot: Option<AnyView>,
}

/// A page with something below it. `draw` makes that, if there is anything.
pub fn with_foot<T: Render>(page: Entity<T>, draw: fn(&mut T, &mut Context<T>) -> Option<Div>, cx: &mut App) -> Inside {
    let foot = cx.new(|cx| Foot { _changes: cx.observe(&page, |_, _, cx| cx.notify()), page: page.clone(), draw });
    Inside { page: page.into(), foot: Some(foot.into()) }
}

struct Foot<T> {
    page: Entity<T>,
    draw: fn(&mut T, &mut Context<T>) -> Option<Div>,
    _changes: Subscription,
}

impl<T: Render> Render for Foot<T> {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let draw = self.draw;
        div().children(self.page.update(cx, draw))
    }
}

impl From<AnyView> for Inside {
    fn from(page: AnyView) -> Self {
        Self { page, foot: None }
    }
}

/// One line in the list of pages.
pub struct Line {
    pub place: Place,
    pub icon: IconName,
    pub name: &'static str,
    pub open: bool,
}

/// Where the way back leads, and all the pages there are beside the one that is open.
pub fn list(app: &Earlybird) -> Option<(String, Vec<Line>)> {
    let open = app.pages.as_ref()?.place;
    let line = |place, icon, name| Line { place, icon, name, open: place == open };
    let node = app.client.node();
    let lines = match open {
        Place::Server(server, _) => {
            let shown = Page::ALL.into_iter().filter(|(page, ..)| page.is_shown(&node, app.sight, &server));
            shown.map(|(page, icon, name)| line(Place::Server(server, page), icon, name)).collect()
        }
        Place::App(_) => {
            Section::ALL.into_iter().map(|(section, icon, name)| line(Place::App(section), icon, name)).collect()
        }
    };
    let back = match app.server {
        Some(id) if node.talk(&id).is_some() => talks::title(&node, &id),
        Some(id) => node.server(&id).map(|state| state.name.clone()).unwrap_or_default(),
        None if app.friends.open => "Friends".to_owned(),
        None => "Home".to_owned(),
    };
    Some((back, lines))
}

/// The page that is open, in the place of a conversation.
pub fn view(app: &Earlybird, cx: &App) -> Option<AnyElement> {
    let open = app.pages.as_ref()?;
    let kind = if matches!(open.place, Place::App(_)) { "Settings" } else { "Server settings" };
    let page = div()
        .id("page")
        .aria_label(format!("{kind}: {}", open.place.title()))
        .test_support()
        .track_scroll(&open.scroll)
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .px(px(28.))
        .pt(px(26.))
        .pb(px(28.))
        .child(open.inside.page.clone());
    let whole = div().flex_1().min_w_0().h_full().flex().flex_col().bg(style(cx).sheet);
    Some(whole.child(page).children(open.inside.foot.clone()).into_any_element())
}

/// How wide a page is, inside its margins.
pub fn room(app: &Earlybird) -> f32 {
    let beside = match app.design {
        Design::Skies => skies::side::WIDE + 16.,
        Design::Simple => sidebar::RAIL + sidebar::COLUMN,
    };
    app.room.width.as_f32() - beside - 56.
}

/// What stands at the top of a page. `main`: the one thing to do there.
pub fn head(title: impl Into<SharedString>, about: impl Into<SharedString>, main: Option<AnyElement>, cx: &App) -> Div {
    let about = div().mt(px(4.)).text_color(palette(cx).secondary).child(about.into());
    let size = if is_skies(cx) { 26. } else { 22. };
    div()
        .mb(px(20.))
        .flex()
        .items_start()
        .gap_4()
        .child(div().flex_1().min_w_0().child(heading(size, cx).child(title.into())).child(about))
        .children(main.map(|main| div().flex_none().child(main)))
}

/// The line below a page that stays in sight.
pub fn foot(inside: Div, cx: &App) -> Div {
    div().px(px(28.)).py(px(14.)).border_t_1().border_color(palette(cx).border).child(inside)
}

/// A few words above, and what they are about below them.
pub fn part(heading: &'static str, cx: &App) -> Div {
    div().flex().flex_col().gap_2().child(small_heading(heading, cx))
}

/// A line that explains something.
pub fn note(text: impl Into<SharedString>, cx: &App) -> Div {
    let size = style(cx).small;
    div().text_size(px(size)).line_height(px(size + 6.)).text_color(palette(cx).muted).child(text.into())
}

/// Something that belongs together, on a ground of its own.
pub fn boxed(cx: &App) -> Div {
    div().rounded(px(style(cx).card)).bg(palette(cx).surface)
}

/// What went wrong. `id` is what tests know it by.
pub fn warning(id: &'static str, problem: &Option<SharedString>, cx: &App) -> Option<AnyElement> {
    let problem = problem.clone()?;
    let line = div().id(id).aria_label(problem.clone()).test_support();
    Some(line.text_color(palette(cx).danger).child(problem).into_any_element())
}

/// The button that keeps what was changed. `saved`: it was used since the page was opened.
pub fn save(id: &'static str, label: &'static str, changed: bool, saved: bool) -> Button {
    let button = Button::new(id).primary().disabled(!changed);
    // Said here, and not in a note, which would lie over the page.
    if saved && !changed { button.icon(Icon::new(IconName::Check)).label("Saved") } else { button.label(label) }
}

type Draw = Box<dyn Fn(&mut Earlybird, &mut Context<Earlybird>) -> AnyElement>;

/// A page that keeps nothing itself, and only shows what the app knows.
struct Plain {
    app: Entity<Earlybird>,
    draw: Draw,
}

pub fn plain(
    draw: impl Fn(&mut Earlybird, &mut Context<Earlybird>) -> AnyElement + 'static,
    cx: &mut Context<Earlybird>,
) -> AnyView {
    let app = cx.entity();
    cx.new(|_| Plain { app, draw: Box::new(draw) }).into()
}

impl Render for Plain {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (id, draw) = (cx.entity_id(), &self.draw);
        self.app.update(cx, |app, cx| Clock::drawing(id, cx, |cx| draw(app, cx)))
    }
}

fn inside(app: &mut Earlybird, place: Place, window: &mut Window, cx: &mut Context<Earlybird>) -> Inside {
    let (server, page) = match place {
        Place::App(Section::You) => return you::page(app, false, window, cx),
        Place::App(section) => return settings::page(app, section, cx).into(),
        Place::Server(server, page) => (server, page),
    };
    let page = match page {
        Page::View => server::view(app, server, window, cx),
        Page::Roles => return roles::page(app, server, None, window, cx),
        Page::People => server::people(server, cx),
        Page::Channels => server::channels(app, server, window, cx),
        Page::Extras => extras::page(server, window, cx),
        Page::Events => events::page(server, cx),
        Page::About => about::page(app, server, window, cx),
        Page::Filter => automod::page(app, server, window, cx),
        Page::Copy => server::copy(server, cx),
        Page::Leave => server::leave(server, cx),
    };
    page.into()
}

impl Earlybird {
    /// Opens a page in place of the conversation.
    pub fn open_page(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        if self.pages.as_ref().is_some_and(|open| open.place == place) {
            self.menu_open = false;
            return cx.notify();
        }
        self.put_page(place, move |app, window, cx| inside(app, place, window, cx), window, cx);
    }

    /// The same, for one that starts in its own way.
    pub fn put_page(
        &mut self,
        place: Place,
        inside: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) -> Inside + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.main.is_some() {
            self.in_main(cx, move |app, window, cx| app.put_page(place, inside, window, cx));
            return;
        }
        if let Place::Server(server, _) = place
            && self.beside() != Some(server)
        {
            self.select_server(server, window, cx);
        }
        let over_stage = self.pages.as_ref().map_or(self.on_stage(), |open| open.over_stage);
        self.clear_stage();
        (self.menu_open, self.members_over) = (false, false);
        let inside = inside(self, window, cx);
        self.pages = Some(Open { place, inside, scroll: ScrollHandle::new(), over_stage });
        self.focus_composer(window, cx);
        cx.notify();
    }

    /// Opens what a server has, at the first page there is for us.
    pub fn open_server_settings(&mut self, server: ServerId, window: &mut Window, cx: &mut Context<Self>) {
        let first = Page::first(&self.client.node(), self.sight, &server);
        self.open_page(Place::Server(server, first), window, cx);
    }

    /// Goes back to what was there before. False if no page is open.
    pub fn close_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(open) = self.pages.take() else { return false };
        if open.over_stage && self.watching().is_some() {
            self.show_stage(window, cx);
        } else {
            self.refresh(window, cx);
            self.focus_composer(window, cx);
        }
        true
    }

    /// Whether the page that is open is still there for us. We may have lost a role, or the whole server.
    pub fn keep_page(&mut self) {
        let Some(Place::Server(server, page)) = self.pages.as_ref().map(|open| open.place) else { return };
        let node = self.client.node();
        let there = node.my_servers().contains(&server) && page.is_shown(&node, self.sight, &server);
        drop(node);
        if !there {
            self.pages = None;
        }
    }
}
