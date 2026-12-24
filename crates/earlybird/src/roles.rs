//! Roles: names in their colours, the window where admins look after roles, giving them to people, and seeing a server
//! as someone with a role does.

use earlybird_core::{EventId, Key, Node, Power, Rank, Role, RoleInfo, ServerId, now_ms};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Icon, Selectable, Sizable, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::dialogs;
use crate::format::moment;
use crate::profile::small_heading;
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
    (Power::Rules, "Change the server's rules", "What it is about, its rules and AutoMod."),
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
fn may_handle(node: &Node, sight: Sight, server: &ServerId, role: &RoleInfo) -> bool {
    let ours = node.server(server).is_some_and(|state| state.may_handle(&node.me(), role, now_ms()));
    ours && may(node, sight, server, Power::Roles)
}

/// A colour as it is shown: never so close to what is behind it that it cannot be read.
fn readable(colour: u32, cx: &App) -> Hsla {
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

fn dot(tint: Tint, cx: &App) -> Div {
    let dot = div().flex_none().size(px(12.)).rounded_full();
    match tint {
        (0, _) => dot.bg(palette(cx).muted),
        (first, None) => dot.bg(readable(first, cx)),
        (first, Some(second)) => dot.bg(linear_gradient(
            90.,
            linear_color_stop(readable(first, cx), 0.),
            linear_color_stop(readable(second, cx), 1.),
        )),
    }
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
        .rounded(px(6.))
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .text_size(px(12.))
        .text_color(p.text)
        .child(dot((role.info.colour, role.info.second), cx))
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
            .rounded(px(6.))
            .bg(p.accent.opacity(0.25))
            .text_size(px(12.))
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

/// Adding a role, or changing one.
struct Editing {
    id: Option<EventId>,
    info: RoleInfo,
    name: Entity<InputState>,
    colours: [Entity<InputState>; 2],
    _typing: Vec<Subscription>,
}

struct Roles {
    app: Entity<Earlybird>,
    server: ServerId,
    /// Whose roles were open when a new one was asked for. They are shown again afterwards.
    whose: Option<Key>,
    editing: Option<Editing>,
    problem: Option<SharedString>,
}

pub fn open(_: &mut Earlybird, server: ServerId, window: &mut Window, cx: &mut Context<Earlybird>) {
    let app = cx.entity();
    let roles = cx.new(|_| Roles { app, server, whose: None, editing: None, problem: None });
    show(roles, window, cx);
}

/// Adds a role while looking at someone's, and goes back to them.
fn add_for(who: Key, server: ServerId, window: &mut Window, cx: &mut Context<Earlybird>) {
    let app = cx.entity();
    let roles = cx.new(|cx| {
        let mut roles = Roles { app, server, whose: Some(who), editing: None, problem: None };
        roles.edit(None, window, cx);
        roles
    });
    show(roles, window, cx);
}

fn show(roles: Entity<Roles>, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, _, _| dialog.title("Roles").w(px(540.)).child(roles.clone()));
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

impl Roles {
    fn edit(&mut self, role: Option<&Role>, window: &mut Window, cx: &mut Context<Self>) {
        // A new one stands on its own in the member list, unless that is turned off.
        let mut info = role.map_or_else(|| RoleInfo::new("", COLOURS[0]), |role| role.info.clone());
        info.apart |= role.is_none();
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Night owls").default_value(info.name.clone()));
        let colours = [info.colour, info.second.unwrap_or(0)].map(|colour| {
            cx.new(|cx| InputState::new(window, cx).placeholder("None").default_value(write_colour(colour)))
        });
        // The preview follows what is typed.
        let redraw = |_: &mut Self, _: Entity<InputState>, event: &InputEvent, cx: &mut Context<Self>| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        };
        let typing = [&name, &colours[0], &colours[1]].map(|input| cx.subscribe(input, redraw)).into();
        dialogs::focus_later(&name, window, cx);
        self.editing = Some(Editing { id: role.map(|role| role.id), info, name, colours, _typing: typing });
        self.problem = None;
        cx.notify();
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
        let name = editing.name.read(cx).value().trim().to_owned();
        let [first, second] = editing.colours.each_ref().map(|input| read_colour(&input.read(cx).value()));
        let (Some(first), Some(second)) = (first, second) else {
            self.problem = Some("Write a colour like #F0B132.".into());
            return cx.notify();
        };
        let mut info = editing.info.clone();
        (info.name, info.colour, info.second) = (name, first, Some(second).filter(|second| *second != 0 && first != 0));
        let id = editing.id;
        if self.act(|node, server| node.set_role(server, id, info), window, cx) {
            self.leave(window, cx);
        }
    }

    /// Goes back to where the role was opened from.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.editing, self.problem) = (None, None);
        if let Some(who) = self.whose {
            let server = self.server;
            window.close_dialog(cx);
            self.app.update(cx, |_, cx| give(server, who, window, cx));
        }
        cx.notify();
    }

    fn shift(&mut self, id: EventId, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        self.act(
            |node, server| {
                let state = node.server(&server);
                let mut order: Vec<EventId> = state.map_or_else(Vec::new, |s| s.roles.iter().map(|r| r.id).collect());
                if let Some(at) = order.iter().position(|one| *one == id) {
                    let to = at.saturating_add_signed(by).min(order.len() - 1);
                    order.swap(at, to);
                }
                node.order_roles(server, order)
            },
            window,
            cx,
        );
    }

    fn list(&self, cx: &mut Context<Self>) -> Div {
        let p = palette(cx);
        let roles: Vec<(Role, usize, bool)> = {
            let app = self.app.read(cx);
            let (node, now) = (app.client.node(), now_ms());
            let state = node.server(&self.server);
            let count = |role: &Role| role.given.keys().filter(|who| role.is_held_by(who, now)).count();
            let ours = |role: &Role| may_handle(&node, app.sight, &self.server, &role.info);
            let line = |role: &Role| (role.clone(), count(role), ours(role));
            state.map_or_else(Vec::new, |s| s.roles.iter().map(line).collect())
        };
        let last = roles.len().saturating_sub(1);
        let none = roles.is_empty().then(|| {
            div().py_4().text_color(p.muted).child("No roles yet. The first might be for the people you play with.")
        });
        let rows = roles.into_iter().enumerate().map(|(n, (role, people, ours))| {
            let (id, name) = (role.id, role.info.name.clone());
            let button = |what: &'static str, icon: IconName| {
                Button::new((what, n))
                    .small()
                    .ghost()
                    .icon(Icon::new(icon))
                    .tooltip(what)
                    .accessibility_label(format!("{what} {name}"))
            };
            let server = self.server;
            let edit = role.clone();
            let people = if people == 1 { "1 person".to_owned() } else { format!("{people} people") };
            div()
                .id(("role", n))
                .aria_label(format!("Role {name}"))
                .test_support()
                .h(px(44.))
                .px_2()
                .flex()
                .items_center()
                .gap_2()
                .border_b_1()
                .border_color(p.border)
                .child(dot((role.info.colour, role.info.second), cx))
                .child(div().flex_1().min_w_0().font_weight(FontWeight::MEDIUM).text_color(p.bright).child(tinted(
                    &name.clone().into(),
                    Some((role.info.colour, role.info.second)).filter(|t| t.0 != 0),
                    cx,
                )))
                .child(div().flex_none().mr_1().text_size(px(12.)).text_color(p.muted).child(people))
                .child(
                    button("Move up", IconName::ArrowUp)
                        .disabled(n == 0)
                        .on_click(cx.listener(move |this, _, window, cx| this.shift(id, -1, window, cx))),
                )
                .child(
                    button("Move down", IconName::ArrowDown)
                        .disabled(n == last)
                        .on_click(cx.listener(move |this, _, window, cx| this.shift(id, 1, window, cx))),
                )
                .child(button("See as", IconName::Eye).on_click(cx.listener(move |this, _, window, cx| {
                    window.close_dialog(cx);
                    this.app.update(cx, |app, cx| app.see_as(Some((server, id)), window, cx));
                })))
                .child(
                    button("Change", IconName::Pencil)
                        .disabled(!ours)
                        .on_click(cx.listener(move |this, _, window, cx| this.edit(Some(&edit), window, cx))),
                )
                .child(button("Remove", IconName::Trash).disabled(!ours).on_click(cx.listener(
                    move |this, _, window, cx| {
                        window.close_dialog(cx);
                        this.app.update(cx, |_, cx| {
                        dialogs::confirm(
                            "Remove this role?",
                            "Those who have it lose what it allows. Only admins can then see channels that were just \
                             for it.",
                            "Remove",
                            move |app, window, cx| {
                                let result = app.client.act(server, |node| node.remove_role(server, id));
                                app.report(result, window, cx);
                            },
                            window,
                            cx,
                        );
                    });
                    },
                )))
        });
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_color(p.secondary).child(
                "Give people a role from their profile. Someone with several goes by the colour of the one highest up.",
            ))
            .child(div().id("role-list").max_h(px(360.)).overflow_y_scroll().children(none).children(rows))
            .children(self.warning(cx))
            .child(
                div().flex().justify_end().child(
                    Button::new("new-role")
                        .primary()
                        .icon(Icon::new(IconName::Plus))
                        .label("New role")
                        .on_click(cx.listener(|this, _, window, cx| this.edit(None, window, cx))),
                ),
            )
    }

    fn warning(&self, cx: &App) -> Option<AnyElement> {
        let problem = self.problem.clone()?;
        let line = div().id("role-problem").aria_label(problem.clone()).test_support();
        Some(line.text_color(palette(cx).danger).child(problem).into_any_element())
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
                .size(px(22.))
                .rounded_full()
                .cursor_pointer()
                .bg(rgb(colour))
                .border_2()
                .border_color(if now == Some(colour) { p.bright } else { transparent_black() })
                .on_click(cx.listener(move |_, _, window, cx| {
                    // Once more takes it away.
                    let text = if now == Some(colour) { String::new() } else { write_colour(colour) };
                    input.update(cx, |input, cx| input.set_value(text, window, cx));
                    cx.notify();
                }))
        });
        div().flex().flex_wrap().gap(px(6.)).children(swatches)
    }

    fn form(&self, editing: &Editing, cx: &mut Context<Self>) -> Div {
        let p = palette(cx);
        let part = |heading: &'static str, cx: &App| div().flex().flex_col().gap_2().child(small_heading(heading, cx));
        let [first, second] = editing.colours.each_ref().map(|input| read_colour(&input.read(cx).value()).unwrap_or(0));
        let name: SharedString = match editing.name.read(cx).value().trim() {
            "" => "Someone with this role".into(),
            name => format!("Someone in {name}").into(),
        };
        let tint = (first != 0).then_some((first, (second != 0).then_some(second)));
        let choice = |label: &'static str, about: &'static str, on: bool, cx: &App| {
            let words = div()
                .flex_1()
                .min_w_0()
                .child(div().text_color(p.bright).child(label))
                .child(div().text_size(px(12.)).text_color(palette(cx).muted).child(about));
            let switch = Switch::new(label).checked(on).accessibility_label(label);
            (div().flex().items_center().gap_4().child(words), switch)
        };
        let ours = {
            let app = self.app.read(cx);
            let node = app.client.node();
            POWERS.map(|(power, ..)| may(&node, app.sight, &self.server, power))
        };
        let all = POWERS.iter().zip(ours).all(|((power, ..), ours)| !ours || editing.info.allows(*power));
        let (every, switch) = choice("All of it", "Everything below, as for an admin.", all, cx);
        let every = every.child(switch.on_click(cx.listener(move |this, on: &bool, _, cx| {
            if let Some(editing) = &mut this.editing {
                let may = POWERS.iter().zip(ours).filter(|(_, ours)| *ours);
                may.for_each(|((power, ..), _)| editing.info.allow(*power, *on));
            }
            cx.notify();
        })));
        let powers: Vec<_> = POWERS
            .into_iter()
            .zip(ours)
            .map(|((power, label, about), ours)| {
                let (row, switch) = choice(label, about, editing.info.allows(power), cx);
                row.child(switch.disabled(!ours).on_click(cx.listener(move |this, on: &bool, _, cx| {
                    if let Some(editing) = &mut this.editing {
                        editing.info.allow(power, *on);
                    }
                    cx.notify();
                })))
            })
            .collect();
        let (apart, switch) =
            choice("List them apart", "Under their own heading in the member list.", editing.info.apart, cx);
        let apart = apart.child(switch.on_click(cx.listener(|this, on: &bool, _, cx| {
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
                part(heading, cx).flex_1().min_w_0().child(self.swatches(which, input, cx)).child(Input::new(input))
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(part("NAME", cx).child(Input::new(&editing.name)))
            .child(div().flex().gap_4().children(colours))
            .child(
                div()
                    .px_3()
                    .py_2()
                    .rounded(px(6.))
                    .bg(p.surface)
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.bright)
                    .child(tinted(&name, tint, cx)),
            )
            .child(apart)
            .child(part("THEY MAY", cx).gap_3().child(every).children(powers))
    }

    /// What stays in sight under the form, however long that is.
    fn form_buttons(&self, cx: &mut Context<Self>) -> Div {
        let back = Button::new("back")
            .ghost()
            .label("Back")
            .on_click(cx.listener(|this, _, window, cx| this.leave(window, cx)));
        let save = Button::new("save-role")
            .primary()
            .label("Save role")
            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx)));
        div()
            .pt_4()
            .flex()
            .items_center()
            .gap_2()
            .child(div().flex_1().children(self.warning(cx)))
            .child(back)
            .child(save)
    }
}

impl Render for Roles {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let height = window.viewport_size().height - px(170.);
        let (inside, buttons) = match &self.editing {
            Some(editing) => (self.form(editing, cx), Some(self.form_buttons(cx))),
            None => (self.list(cx), None),
        };
        let height = if buttons.is_some() { height - px(48.) } else { height };
        div().child(div().id("roles").max_h(height).overflow_y_scroll().child(inside)).children(buttons)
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
                this.app.update(cx, |_, cx| add_for(who, server, window, cx));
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
                .child(dot(tint, cx))
                .child(div().flex_1().min_w_0().truncate().text_color(p.bright).child(label.clone()))
                .children(until.map(|until| {
                    let until = format!("until {}", moment(until));
                    div().text_size(px(12.)).text_color(p.muted).child(until)
                }))
                .child(Switch::new(("give", n)).checked(on).disabled(!ours).accessibility_label(label).on_click(
                    cx.listener(move |this, on: &bool, window, cx| {
                        let (on, until) = (*on, this.holds.map(|hold| now_ms() + hold));
                        let result = this.app.update(cx, |app, cx| {
                            let result = app.client.act(server, |node| match on {
                                true => node.give_role(server, id, who, until),
                                false => node.take_role(server, id, who),
                            });
                            app.refresh(window, cx);
                            result
                        });
                        this.problem = result.err().map(|error| format!("That did not work: {error:#}.").into());
                        cx.notify();
                    }),
                ))
        });
        let holds = HOLDS.into_iter().enumerate().map(|(n, (hold, label))| {
            let on = self.holds == hold;
            Button::new(("holds", n)).small().label(label).selected(on).when(on, |this| this.primary()).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.holds = hold;
                    cx.notify();
                }),
            )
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
