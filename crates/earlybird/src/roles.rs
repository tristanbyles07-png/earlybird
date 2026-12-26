//! Roles: names in their colours, the page where admins look after roles, giving them to people, and seeing a server as
//! someone with a role does.

use earlybird_core::{EventId, Key, Node, Power, Rank, Role, RoleInfo, ServerId, now_ms};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable, Icon, Selectable, Sizable, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::design::{corner, letters, style};
use crate::dialogs;
use crate::ease::Reachable;
use crate::format::moment;
use crate::model::Who;
use crate::pages::{self, Draft, Inside, Page, Place, boxed, foot, head, note, part, warning};
use crate::profile::small_heading;
use crate::skies::side;
use crate::theme::palette;

/// One colour, or two that fade into each other.
pub type Tint = (u32, Option<u32>);

/// Looking at a server the way someone with only this role does.
pub type Sight = Option<(ServerId, EventId)>;

const COLOURS: [u32; 12] = [
    0xF0B132, 0xE67E22, 0xE74C3C, 0xE91E63, 0xB86BFF, 0x7289FF, 0x3498DB, 0x1ABC9C, 0x2ECC71, 0x95C93D, 0x95A5A6,
    0xC08457,
];

const POWERS: [(Power, &str, &str); 7] = [
    (Power::Channels, "Look after channels", "Add, rename and remove them. Private ones too, if they are in them."),
    (Power::Messages, "Delete messages", "What other people wrote."),
    (Power::People, "Remove people", "Kick, ban and unban members who have no say themselves."),
    (Power::Extras, "Look after emoji, stickers and sounds", "Add and remove them."),
    (Power::Events, "Look after events", "Change and call off what others planned."),
    (Power::Rules, "Change the server's rules", "Its name and view, what it is about, its rules and what it refuses."),
    (
        Power::Roles,
        "Look after roles",
        "Add, change and give them, if they allow no more than their own do. That can let people into private channels.",
    ),
];

const MINUTE: u64 = 60 * 1000;
const HOLDS: [(Option<u64>, &str); 5] = [
    (None, "For good"),
    (Some(60 * MINUTE), "1 hour"),
    (Some(24 * 60 * MINUTE), "1 day"),
    (Some(7 * 24 * 60 * MINUTE), "1 week"),
    (Some(30 * 24 * 60 * MINUTE), "30 days"),
];

/// The colour someone's name has on a server: that of the first of their roles that has one.
pub fn tint_of(state: &earlybird_core::ServerState, who: &Key) -> Option<Tint> {
    if state.roles.is_empty() {
        return None;
    }
    let mut roles = state.roles_of(who, now_ms()).map(|role| &role.info);
    roles.find(|info| info.colour != 0).map(|info| (info.colour, info.second))
}

/// Whether we may do something on a server, as far as the screen is concerned.
pub fn may(node: &Node, sight: Sight, server: &ServerId, power: Power) -> bool {
    let Some(state) = node.server(server) else { return false };
    match sight.filter(|(place, _)| place == server) {
        Some((_, role)) => state.role(&role).is_some_and(|role| role.info.allows(power)),
        None => state.may(&node.me(), power, now_ms()),
    }
}

/// Our rank on a server, as far as the screen is concerned.
pub fn my_rank(node: &Node, sight: Sight, server: &ServerId) -> Option<Rank> {
    let rank = node.server(server)?.rank_of(&node.me())?;
    Some(if sight.is_some_and(|(place, _)| place == *server) { Rank::Member } else { rank })
}

/// Whether we may make, change or give a role like this one, as far as the screen is concerned.
pub fn may_handle(node: &Node, sight: Sight, server: &ServerId, role: &RoleInfo) -> bool {
    let ours = node.server(server).is_some_and(|state| state.may_handle(&node.me(), role, now_ms()));
    ours && may(node, sight, server, Power::Roles)
}

/// A colour as it is shown: never so close to what is behind it that it cannot be read.
pub fn readable(colour: u32, cx: &App) -> Hsla {
    let mut shown: Hsla = rgb(colour).into();
    let dark = palette(cx).bg.l < 0.5;
    shown.l = if dark { shown.l.max(0.6) } else { shown.l.min(0.42) };
    shown
}

fn between(from: Hsla, to: Hsla, part: f32) -> Hsla {
    let (from, to) = (Rgba::from(from), Rgba::from(to));
    let mix = |a: f32, b: f32| a + (b - a) * part;
    Rgba { r: mix(from.r, to.r), g: mix(from.g, to.g), b: mix(from.b, to.b), a: 1. }.into()
}

/// A name, in the colours of its owner's role.
pub fn tinted(name: &SharedString, tint: Option<Tint>, cx: &App) -> AnyElement {
    let Some((first, second)) = tint else { return name.clone().into_any_element() };
    let first = readable(first, cx);
    let Some(second) = second else { return div().truncate().text_color(first).child(name.clone()).into_any_element() };
    let second = readable(second, cx);
    let last = name.chars().count().saturating_sub(1).max(1) as f32;
    let letters: Vec<_> = name
        .char_indices()
        .enumerate()
        .map(|(n, (at, letter))| {
            let style =
                HighlightStyle { color: Some(between(first, second, n as f32 / last)), ..HighlightStyle::default() };
            (at..at + letter.len_utf8(), style)
        })
        .collect();
    div().truncate().child(StyledText::new(name.clone()).with_highlights(letters)).into_any_element()
}

/// Something in the colours of a role.
pub fn painted(what: Div, tint: Tint, cx: &App) -> Div {
    match tint {
        (0, _) => what.bg(palette(cx).muted),
        (first, None) => what.bg(readable(first, cx)),
        (first, Some(second)) => what.bg(linear_gradient(
            90.,
            linear_color_stop(readable(first, cx), 0.),
            linear_color_stop(readable(second, cx), 1.),
        )),
    }
}

pub fn dot(tint: Tint, size: f32, cx: &App) -> Div {
    painted(div().flex_none().size(px(size)).rounded_full(), tint, cx)
}

/// A small label with a role's name, for a profile.
pub fn chip(n: usize, role: &Role, who: &Key, cx: &App) -> AnyElement {
    let p = palette(cx);
    let until = role.given.get(who).copied().flatten();
    let label = until.map_or(role.info.name.clone(), |until| format!("{} until {}", role.info.name, moment(until)));
    div()
        .id(("held", n))
        .aria_label(format!("Role {label}"))
        .test_support()
        .h(px(24.))
        .px_2()
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded(corner(6., cx))
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .text_size(letters(12., cx))
        .text_color(p.text)
        .child(dot((role.info.colour, role.info.second), 12., cx))
        .child(label)
        .into_any_element()
}

/// Said above the channels while we look at the server as a role.
pub fn sight_banner(app: &Earlybird, server: ServerId, cx: &mut Context<Earlybird>) -> Option<AnyElement> {
    let p = palette(cx);
    let (_, role) = app.sight.filter(|(place, _)| *place == server)?;
    let name = app.client.node().server(&server)?.role(&role)?.info.name.clone();
    let stop = Button::new("stop-seeing").xsmall().label("Stop").on_click(cx.listener(|app, _, window, cx| {
        app.see_as(None, window, cx);
    }));
    Some(
        div()
            .id("sight")
            .aria_label(format!("Seen as {name}"))
            .test_support()
            .m_2()
            .mb_0()
            .px_2()
            .py(px(6.))
            .flex()
            .items_center()
            .gap_2()
            .rounded(corner(6., cx))
            .bg(p.accent.opacity(0.25))
            .text_size(letters(12., cx))
            .text_color(p.bright)
            .child(Icon::new(IconName::Eye).size(px(14.)))
            .child(div().flex_1().min_w_0().truncate().child(format!("Seen as {name}")))
            .child(stop)
            .into_any_element(),
    )
}

impl Earlybird {
    /// Shows a server the way someone with only this role sees it, or as ourselves again.
    pub fn see_as(&mut self, sight: Sight, window: &mut Window, cx: &mut Context<Self>) {
        self.sight = sight;
        if let Some((server, _)) = sight {
            self.select_server(server, window, cx);
        }
        self.refresh(window, cx);
    }
}

/// How wide the page gets.
const WIDE: f32 = 1080.;

/// Adding a role, or changing one.
struct Editing {
    /// Nothing: a new one.
    id: Option<EventId>,
    /// How everybody has it, and how it is on the page, besides what stands in the boxes.
    kept: RoleInfo,
    info: RoleInfo,
    name: Entity<InputState>,
    colours: [Entity<InputState>; 2],
    _typing: Vec<Subscription>,
}

impl Editing {
    /// How it is on the page. Nothing if a colour is not one.
    fn written(&self, cx: &App) -> Option<RoleInfo> {
        let [first, second] = self.colours.each_ref().map(|input| read_colour(&input.read(cx).value()));
        let (first, second) = (first?, second?);
        let name = self.name.read(cx).value().trim().to_owned();
        let second = Some(second).filter(|second| *second != 0 && first != 0);
        let mut info = self.info.clone();
        (info.name, info.colour, info.second) = (name, first, second);
        Some(info)
    }
}

/// The page with all roles, and the one that is picked.
struct Roles {
    app: Entity<Earlybird>,
    server: ServerId,
    /// Whose roles were open when a new one was asked for. They are shown again afterwards.
    whose: Option<Key>,
    editing: Option<Editing>,
    /// How long somebody has a role that is given now.
    holds: Option<u64>,
    problem: Option<SharedString>,
    draft: Draft,
    _changes: Subscription,
}

/// The page itself. With `whose`, it starts with a new role for them.
pub fn page(
    app: &Earlybird,
    server: ServerId,
    whose: Option<Key>,
    window: &mut Window,
    cx: &mut Context<Earlybird>,
) -> Inside {
    let all = app.client.node().server(&server).map_or_else(Vec::new, |state| state.roles.clone());
    let (app, draft) = (cx.entity(), Draft::default());
    let kept = draft.clone();
    let roles = cx.new(|cx| {
        let changes = cx.observe_in(&app, window, |this: &mut Roles, _, window, cx| this.follow(window, cx));
        let mut roles =
            Roles { app, server, whose, editing: None, holds: None, problem: None, draft: kept, _changes: changes };
        match all.first() {
            _ if whose.is_some() => roles.add(&all, window, cx),
            Some(first) => roles.edit(first, false, window, cx),
            None => {}
        }
        roles
    });
    Inside::with_foot(roles, draft, |roles, cx| roles.buttons(cx).map(|buttons| foot(buttons, cx)), cx)
}

/// Adds a role while looking at someone's, and goes back to them.
fn add_for(app: &mut Earlybird, who: Key, server: ServerId, window: &mut Window, cx: &mut Context<Earlybird>) {
    let inside = move |app: &mut Earlybird, window: &mut Window, cx: &mut Context<Earlybird>| {
        page(app, server, Some(who), window, cx)
    };
    app.put_page(Place::Server(server, Page::Roles), inside, window, cx);
}

/// Reads a colour such as #F0B132. Nothing stands for none.
fn read_colour(text: &str) -> Option<u32> {
    let text = text.trim().trim_start_matches('#');
    match text.len() {
        0 => Some(0),
        6 => u32::from_str_radix(text, 16).ok(),
        _ => None,
    }
}

fn write_colour(colour: u32) -> String {
    if colour == 0 { String::new() } else { format!("#{colour:06X}") }
}

/// One of a few lengths of time to give a role for.
fn hold(n: usize, label: &'static str, on: bool) -> Button {
    Button::new(("holds", n)).small().label(label).selected(on).when(on, |this| this.primary())
}

impl Roles {
    /// Shows a role.
    fn edit(&mut self, role: &Role, write: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.show(Some(role.id), role.info.clone(), write, window, cx);
    }

    /// Starts a new one, in a colour that none of the others has.
    fn add(&mut self, others: &[Role], window: &mut Window, cx: &mut Context<Self>) {
        let free = COLOURS.into_iter().find(|colour| others.iter().all(|role| role.info.colour != *colour));
        let mut info = RoleInfo::new("", free.unwrap_or(COLOURS[0]));
        // It stands on its own in the list of members, unless that is turned off.
        info.apart = true;
        self.show(None, info, true, window, cx);
    }

    /// `write`: the keyboard goes to its name.
    fn show(&mut self, id: Option<EventId>, info: RoleInfo, write: bool, window: &mut Window, cx: &mut Context<Self>) {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Night owls").default_value(info.name.clone()));
        let colours = [info.colour, info.second.unwrap_or(0)].map(|colour| {
            cx.new(|cx| InputState::new(window, cx).placeholder("None").default_value(write_colour(colour)))
        });
        // The list follows what is typed.
        let redraw = |this: &mut Self,
                      _: &Entity<InputState>,
                      event: &InputEvent,
                      window: &mut Window,
                      cx: &mut Context<Self>| {
            match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => this.save(window, cx),
                _ => {}
            }
        };
        let typing = [&name, &colours[0], &colours[1]].map(|input| cx.subscribe_in(input, window, redraw)).into();
        if write {
            dialogs::focus_later(&name, window, cx);
        }
        self.editing = Some(Editing { id, kept: info.clone(), info, name, colours, _typing: typing });
        self.problem = None;
        self.draft.start_over();
        cx.notify();
    }

    fn all(&self, cx: &App) -> Vec<Role> {
        let node = self.app.read(cx).client.node();
        node.server(&self.server).map_or_else(Vec::new, |state| state.roles.clone())
    }

    /// Someone may have changed or removed the role that is picked. What we have not saved yet stays.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let roles = self.all(cx);
        let unchanged = self.editing.as_ref().is_none_or(|e| e.written(cx).as_ref() == Some(&e.kept));
        match &mut self.editing {
            None if !roles.is_empty() => self.edit(&roles[0], false, window, cx),
            Some(Editing { id: Some(id), kept, .. }) => match roles.iter().find(|role| role.id == *id) {
                Some(role) if role.info == *kept => {}
                Some(role) if unchanged => self.edit(role, false, window, cx),
                Some(role) => *kept = role.info.clone(),
                None => {
                    self.editing = None;
                    if let Some(first) = roles.first() {
                        self.edit(first, false, window, cx);
                    }
                }
            },
            _ => {}
        }
    }

    fn act(
        &mut self,
        change: impl FnOnce(&mut Node, ServerId) -> anyhow::Result<earlybird_core::SignedEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let server = self.server;
        let result = self.app.update(cx, |app, cx| {
            let result = app.client.act(server, |node| change(node, server));
            app.refresh(window, cx);
            result
        });
        self.problem = result.as_ref().err().map(|error| format!("That did not work: {error:#}.").into());
        cx.notify();
        result.is_ok()
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editing) = &self.editing else { return };
        let id = editing.id;
        let Some(info) = editing.written(cx) else {
            self.problem = Some("Write a colour like #F0B132.".into());
            return cx.notify();
        };
        if id.is_some() && info == editing.kept {
            return;
        }
        let (mut now, to) = (id, info.clone());
        let set =
            |node: &mut Node, server| node.set_role(server, id, to).inspect(|event| now = id.or(Some(event.id())));
        if !self.act(set, window, cx) {
            return;
        }
        if let Some(editing) = &mut self.editing {
            (editing.id, editing.kept) = (now, info);
        }
        self.draft.saved();
        if self.whose.is_some() {
            self.leave(window, cx);
        }
    }

    /// Goes back to where a new role was asked for.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        self.draft.start_over();
        if let Some(who) = self.whose.take() {
            let server = self.server;
            self.app.update(cx, |app, cx| {
                app.close_page(window, cx);
                give(server, who, window, cx);
            });
        } else {
            self.editing = None;
            self.follow(window, cx);
        }
    }

    /// Moves a role above the one before it.
    fn raise(&mut self, id: EventId, window: &mut Window, cx: &mut Context<Self>) {
        let mut order: Vec<EventId> = self.all(cx).iter().map(|role| role.id).collect();
        let Some(at) = order.iter().position(|one| *one == id).filter(|at| *at > 0) else { return };
        order.swap(at, at - 1);
        self.act(|node, server| node.order_roles(server, order), window, cx);
    }

    /// One role in the list at the left.
    fn row(
        &self,
        n: usize,
        info: &RoleInfo,
        people: Option<usize>,
        open: bool,
        cx: &App,
    ) -> impl StatefulInteractiveElement + ParentElement + IntoElement + use<> {
        let p = palette(cx);
        let tint = (info.colour, info.second);
        let name: SharedString = if info.name.is_empty() { "New role".into() } else { info.name.clone().into() };
        let people = match people {
            None => "Not saved yet".to_owned(),
            Some(1) => "1 person".to_owned(),
            Some(people) => format!("{people} people"),
        };
        let words = div()
            .flex_1()
            .min_w_0()
            .child(div().font_weight(FontWeight::BOLD).text_color(p.bright).child(tinted(
                &name,
                Some(tint).filter(|tint| tint.0 != 0),
                cx,
            )))
            .child(note(people, cx));
        div()
            .id(("role", n))
            .aria_label(format!("Role {name}"))
            .test_support()
            .h(px(56.))
            .pl(px(14.))
            .pr_1()
            .flex()
            .items_center()
            .gap_3()
            .rounded(px(style(cx).corner + 2.))
            .cursor_pointer()
            .reachable(cx)
            .when(open, |this| this.bg(p.active))
            .when(!open, |this| this.hover(|s| s.bg(p.hover)))
            .child(dot(tint, 26., cx))
            .child(words)
    }

    fn list(&self, may: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let now = now_ms();
        let open = self.editing.as_ref().map(|editing| (editing.id, editing.written(cx)));
        let mut rows = Vec::new();
        for (n, role) in self.all(cx).into_iter().enumerate() {
            let people = role.given.keys().filter(|who| role.is_held_by(who, now)).count();
            let here = open.as_ref().filter(|(id, _)| *id == Some(role.id));
            // As it is being written.
            let info = here.and_then(|(_, written)| written.clone()).unwrap_or_else(|| role.info.clone());
            let id = role.id;
            let raise = (may && n > 0).then(|| {
                let label = format!("Move {} up", role.info.name);
                let raise = Button::new(("raise", n)).small().ghost().icon(Icon::new(IconName::ArrowUp));
                raise.tooltip("Move up").accessibility_label(label).on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.raise(id, window, cx);
                }))
            });
            let row = self.row(n, &info, Some(people), here.is_some(), cx).children(raise);
            let row = row.on_click(cx.listener(move |this, _, window, cx| this.edit(&role, may, window, cx)));
            rows.push(row.into_any_element());
        }
        if let Some((None, written)) = &open {
            let info = written.clone().unwrap_or_else(|| RoleInfo::new("", 0));
            rows.push(self.row(rows.len(), &info, None, true, cx).into_any_element());
        }
        rows
    }

    /// Colours to pick from, for the first colour or the one it fades into.
    fn swatches(&self, which: usize, input: &Entity<InputState>, cx: &mut Context<Self>) -> Div {
        let p = palette(cx);
        let now = read_colour(&input.read(cx).value());
        let swatches = COLOURS.into_iter().enumerate().map(|(n, colour)| {
            let input = input.clone();
            div()
                .id(("swatch", which * COLOURS.len() + n))
                .aria_label(format!("{} #{colour:06X}", if which == 0 { "Colour" } else { "Fades into" }))
                .test_support()
                .size(px(34.))
                .p(px(2.))
                .rounded_full()
                .cursor_pointer()
                .reachable(cx)
                .border_2()
                .border_color(if now == Some(colour) { p.bright } else { transparent_black() })
                .hover(|s| s.opacity(0.8))
                .child(div().size_full().rounded_full().bg(rgb(colour)))
                .on_click(cx.listener(move |_, _, window, cx| {
                    // Once more takes it away.
                    let text = if now == Some(colour) { String::new() } else { write_colour(colour) };
                    input.update(cx, |input, cx| input.set_value(text, window, cx));
                    cx.notify();
                }))
        });
        div().w(px(6. * 34. + 5. * 6.)).flex().flex_wrap().gap(px(6.)).children(swatches)
    }

    /// Everybody, to give the role to or take it from.
    fn holders(&self, role: EventId, name: &str, ours: bool, cx: &mut Context<Self>) -> Div {
        let p = palette(cx);
        let (server, now) = (self.server, now_ms());
        let faces: Vec<_> = self.app.update(cx, |app, cx| {
            let people: Vec<_> = {
                let node = app.client.node();
                let held = |s: &earlybird_core::ServerState, who: &Key| {
                    s.role(&role).filter(|role| role.is_held_by(who, now)).and_then(|role| role.given.get(who).copied())
                };
                let people = |s: &earlybird_core::ServerState| {
                    s.members.keys().map(|who| (Who::on(s, who), held(s, who))).collect::<Vec<_>>()
                };
                node.server(&server).map_or_else(Vec::new, people)
            };
            people.into_iter().map(|(who, held)| (side::person(app, &who, 38., cx), who, held)).collect()
        });
        let faces = faces.into_iter().enumerate().filter(|(_, (.., held))| ours || held.is_some());
        let faces: Vec<_> = faces
            .map(|(n, (face, who, held))| {
                let (key, on) = (who.key, held.is_some());
                let until = held.flatten().map(|until| format!(" until {}", moment(until))).unwrap_or_default();
                let tip = SharedString::from(format!("{}{until}", who.name));
                let label =
                    if on { format!("Take {name} from {}", who.name) } else { format!("Give {} {name}", who.name) };
                let mark = div().absolute().right_0().bottom_0().size(px(18.)).rounded_full().bg(p.accent);
                let mark = mark.flex().items_center().justify_center();
                let mark = mark.child(Icon::new(IconName::Check).size(px(13.)).text_color(p.on_accent));
                div()
                    .id(("holder", n))
                    .aria_label(label)
                    .test_support()
                    .relative()
                    .p(px(3.))
                    .rounded_full()
                    .when(!on, |this| this.opacity(0.45))
                    .when(ours, |this| this.cursor_pointer().reachable(cx).hover(|s| s.opacity(1.).bg(p.hover)))
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    .child(face)
                    .when(on, |this| this.child(mark))
                    .when(ours, |this| {
                        this.on_click(cx.listener(move |this, _, window, cx| {
                            let until = this.holds.map(|hold| now_ms() + hold);
                            let give = move |node: &mut Node, server| match on {
                                true => node.take_role(server, role, key),
                                false => node.give_role(server, role, key, until),
                            };
                            this.act(give, window, cx);
                        }))
                    })
            })
            .collect();
        let none = faces.is_empty().then(|| note("Nobody yet.", cx));
        let holds = ours.then(|| {
            let holds = HOLDS.into_iter().enumerate().map(|(n, (length, label))| {
                hold(n, label, self.holds == length).on_click(cx.listener(move |this, _, _, cx| {
                    this.holds = length;
                    cx.notify();
                }))
            });
            part("GIVEN FROM NOW ON", cx).mt_2().child(div().flex().flex_wrap().gap(px(6.)).children(holds))
        });
        let heading = if ours { "WHO HAS IT, CLICK TO GIVE OR TAKE" } else { "WHO HAS IT" };
        part(heading, cx)
            .children(none)
            .child(div().ml(px(-3.)).flex().flex_wrap().gap(px(4.)).children(faces))
            .children(holds)
    }

    fn form(&self, editing: &Editing, narrow: bool, cx: &mut Context<Self>) -> Div {
        let (ours, may) = {
            let app = self.app.read(cx);
            let node = app.client.node();
            let ours = editing.id.is_none() || may_handle(&node, app.sight, &self.server, &editing.kept);
            (ours, POWERS.map(|(power, ..)| may(&node, app.sight, &self.server, power)))
        };
        let choice = |label: &'static str, about: &'static str, on: bool, cx: &App| {
            let words = div()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(FontWeight::MEDIUM).text_color(palette(cx).bright).child(label))
                .child(note(about, cx));
            let switch = Switch::new(label).checked(on).accessibility_label(label);
            (div().flex().items_center().gap_4().child(words), switch)
        };
        let all = POWERS.iter().zip(may).all(|((power, ..), may)| !may || editing.info.allows(*power));
        let all = all && may.contains(&true);
        let (every, switch) = choice("All of it", "Everything below, as for an admin.", all, cx);
        let every = every.child(switch.disabled(!ours).on_click(cx.listener(move |this, on: &bool, _, cx| {
            if let Some(editing) = &mut this.editing {
                let may = POWERS.iter().zip(may).filter(|(_, may)| *may);
                may.for_each(|((power, ..), _)| editing.info.allow(*power, *on));
            }
            cx.notify();
        })));
        let powers: Vec<_> = POWERS
            .into_iter()
            .zip(may)
            .map(|((power, label, about), may)| {
                let (row, switch) = choice(label, about, editing.info.allows(power), cx);
                row.child(switch.disabled(!may || !ours).on_click(cx.listener(move |this, on: &bool, _, cx| {
                    if let Some(editing) = &mut this.editing {
                        editing.info.allow(power, *on);
                    }
                    cx.notify();
                })))
            })
            .collect();
        let about = "Under their own heading in the list of members.";
        let (apart, switch) = choice("List them apart", about, editing.info.apart, cx);
        let apart = apart.child(switch.disabled(!ours).on_click(cx.listener(|this, on: &bool, _, cx| {
            if let Some(editing) = &mut this.editing {
                editing.info.apart = *on;
            }
            cx.notify();
        })));
        let colours: Vec<_> = ["COLOUR", "FADES INTO"]
            .into_iter()
            .enumerate()
            .map(|(which, heading)| {
                let input = &editing.colours[which];
                let swatches = ours.then(|| self.swatches(which, input, cx));
                part(heading, cx).children(swatches).child(Input::new(input).disabled(!ours))
            })
            .collect();
        let holders = match editing.id {
            Some(id) => self.holders(id, &editing.kept.name, ours, cx),
            None => part("WHO HAS IT", cx).child(note("Save it first. Then you can give it here.", cx)),
        };
        let look = div()
            .flex()
            .flex_col()
            .gap_4()
            .when(!narrow, |this| this.flex_none().w(px(270.)))
            .child(part("NAME", cx).child(Input::new(&editing.name).disabled(!ours)))
            .children(colours)
            .child(holders);
        let powers = part("THEY MAY", cx).gap_3().child(every).children(powers);
        let rest = div().flex_1().min_w(px(250.)).flex().flex_col().gap(px(20.)).child(apart).child(powers);
        div().flex().gap(px(28.)).when(narrow, |this| this.flex_col()).items_start().child(look).child(rest)
    }

    /// What can be done with the role that is picked.
    fn buttons(&self, cx: &mut Context<Self>) -> Option<Div> {
        let editing = self.editing.as_ref()?;
        let (server, id) = (self.server, editing.id);
        let (may, ours) = {
            let app = self.app.read(cx);
            let node = app.client.node();
            let may = may(&node, app.sight, &server, Power::Roles);
            (may, may && (id.is_none() || may_handle(&node, app.sight, &server, &editing.kept)))
        };
        if !may {
            return None;
        }
        let name = &editing.kept.name;
        let see = id.map(|id| {
            Button::new("see-as")
                .icon(Icon::new(IconName::Eye))
                .label("See the server as this role")
                .accessibility_label(format!("See as {name}"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.app.update(cx, |app, cx| app.see_as(Some((server, id)), window, cx));
                }))
        });
        let remove = id.filter(|_| ours).map(|id| {
            let remove = Button::new("remove-role").ghost().icon(Icon::new(IconName::Trash)).tooltip("Remove this role");
            remove.accessibility_label(format!("Remove {name}")).on_click(cx.listener(move |this, _, window, cx| {
                this.app.update(cx, |_, cx| {
                    dialogs::confirm(
                        "Remove this role?",
                        "Those who have it lose what it allows. Only admins can then see channels that were just for it.",
                        "Remove",
                        move |app, window, cx| {
                            let result = app.client.act(server, |node| node.remove_role(server, id));
                            app.report(result, window, cx);
                        },
                        window,
                        cx,
                    );
                });
            }))
        });
        let back = id.is_none().then(|| {
            let back = Button::new("back").ghost().label("Cancel");
            back.on_click(cx.listener(|this, _, window, cx| this.leave(window, cx)))
        });
        let changed = id.is_none() || editing.written(cx).as_ref() != Some(&editing.kept);
        let save = ours.then(|| {
            let save = self.draft.button("save-role", "Save role", changed);
            save.on_click(cx.listener(|this, _, window, cx| this.save(window, cx)))
        });
        // A new one that has no name yet is nothing to come back to.
        let named = id.is_some() || !editing.name.read(cx).value().trim().is_empty();
        self.draft.set_unsaved(ours && changed && named);
        Some(
            div()
                .max_w(px(WIDE))
                .flex()
                .items_center()
                .gap_2()
                .children(see)
                .child(div().flex_1().min_w_0().px_2().children(warning("role-problem", &self.problem, cx)))
                .children(remove)
                .children(back)
                .children(save),
        )
    }
}

impl Render for Roles {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (may, room) = {
            let app = self.app.read(cx);
            (may(&app.client.node(), app.sight, &self.server, Power::Roles), pages::room(app))
        };
        let rows = self.list(may, cx);
        let none = rows.is_empty();
        let about = match (none, may) {
            (true, true) => "A role gives people a colour, a place in the list, and what they may do here.",
            (true, false) => "There are none yet. Whoever looks after this server can make them.",
            _ => "Someone with several goes by the colour of the one highest up.",
        };
        let new = may.then(|| {
            let new = Button::new("new-role").primary().icon(Icon::new(IconName::Plus)).label("New role");
            new.on_click(cx.listener(|this, _, window, cx| this.add(&this.all(cx), window, cx))).into_any_element()
        });
        // Side by side while there is room for both, and the powers beside the rest of a role while there is more.
        let (stacked, narrow) = (room < 560., room < 830.);
        let form = self
            .editing
            .as_ref()
            .map(|editing| boxed(cx).flex_1().min_w_0().px(px(22.)).py(px(20.)).child(self.form(editing, narrow, cx)));
        let list = div().flex_none().flex().flex_col().gap(px(6.)).children(rows);
        let list = if stacked { list.w_full() } else { list.w(px(if narrow { 200. } else { 236. })) };
        let body = div().flex().items_start().gap(px(18.)).when(stacked, |this| this.flex_col());
        div()
            .max_w(px(WIDE))
            .child(head("Roles", about, new, cx))
            .when(!none, |this| this.child(body.child(list).children(form)))
    }
}

/// Giving someone roles, or taking them away.
struct Giving {
    app: Entity<Earlybird>,
    server: ServerId,
    who: Key,
    holds: Option<u64>,
    problem: Option<SharedString>,
}

/// One role, as far as one person and we ourselves are concerned.
pub struct Held {
    pub id: EventId,
    pub name: String,
    pub on: bool,
    /// Whether it is ours to give and to take.
    pub ours: bool,
}

/// Every role on a server, and whether they have it.
pub fn held(app: &Earlybird, server: ServerId, who: &Key) -> Vec<Held> {
    let (node, now) = (app.client.node(), now_ms());
    let one = |role: &Role| Held {
        id: role.id,
        name: role.info.name.clone(),
        on: role.is_held_by(who, now),
        ours: may_handle(&node, app.sight, &server, &role.info),
    };
    node.server(&server).map_or_else(Vec::new, |state| state.roles.iter().map(one).collect())
}

/// Gives somebody a role, for good or until then, or takes it away.
pub fn set(
    app: &Earlybird,
    server: ServerId,
    role: EventId,
    who: Key,
    on: bool,
    until: Option<u64>,
) -> anyhow::Result<()> {
    app.client.act(server, |node| match on {
        true => node.give_role(server, role, who, until),
        false => node.take_role(server, role, who),
    })
}

pub fn give(server: ServerId, who: Key, window: &mut Window, cx: &mut Context<Earlybird>) {
    let app = cx.entity();
    let giving = cx.new(|_| Giving { app, server, who, holds: None, problem: None });
    window.open_dialog(cx, move |dialog, _, _| dialog.title("Their roles").w(px(440.)).child(giving.clone()));
}

impl Render for Giving {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let (server, who, now) = (self.server, self.who, now_ms());
        let (name, roles) = {
            let app = self.app.read(cx);
            let node = app.client.node();
            let ours = |role: &Role| (role.clone(), may_handle(&node, app.sight, &server, &role.info));
            let roles = |s: &earlybird_core::ServerState| s.roles.iter().map(ours).collect::<Vec<_>>();
            node.server(&server).map_or_else(Default::default, |s| (s.name_of(&who), roles(s)))
        };
        let none = roles.is_empty().then(|| div().py_2().text_color(p.muted).child("There are no roles yet."));
        let add = Button::new("add-role").small().icon(Icon::new(IconName::Plus)).label("New role").on_click(
            cx.listener(move |this, _, window, cx| {
                window.close_dialog(cx);
                this.app.update(cx, |app, cx| add_for(app, who, server, window, cx));
            }),
        );
        let rows = roles.into_iter().enumerate().map(|(n, (role, ours))| {
            let on = role.is_held_by(&who, now);
            let until = role.given.get(&who).copied().flatten().filter(|_| on);
            let id = role.id;
            let label = role.info.name.clone();
            let tint = (role.info.colour, role.info.second);
            div()
                .h(px(40.))
                .flex()
                .items_center()
                .gap_3()
                .child(dot(tint, 12., cx))
                .child(div().flex_1().min_w_0().truncate().text_color(p.bright).child(label.clone()))
                .children(until.map(|until| {
                    let until = format!("until {}", moment(until));
                    div().text_size(letters(12., cx)).text_color(p.muted).child(until)
                }))
                .child(Switch::new(("give", n)).checked(on).disabled(!ours).accessibility_label(label).on_click(
                    cx.listener(move |this, on: &bool, window, cx| {
                        let (on, until) = (*on, this.holds.map(|hold| now_ms() + hold));
                        let result = this.app.update(cx, |app, cx| {
                            let result = set(app, server, id, who, on, until);
                            app.refresh(window, cx);
                            result
                        });
                        this.problem = result.err().map(|error| format!("That did not work: {error:#}.").into());
                        cx.notify();
                    }),
                ))
        });
        let holds = HOLDS.into_iter().enumerate().map(|(n, (hold, label))| {
            self::hold(n, label, self.holds == hold).on_click(cx.listener(move |this, _, _, cx| {
                this.holds = hold;
                cx.notify();
            }))
        });
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(div().text_color(p.secondary).child(format!("What {name} is here, besides a member.")))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(small_heading("FOR HOW LONG", cx))
                    .child(div().flex().flex_wrap().gap_2().children(holds)),
            )
            .child(div().id("roles-to-give").max_h(px(320.)).overflow_y_scroll().children(none).children(rows))
            .children(self.problem.clone().map(|problem| div().text_color(p.danger).child(problem)))
            .child(div().flex().justify_end().child(add))
    }
}

#[cfg(test)]
mod tests {
    use super::{read_colour, write_colour};

    #[test]
    fn colours_people_write() {
        assert_eq!(read_colour(" #F0b132 "), Some(0xF0B132));
        assert_eq!((read_colour("f0b132"), read_colour("")), (Some(0xF0B132), Some(0)));
        assert!(["#F0B", "red", "#F0B13G", "#F0B13200"].iter().all(|text| read_colour(text).is_none()));
        assert_eq!((write_colour(0xAB12), write_colour(0)), ("#00AB12".into(), String::new()));
    }
}
