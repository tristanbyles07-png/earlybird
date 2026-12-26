//! The left side: the title bar, the rail of servers and the list of channels.

use earlybird_core::{EventId, Power, ServerId};
use earlybird_net::Reach;
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable, TitleBar};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::{Earlybird, tagged};
use crate::binds::{Does, hint, key_for};
use crate::design::{is_skies, label, style};
use crate::ease::Reachable;
use crate::format::{colour_among, initials};
use crate::model::Who;
use crate::order::{Dragged, movable};
use crate::pages::{self, Page, Place};
use crate::profile::{self, Pointed, face_and_sign};
use crate::server::{confirm_deleting, confirm_leaving, may_delete, may_leave};
use crate::settings::Section;
use crate::theme::{self, palette};
use crate::{about, aside, channels, dialogs, events, friends, hush, menus, reading, roles, talks, voice};

/// How high the bar across the top of each column is.
pub const HEADER: f32 = 48.;
/// How wide the columns on either side of the messages are.
pub const COLUMN: f32 = 240.;
/// How wide the rail is.
pub const RAIL: f32 = 72.;
/// How large a server is in the rail.
const TILE: f32 = 48.;

/// A button that is only a picture, and says what it does when pointed at.
pub fn tool(id: &'static str, icon: IconName, tip: impl Into<SharedString>) -> Button {
    let tip = tip.into();
    let button = Button::new(id).icon(Icon::new(icon)).tooltip(tip.clone()).accessibility_label(tip).cursor_pointer();
    match theme::quiet() {
        Some(quiet) => button.custom(quiet),
        None => button.ghost(),
    }
}

/// Looks like a box to search in, and opens the list of places to jump to.
pub fn find(text: &'static str, cx: &mut Context<Earlybird>) -> impl IntoElement + use<> {
    let p = palette(cx);
    div()
        .id("find")
        .aria_label("Find a place")
        .test_support()
        .w_full()
        .h(px(34.))
        .px_3()
        .flex()
        .items_center()
        .gap_2()
        .rounded(px(10.))
        .bg(p.field)
        .text_size(px(13.))
        .text_color(p.muted)
        .cursor_pointer()
        .reachable(cx)
        .hover(|s| s.text_color(p.text))
        .child(div().flex_1().min_w_0().truncate().child(text))
        .children(key_for(Does::Find, cx).map(|key| div().flex_none().text_size(px(11.)).child(key)))
        .on_click(cx.listener(|app, _, window, cx| dialogs::quick_switch(app, window, cx)))
}

/// A channel in the list, of either kind. `lit`: there is something new in it.
pub fn place(id: impl Into<ElementId>, icon: IconName, name: String, open: bool, lit: bool, cx: &App) -> Stateful<Div> {
    let p = palette(cx);
    div()
        .id(id)
        .h(px(32.))
        .px_2()
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded(px(10.))
        .cursor_pointer()
        .reachable(cx)
        .text_size(px(15.))
        .font_weight(if lit { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
        .text_color(if open || lit { p.bright } else { p.muted })
        .when(open, |this| this.bg(p.active))
        .when(!open, |this| this.hover(|s| s.bg(p.hover).text_color(p.text)))
        .child(Icon::new(icon).size(px(18.)).text_color(p.muted))
        .child(div().flex_1().min_w_0().truncate().child(name))
}

/// The words above a group in a list.
pub fn heading(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .truncate()
        .text_size(px(style(cx).label))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(palette(cx).muted)
        .child(label(text.into()))
}

pub fn count_badge(count: usize, cx: &App) -> Div {
    badge(if count > 99 { "99+".to_owned() } else { count.to_string() }, cx)
}

/// Says that something unread names us.
pub fn tag_badge(cx: &App) -> impl IntoElement + use<> {
    badge("@".to_owned(), cx).id("tagged").aria_label("You were tagged").test_support()
}

fn badge(words: String, cx: &App) -> Div {
    if is_skies(cx) {
        return crate::skies::badge(words, cx);
    }
    let p = palette(cx);
    div()
        .flex_none()
        .min_w(px(16.))
        .h(px(16.))
        .px(px(5.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(p.alarm)
        .text_color(rgb(0xFFFFFF))
        .text_size(px(11.))
        .line_height(px(16.))
        .font_weight(FontWeight::BOLD)
        .child(words)
}

/// The mark at the edge of a list that says something in it is open or unread.
fn mark(height: f32, room: f32, cx: &App) -> Div {
    div()
        .absolute()
        .left_0()
        .top(px((room - height) / 2.))
        .w(px(4.))
        .h(px(height))
        .rounded_r(px(4.))
        .bg(palette(cx).bright)
}

pub fn top_bar(app: &Earlybird, cx: &mut Context<Earlybird>) -> impl IntoElement + use<> {
    let p = palette(cx);
    let online = app.client.node().people().iter().filter(|k| app.client.is_online(k)).count();
    let status = match (app.reach, online) {
        (Reach::ThisComputer, n) => format!("Local test mode · {n} connected"),
        (Reach::Internet, 0) => "No one else is connected".to_owned(),
        (Reach::Internet, 1) => "1 person connected".to_owned(),
        (Reach::Internet, n) => format!("{n} people connected"),
    };
    TitleBar::new().bg(p.rail).child(
        div()
            .flex_1()
            .flex()
            .items_center()
            .gap_2()
            .text_size(px(12.))
            .child(app.crow(18., cx))
            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(p.secondary).child("Earlybird"))
            .child(div().ml_2().size(px(7.)).rounded_full().bg(if online > 0 { p.online } else { p.muted }))
            .child(div().text_color(p.muted).child(status))
            .child(div().flex_1())
            .children(app.may_have_aside().then(|| private(app, cx))),
    )
}

/// What has private messages come at the edge below it.
fn private(app: &Earlybird, cx: &mut Context<Earlybird>) -> impl IntoElement + use<> {
    let p = palette(cx);
    let (tip, shown) = (aside::tip(app, cx), app.aside_shown());
    let new = if shown { 0 } else { aside::unread(&app.client.node()) };
    div()
        .id("private")
        .aria_label(tip.clone())
        .test_support()
        // Not the bar, by which the window is moved.
        .occlude()
        .flex_none()
        .mr_2()
        .h(px(26.))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded(px(9.))
        .cursor_pointer()
        .reachable(cx)
        .text_color(if shown || new > 0 { p.bright } else { p.secondary })
        .font_weight(FontWeight::SEMIBOLD)
        .when(shown, |this| this.bg(p.active))
        .hover(|s| s.bg(p.hover).text_color(p.bright))
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .child(Icon::new(IconName::MessageCircle).size(px(15.)))
        .child("Private")
        .when(new > 0, |this| this.child(count_badge(new, cx)))
        .on_click(cx.listener(|app, _, window, cx| app.toggle_aside(window, cx)))
}

/// One place to go in the rail. `inside` is what it looks like.
fn tile(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    active: bool,
    new: usize,
    inside: Div,
    cx: &App,
) -> Stateful<Div> {
    let p = palette(cx);
    let name = name.into();
    let height = if active {
        40.
    } else if new > 0 {
        8.
    } else {
        0.
    };
    let mark = mark(height, TILE, cx)
        .when(!active, |this| this.group_hover("tile", |s| s.h(px(20.)).top(px((TILE - 20.) / 2.))));
    div()
        .id(id)
        .group("tile")
        .relative()
        .flex_none()
        .w_full()
        .h(px(TILE))
        .flex()
        .justify_center()
        .cursor_pointer()
        .reachable(cx)
        .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
        .child(mark)
        .child(
            inside
                .relative()
                .size(px(TILE))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(if active { 16. } else { 24. }))
                .group_hover("tile", |s| s.rounded(px(16.)))
                .when(new > 0, |this| {
                    this.child(
                        div()
                            .absolute()
                            .bottom(px(-5.))
                            .right(px(-5.))
                            .p(px(3.))
                            .rounded_full()
                            .bg(p.rail)
                            .child(count_badge(new, cx)),
                    )
                }),
        )
}

pub fn rail(app: &Earlybird, cx: &mut Context<Earlybird>) -> impl IntoElement + use<> {
    let p = palette(cx);
    let open = app.beside();
    let (mine, servers, waiting, at_home) = {
        let node = app.client.node();
        let mine = node.my_servers();
        let servers: Vec<(ServerId, String, usize)> = mine
            .iter()
            .filter_map(|id| {
                let state = node.server(id)?;
                let new = channels::news(&node, state) + talks::unread_beside(&node, id);
                Some((*id, state.name.clone(), new))
            })
            .collect();
        let waiting: Vec<ServerId> =
            node.pending_invites().iter().map(|i| i.server).filter(|s| !mine.contains(s)).collect();
        (mine, servers, waiting, talks::unread_at_home(&node) + friends::waiting(&node))
    };

    let mut list = div().id("servers").flex_1().min_h_0().w_full().overflow_y_scroll().flex().flex_col().gap_2().pb_2();
    for (index, (id, name, new)) in servers.iter().enumerate() {
        let id = *id;
        let hue = colour_among(&id, &mine);
        let inside = div()
            .bg(hue)
            .text_color(rgb(0xFFFFFF))
            .text_size(px(17.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(initials(name));
        let tile = tile(("server", index), name.clone(), open == Some(id), *new, inside, cx)
            .aria_label(format!("Server {name}"))
            .test_support()
            .on_click(cx.listener(move |app, _, window, cx| app.select_server(id, window, cx)));
        list = list.child(menus::on_server(movable(tile, id, name, Dragged::Colour(hue), cx), id, cx));
    }
    for (index, id) in waiting.into_iter().enumerate() {
        let inside = div().bg(p.bg).child(Icon::new(IconName::Hourglass).size_5().text_color(p.muted));
        list = list.child(
            tile(("waiting", index), "Joining…", app.server == Some(id), 0, inside, cx)
                .aria_label("Joining…")
                .test_support()
                .on_click(cx.listener(move |app, _, window, cx| app.select_server(id, window, cx))),
        );
    }
    let plus = div()
        .bg(p.bg)
        .text_color(p.online)
        .group_hover("tile", |s| s.bg(p.online).text_color(p.rail))
        .child(Icon::new(IconName::Plus).size_6());
    list = list.child(
        tile("add", "Create or join", false, 0, plus, cx)
            .aria_label("Create or join")
            .test_support()
            .on_click(cx.listener(|_, _, window, cx| dialogs::add(window, cx))),
    );

    let home = app.crow(TILE, cx);
    let home = tile("home", "Home", open.is_none(), at_home, home, cx)
        .aria_label("Home")
        .test_support()
        .on_click(cx.listener(|app, _, window, cx| app.go_home(window, cx)));
    div()
        .w(px(RAIL))
        .h_full()
        .flex()
        .flex_col()
        .items_center()
        .gap_2()
        .pt_1()
        .bg(p.rail)
        .child(menus::on_home(home, cx))
        .child(div().flex_none().w(px(32.)).h(px(2.)).rounded_full().bg(p.border))
        .child(list)
}

/// A column on the left: a header, what is listed, and our own corner at the bottom.
pub fn column(
    app: &Earlybird,
    header: impl IntoElement,
    list: impl IntoElement,
    cx: &mut Context<Earlybird>,
) -> AnyElement {
    let p = palette(cx);
    let call = voice::panel(app, cx);
    let corner = corner(app, cx);
    div()
        .size_full()
        .flex()
        .flex_col()
        .bg(p.sidebar)
        .child(header)
        .child(list)
        .child(
            div().flex_none().m_2().mt_0().rounded(px(14.)).bg(p.panel).flex().flex_col().children(call).child(corner),
        )
        .into_any_element()
}

/// The way back, and every page there is beside the one that is open.
pub fn pages(app: &Earlybird, cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    let Some((back, lines)) = pages::list(app) else { return div().into_any_element() };
    let label = format!("Back to {back}");
    let back = Button::new("back-to")
        .ghost()
        .w_full()
        .px_2()
        .accessibility_label(label.clone())
        .child(Icon::new(IconName::ArrowLeft).small().text_color(p.secondary))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.bright)
                .child(label),
        )
        .on_click(cx.listener(|app, _, window, cx| {
            app.close_page(window, cx);
        }));
    let header = div().h(px(HEADER)).flex_none().px_2().flex().items_center().border_b_1().border_color(p.shade);
    let ours = lines.first().is_some_and(|line| matches!(line.place, Place::App(_)));
    let rows = lines.into_iter().enumerate().map(|(n, line)| {
        let row = place(("page", n), line.icon, line.name.to_owned(), line.open, false, cx);
        row.aria_label(line.name)
            .test_support()
            .children(line.unsaved.then(|| pages::unsaved_mark(cx)))
            .on_click(cx.listener(move |app, _, window, cx| app.open_page(line.place, window, cx)))
    });
    let list = div().id("pages").flex_1().min_h_0().overflow_y_scroll().px_2().pb_2().flex().flex_col().gap(px(2.));
    let heading = if ours { "SETTINGS" } else { "SERVER SETTINGS" };
    let list = list.child(group(heading, None, cx).pl_2()).children(rows);
    column(app, header.child(back), list, cx)
}

/// Our own face alone, for where there is no room for more.
pub fn own_face(app: &Earlybird, cx: &mut Context<Earlybird>) -> impl IntoElement + use<> {
    let me = Who::me(&app.client.node());
    let key = me.key;
    div()
        .id("me")
        .aria_label("Your profile")
        .test_support()
        .cursor_pointer()
        .reachable(cx)
        .on_click(cx.listener(move |app, _, window, cx| profile::show(app, key, app.server, window, cx)))
        .child(face_and_sign(app, &me, 40., false, palette(cx).rail, cx))
}

/// Who we are, our microphone, and the way to our profile and the settings.
fn corner(app: &Earlybird, cx: &mut Context<Earlybird>) -> impl IntoElement + use<> {
    let p = palette(cx);
    let me = Who::me(&app.client.node());
    let key = me.key;
    let doing = app.doing(&key).unwrap_or_else(|| "Online".into());
    let photo = face_and_sign(app, &me, 32., app.pointed == Some(Pointed::Me), p.panel, cx);
    div()
        .p(px(6.))
        .flex()
        .items_center()
        .child(
            div()
                .id("me")
                .aria_label("Your profile")
                .test_support()
                .flex_1()
                .min_w_0()
                .p(px(4.))
                .flex()
                .items_center()
                .gap_2()
                .rounded(px(6.))
                .cursor_pointer()
                .reachable(cx)
                .hover(|s| s.bg(p.hover))
                .on_hover(cx.listener(|app, over, _, cx| app.point(Pointed::Me, *over, cx)))
                .on_click(cx.listener(move |app, _, window, cx| profile::show(app, key, app.server, window, cx)))
                .child(photo)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(14.))
                                .line_height(px(18.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.bright)
                                .child(me.name),
                        )
                        .child(
                            div().truncate().text_size(px(12.)).line_height(px(15.)).text_color(p.muted).child(doing),
                        ),
                ),
        )
        .child(voice::microphone(app, cx))
        .child(voice::headphones(app, cx))
        .child(
            tool("settings", IconName::Settings, hint("Settings", Does::Settings, cx))
                .on_click(cx.listener(|app, _, window, cx| app.open_page(Place::App(Section::You), window, cx))),
        )
}

/// What we may do with a server.
#[derive(Clone, Copy)]
struct May {
    roles: bool,
    rules: bool,
    channels: bool,
    /// Its last owner stays.
    leave: bool,
    delete: bool,
}

/// What can be done with a server, behind a button.
fn server_menu(server: ServerId, new: bool, may: May, cx: &mut Context<Earlybird>) -> AnyElement {
    type Act = fn(&mut Earlybird, ServerId, &mut Window, &mut Context<Earlybird>);
    let app = cx.entity();
    let button = tool("server-menu", IconName::ChevronDown, "Server menu").small();
    let button = button.dropdown_menu(move |menu, _, _| {
        let item = |label: &'static str, icon: IconName, act: Act| {
            let app = app.clone();
            PopupMenuItem::new(label)
                .icon(menus::roomy(icon))
                .on_click(move |_, window, cx| app.update(cx, |app, cx| act(app, server, window, cx)))
        };
        let page = |label: &'static str, icon: IconName, page: Page| {
            let app = app.clone();
            PopupMenuItem::new(label).icon(menus::roomy(icon)).on_click(move |_, window, cx| {
                app.update(cx, |app, cx| app.open_page(Place::Server(server, page), window, cx));
            })
        };
        let read = item("Mark as read", IconName::CheckCheck, |app, server, window, cx| {
            app.read_server(server, window, cx);
        });
        let mut menu = menu
            .min_w(px(200.))
            .when(new, |menu| menu.item(read))
            .item(item("Invite people", IconName::UserPlus, dialogs::invite))
            .item(item("Server settings", IconName::SlidersHorizontal, Earlybird::open_server_settings))
            .item(page("Events", IconName::Calendar, Page::Events))
            .item(page("Emoji, stickers and sounds", IconName::FaceSlightlySmiling, Page::Extras))
            .item(page("About and rules", IconName::BookOpen, Page::About));
        if may.channels {
            menu = menu
                .item(item("Add a channel", IconName::Hash, |app, _, window, cx| {
                    channels::create(app, false, window, cx)
                }))
                .item(item("Add a voice channel", IconName::Volume2, |app, _, window, cx| {
                    channels::create(app, true, window, cx);
                }));
        }
        if may.roles {
            menu = menu.item(page("Roles", IconName::Crown, Page::Roles));
        }
        if may.rules {
            menu = menu.item(page("Message filter", IconName::ShieldCheck, Page::Filter));
        }
        menu = menu.item(item("Save to a file", IconName::Archive, about::save));
        if may.leave || may.delete {
            menu = menu.separator();
        }
        if may.leave {
            let leave: Act = |_, server, window, cx| confirm_leaving(server, window, cx);
            menu = menu.item(item("Leave server", IconName::LogOut, leave).danger());
        }
        if may.delete {
            let delete: Act = |app, server, window, cx| confirm_deleting(app, server, window, cx);
            menu = menu.item(item("Delete server", IconName::Trash, delete).danger());
        }
        menu
    });
    button.into_any_element()
}

/// How much is left to see of what is muted.
pub const QUIET: f32 = 0.55;

/// The words above some channels, with a way for admins to add another.
pub fn group(text: &'static str, add: Option<Button>, cx: &App) -> Div {
    div().h(px(28.)).pl_4().pr_2().mt_3().flex().items_center().child(heading(text, cx)).children(add)
}

/// A channel to write in, as listed.
struct Line {
    /// Where it is: the server, or a private channel itself.
    server: ServerId,
    id: EventId,
    icon: IconName,
    name: String,
    new: usize,
    tagged: bool,
    quiet: bool,
    thread: bool,
}

fn channel_row(app: &Earlybird, index: usize, line: Line, cx: &mut Context<Earlybird>) -> Div {
    let Line { server, id, icon, name, new, tagged, quiet, thread } = line;
    let open = app.reading() == Some(id);
    let label = format!("{} {name}", if thread { "Thread" } else { "Channel" });
    let row = div().relative().px_2().when(thread, |this| this.pl_6());
    let line = place(("channel", index), icon, name, open, new > 0, cx)
        .aria_label(label)
        .test_support()
        .on_click(cx.listener(move |app, event: &ClickEvent, window, cx| {
            // A group or private channel shown here may be what is open.
            app.go_or_beside(server, id, event, window, cx);
        }))
        .when(quiet && !open, |this| this.opacity(QUIET).hover(|s| s.opacity(1.)))
        .when(tagged, |this| this.child(tag_badge(cx)))
        .when(new > 0, |this| this.child(count_badge(new, cx)));
    row.child(menus::on_channel(line, server, id, cx))
}

/// What is on a server, for below its name in the list: the menu for beside the name, and the channels.
pub fn inside(app: &Earlybird, server: ServerId, cx: &mut Context<Earlybird>) -> Option<(AnyElement, Div)> {
    let in_use = channels::rooms_in_use(app, server);
    let (leave, delete) = (may_leave(app, &server), may_delete(app, &server));
    let new = reading::anything_on(app, &server);
    let node = app.client.node();
    let me = node.me();
    let state = node.server(&server).filter(|s| s.members.contains_key(&me))?;
    let may = May {
        roles: roles::may(&node, app.sight, &server, Power::Roles),
        rules: roles::may(&node, app.sight, &server, Power::Rules),
        channels: roles::may(&node, app.sight, &server, Power::Channels),
        leave,
        delete,
    };
    let public = channels::listed(&node, state, app.channel).into_iter().map(|c| Line {
        server,
        id: c.id,
        icon: channels::icon_of(c),
        name: c.name.clone(),
        new: hush::news(&node, &server, &c.id),
        tagged: tagged(&node, &server, &c.id),
        quiet: hush::is_quiet(&node, &server, &c.id),
        thread: c.from.is_some(),
    });
    let private = talks::channels_beside(&node, &server, app.sight).into_iter().map(|id| Line {
        server: id,
        id,
        icon: IconName::Lock,
        name: talks::title(&node, &id),
        new: hush::news(&node, &id, &id),
        tagged: tagged(&node, &id, &id),
        quiet: hush::is_quiet(&node, &id, &id),
        thread: false,
    });
    let rows: Vec<Line> = public.chain(private).collect();
    let rooms: Vec<_> =
        channels::rooms(state, |room| in_use.contains(room)).into_iter().map(|c| (c.id, c.name.clone())).collect();
    drop(node);

    let p = palette(cx);
    // Shown once there is something: until then it is in the menu.
    let ahead = events::ahead(app, &server);
    let events = (ahead > 0).then(|| {
        div().px_2().child(
            place("events", IconName::Calendar, "Events".into(), false, false, cx)
                .aria_label("Events")
                .test_support()
                .on_click(cx.listener(move |app, _, window, cx| {
                    app.open_page(Place::Server(server, Page::Events), window, cx);
                }))
                .child(div().text_size(px(12.)).text_color(p.muted).child(ahead.to_string())),
        )
    });
    let mut list =
        div().flex().flex_col().gap(px(2.)).pt(px(2.)).children(roles::sight_banner(app, server, cx)).children(events);
    for (index, line) in rows.into_iter().enumerate() {
        list = list.child(channel_row(app, index, line, cx));
    }
    list = list.children(voice::channel_rows(app, server, rooms, cx)).children(talks::list(app, Some(server), cx));
    if may.channels {
        let channel = place("new-channel", IconName::Plus, "Add a channel".into(), false, false, cx)
            .flex_1()
            .aria_label("Add a channel")
            .test_support()
            .on_click(cx.listener(|app, _, window, cx| channels::create(app, false, window, cx)));
        let room = tool("new-voice-channel", IconName::Volume2, "Add a voice channel")
            .small()
            .text_color(p.muted)
            .on_click(cx.listener(|app, _, window, cx| channels::create(app, true, window, cx)));
        list = list.child(div().px_2().flex().items_center().child(channel).child(room));
    }
    Some((server_menu(server, new, may, cx), list))
}
