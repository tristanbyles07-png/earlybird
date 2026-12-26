//! Whole pages in place of the conversation, with all there is to set for a server or for the app itself: a list of them
//! at the left, and the one that is open beside it.

use std::cell::Cell;
use std::rc::Rc;

use earlybird_core::{Node, Power, Rank, ServerId};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Disableable, Icon, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::birds::maker;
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
    Delete,
}

impl Page {
    pub const ALL: [(Self, IconName, &'static str); 11] = [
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
        (Self::Delete, IconName::Trash, "Delete"),
    ];

    /// Whether somebody has it in their list. What they may read but not change is there too.
    pub fn is_shown(self, node: &Node, sight: Sight, server: &ServerId) -> bool {
        match self {
            Self::View | Self::Filter => roles::may(node, sight, server, Power::Rules),
            Self::Channels => roles::may(node, sight, server, Power::Channels),
            Self::Delete => roles::my_rank(node, sight, server) == Some(Rank::Owner),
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
    /// Whether both are in the same list of pages.
    pub fn is_beside(self, other: Self) -> bool {
        match (self, other) {
            (Self::Server(one, _), Self::Server(other, _)) => one == other,
            (Self::App(_), Self::App(_)) => true,
            _ => false,
        }
    }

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
    draft: Draft,
    /// It takes all the room there is, and scrolls by itself.
    fills: bool,
}

/// Whether what is written on a page has been saved. The page itself and whoever has it open both hold it.
#[derive(Clone, Default)]
pub struct Draft(Rc<Cell<Saving>>);

#[derive(Clone, Copy, Default)]
struct Saving {
    unsaved: bool,
    /// The button was used since the page was opened.
    saved: bool,
}

impl Draft {
    pub fn is_unsaved(&self) -> bool {
        self.0.get().unsaved
    }

    /// Something is there that would be missed.
    pub fn set_unsaved(&self, unsaved: bool) {
        self.0.set(Saving { unsaved, ..self.0.get() });
    }

    /// What was written is safe. Said at once, as the page may be left before it is drawn again.
    pub fn saved(&self) {
        self.0.set(Saving { unsaved: false, saved: true });
    }

    /// Something else is on the page now, or what was written is given up.
    pub fn start_over(&self) {
        self.0.set(Saving::default());
    }

    /// The button that saves what was changed.
    pub fn button(&self, id: &'static str, label: &'static str, changed: bool) -> Button {
        self.set_unsaved(changed);
        let button = Button::new(id).primary().disabled(!changed);
        // Said here, and not in a note, which would lie over the page.
        let done = self.0.get().saved && !changed;
        if done { button.icon(Icon::new(IconName::Check)).label("Saved") } else { button.label(label) }
    }
}

impl Inside {
    /// A page on which something is written first, and saved then.
    pub fn draft(page: impl Into<AnyView>, draft: Draft) -> Self {
        Self { page: page.into(), foot: None, draft, fills: false }
    }

    /// The same, with something below it. `draw` makes that, if there is anything.
    pub fn with_foot<T: Render>(page: Entity<T>, draft: Draft, draw: DrawFoot<T>, cx: &mut App) -> Self {
        let foot = cx.new(|cx| Foot { _changes: cx.observe(&page, |_, _, cx| cx.notify()), page: page.clone(), draw });
        Self { page: page.into(), foot: Some(foot.into()), draft, fills: false }
    }

    /// Gives it all the room there is. It has to see to its scrolling itself.
    #[must_use]
    pub fn filling(self) -> Self {
        Self { fills: true, ..self }
    }
}

type DrawFoot<T> = fn(&mut T, &mut Context<T>) -> Option<Div>;

struct Foot<T> {
    page: Entity<T>,
    draw: DrawFoot<T>,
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
        Self { page, foot: None, draft: Draft::default(), fills: false }
    }
}

/// One line in the list of pages.
pub struct Line {
    pub place: Place,
    pub icon: IconName,
    pub name: &'static str,
    pub open: bool,
    /// What was written there has yet to be saved.
    pub unsaved: bool,
}

/// Where the way back leads, and all the pages there are beside the one that is open.
pub fn list(app: &Earlybird) -> Option<(String, Vec<Line>)> {
    let open = app.pages.as_ref()?.place;
    let line = |place, icon, name| {
        let unsaved = app.drafts.iter().any(|(one, _)| *one == place);
        Line { place, icon, name, open: place == open, unsaved }
    };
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

/// Beside a page with something on it that has yet to be saved.
pub fn unsaved_mark(cx: &App) -> impl IntoElement + use<> {
    let mark = div().id("unsaved").aria_label("Not saved yet").test_support();
    mark.flex_none().size(px(8.)).rounded_full().bg(style(cx).badge)
}

/// The page that is open, in the place of a conversation.
pub fn view(app: &Earlybird, cx: &App) -> Option<AnyElement> {
    let open = app.pages.as_ref()?;
    let kind = if matches!(open.place, Place::App(_)) { "Settings" } else { "Server settings" };
    let page = div()
        .id("page")
        .aria_label(format!("{kind}: {}", open.place.title()))
        .test_support()
        .flex_1()
        .min_h_0()
        .px(px(28.))
        .pt(px(26.));
    let page = if open.inside.fills { page } else { page.track_scroll(&open.scroll).overflow_y_scroll().pb(px(28.)) };
    let page = page.child(open.inside.page.clone());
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
        Place::App(Section::Bird) => return maker::page(app, cx),
        Place::App(section) => return settings::page(app, section, window, cx).into(),
        Place::Server(server, page) => (server, page),
    };
    let page = match page {
        Page::View => return server::view(app, server, window, cx),
        Page::Roles => return roles::page(app, server, None, window, cx),
        Page::People => server::people(server, cx),
        Page::Channels => server::channels(app, server, window, cx),
        Page::Extras => extras::page(server, window, cx),
        Page::Events => events::page(server, cx),
        Page::About => return about::page(app, server, window, cx),
        Page::Filter => return automod::page(app, server, window, cx),
        Page::Copy => server::copy(server, cx),
        Page::Leave => server::leave(server, cx),
        Page::Delete => server::delete(server, cx),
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
        let here = self.on_stage() || self.at_lounge();
        let over_stage = self.pages.as_ref().map_or(here, |open| open.over_stage);
        self.leave_page(Some(place), window, cx);
        self.clear_stage();
        (self.menu_open, self.members_over) = (false, false);
        // What was written there and not saved is still there.
        let left = self.drafts.iter().position(|(one, _)| *one == place).map(|at| self.drafts.remove(at).1);
        let inside = left.unwrap_or_else(|| inside(self, window, cx));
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
        let Some(over_stage) = self.leave_page(None, window, cx) else { return false };
        if over_stage && self.watching().is_some() {
            self.show_stage(window, cx);
        } else if over_stage && self.call.is_some() && self.design == Design::Skies {
            self.open_lounge(window, cx);
        } else {
            self.refresh(window, cx);
            self.focus_composer(window, cx);
        }
        true
    }

    /// Puts away the page that is open, on the way to another one or elsewhere. What was not saved is kept until one
    /// comes back to it, and that is said. Gives whether a screen made way for the page.
    pub fn leave_page(&mut self, to: Option<Place>, window: &mut Window, cx: &mut Context<Self>) -> Option<bool> {
        let open = self.pages.take()?;
        let place = open.place;
        if open.inside.draft.is_unsaved() {
            self.drafts.push((place, open.inside));
            if to != Some(place) {
                let app = cx.entity();
                let text =
                    format!("“{}” has changes that are not saved yet. Click here to go back to them.", place.title());
                let note = Notification::info(text).on_click(move |_, window, cx| {
                    app.update(cx, |app, cx| app.open_page(place, window, cx));
                });
                window.push_notification(note, cx);
            }
        }
        Some(open.over_stage)
    }

    /// Whether the page that is open is still there for us. We may have lost a role, or the whole server.
    pub fn keep_page(&mut self) {
        let node = self.client.node();
        let mine = node.my_servers();
        let there = |place: &Place| match place {
            Place::Server(server, page) => mine.contains(server) && page.is_shown(&node, self.sight, server),
            Place::App(_) => true,
        };
        self.drafts.retain(|(place, _)| there(place));
        if self.pages.as_ref().is_some_and(|open| !there(&open.place)) {
            self.pages = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Draft;

    #[test]
    fn nothing_is_missed_once_it_is_saved_or_given_up() {
        // The page and the app both hold it.
        let (page, app) = (Draft::default(), Draft::default());
        assert!(!page.is_unsaved());
        page.set_unsaved(true);
        assert!(page.clone().is_unsaved() && !app.is_unsaved());
        let app = page.clone();
        page.saved();
        assert!(!app.is_unsaved(), "it may be left before it is drawn again");
        page.set_unsaved(true);
        page.start_over();
        assert!(!app.is_unsaved());
    }
}
