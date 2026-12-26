//! One conversation, and one line to write in: large, light, and the way to everywhere else as well. The same
//! conversation, smaller, is a column beside others or a window of its own.

use earlybird_core::ServerId;
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::base::input::InputEditorStyle;
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme, Icon};
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::{beside, finder, news, places};
use crate::app::Earlybird;
use crate::binds::{Does, hint};
use crate::chat::{self, INDENT, PAGE};
use crate::design::style;
use crate::ease::Reachable;
use crate::gallery::Clock;
use crate::model::Who;
use crate::sidebar::tool;
use crate::skies::wire::{Seat, faces};
use crate::theme::{Palette, coloured, palette, within};
use crate::{channels, emoji, files, menus, search, shown, tagging, talks, voice};

/// How much room a conversation has.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Whole,
    Column,
    Window,
}

/// Tells the birds of who is here apart from those in lists.
const HERE: usize = 20_000;
/// How many places with something new are named below the line.
const NAMED: usize = 6;
/// The room below the line. It is there whether anything is said in it or not: if it came and went, everything above it
/// would jump each time.
const BELOW: f32 = 30.;

/// Who is there, in a few words below the name, and their faces.
fn who_is_here(app: &Earlybird, server: ServerId) -> (String, Vec<Seat>) {
    let node = app.client.node();
    let me = node.me();
    let is_here = |key: &earlybird_core::Key| *key == me || app.client.is_online(key);
    let Some(state) = node.server(&server) else { return (String::new(), Vec::new()) };
    let Some(talk) = node.talk(&server) else {
        let here: Vec<_> = state.members.keys().filter(|key| is_here(key)).map(|key| Who::on(state, key)).collect();
        let words = format!("{}, {} here", state.name, here.len());
        return (words, here.into_iter().map(|who| Seat::here(who, Some(server))).collect());
    };
    let others: Vec<_> = talk.people().iter().filter(|key| **key != me).collect();
    let here = others.iter().filter(|key| is_here(key)).count();
    let on = talks::home_of(&node, &server).and_then(|home| Some(node.server(&home)?.name.clone()));
    let words = match (others.len(), here, on) {
        (_, _, Some(on)) => format!("{on}, {} here", here + 1),
        (0, ..) => "Only you can read this".to_owned(),
        (1, 0, _) => "Not here now".to_owned(),
        (1, ..) => "Here now".to_owned(),
        (all, ..) => format!("{} people, {} here", all + 1, here + 1),
    };
    (words, Vec::new())
}

/// The name of what is open, who is there, and what else can be done.
fn head(app: &Earlybird, server: ServerId, shape: Shape, cx: &mut Context<Earlybird>) -> Div {
    let p = palette(cx);
    let (name, _, icon) = chat::named(app, server);
    let (about, here) = who_is_here(app, server);
    let whole = shape == Shape::Whole;
    // A large name says what it is by itself. Only what is locked, a thread or an event has a sign.
    let icon = (!matches!(icon, IconName::Hash)).then_some(icon);
    let (size, high) = if whole { (34., 42.) } else { (21., 28.) };
    let title = div()
        .flex()
        .items_center()
        .gap_2()
        .children(icon.map(|icon| Icon::new(icon).flex_none().size(px(size * 0.6)).text_color(p.muted)))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(size))
                .line_height(px(high))
                .font_weight(FontWeight::BOLD)
                .text_color(p.bright)
                .child(name),
        );
    let words = div()
        .id("chat-name")
        .flex_1()
        .min_w_0()
        .child(title)
        .child(div().truncate().text_size(px(if whole { 15. } else { 13. })).text_color(p.secondary).child(about));
    let has_list = whole && !app.list_stays();
    let words = words.when(has_list, |this| {
        this.cursor_pointer().on_click(cx.listener(|app, _, window, cx| app.toggle_list(window, cx)))
    });
    let faces = (whole && app.wide() >= 1000. && !here.is_empty()).then(|| {
        div().flex_none().mr_2().child(Clock::resting(cx, |cx| faces(app, 30., 190., p.bright, here, HERE, cx)))
    });
    let tools = tools(app, server, shape, cx);
    let bar = div().flex_none().flex().items_center().gap_1();
    if whole {
        return bar.child(
            div()
                .relative()
                .w_full()
                .max_w(px(PAGE))
                .mx_auto()
                .pl(px(INDENT))
                .pr(px(20.))
                .pt(px(14.))
                .pb(px(10.))
                .flex()
                .items_center()
                .gap_2()
                .when(has_list, |this| {
                    this.child(div().absolute().left(px(16.)).top(px(16.)).child(places::button(app, cx)))
                })
                .child(words)
                .children(faces)
                .child(tools),
        );
    }
    bar.pl_4().pr_2().py(px(10.)).child(words).child(tools)
}

fn tools(app: &Earlybird, server: ServerId, shape: Shape, cx: &mut Context<Earlybird>) -> Div {
    let p = palette(cx);
    let all = shape != Shape::Column;
    let members = hint(if app.members_shown() { "Hide members" } else { "Show members" }, Does::Members, cx);
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap_1()
        .child(
            tool("search-messages", IconName::Search, hint("Search messages", Does::Search, cx))
                .text_color(p.secondary)
                .on_click(cx.listener(|_, _, window, cx| search::open(window, cx))),
        )
        .children(search::pins_button(app, server, cx).map(|button| button.text_color(p.secondary)))
        .when(all, |this| {
            let talk = talks::tools(app, server, cx).into_iter().map(|button| button.text_color(p.secondary));
            this.children(channels::tools(app, server, cx)).children(talk).child(
                tool("toggle-members", IconName::Users, members)
                    .text_color(if app.members_shown() { p.bright } else { p.secondary })
                    .on_click(cx.listener(|app, _, _, cx| app.toggle_members(cx))),
            )
        })
        .when(shape == Shape::Whole, |this| {
            this.child(
                tool("open-beside", IconName::Columns2, hint("Open another beside this", Does::Beside, cx))
                    .text_color(p.secondary)
                    .on_click(cx.listener(|app, _, window, cx| beside::pick(app, window, cx))),
            )
            .child(
                tool("pop-out", IconName::PictureInPicture2, hint("Open in its own window", Does::PopOut, cx))
                    .text_color(p.secondary)
                    .on_click(cx.listener(|app, _, window, cx| app.pop_out(window, cx))),
            )
        })
        .when(shape == Shape::Column, |this| {
            // Those who are in one are in a column of their own: see `beside`.
            let room = voice::to_join(app, server).filter(|_| app.client.voice().is_none());
            let room = room.map(|(home, id, name)| {
                tool("join-voice", IconName::Volume2, format!("Join {name}"))
                    .text_color(p.secondary)
                    .on_click(cx.listener(move |app, _, window, cx| app.join_voice(home, id, window, cx)))
            });
            this.children(room).child(
                tool("close-column", IconName::X, format!("Close {}", chat::named(app, server).0))
                    .text_color(p.secondary)
                    .on_click(cx.listener(|app, _, window, cx| app.close_column(window, cx))),
            )
        })
}

/// Where else something is new. A click goes there, one with Ctrl opens it beside this.
fn elsewhere(app: &Earlybird, server: ServerId, cx: &mut Context<Earlybird>) -> Option<Div> {
    let p = palette(cx);
    let here = app.client.node().server(&server).map(|state| state.name.clone());
    let new = news::elsewhere(app);
    if new.is_empty() {
        return None;
    }
    let more = new.len().saturating_sub(NAMED);
    let mut row = div().flex_1().min_w_0().flex().items_center().gap(px(20.)).overflow_hidden();
    for (n, spot) in new.into_iter().take(NAMED).enumerate() {
        let (name, on, _) = news::called(app, &spot);
        let label = if on.is_empty() { name.clone() } else { format!("{name} on {on}") };
        let place = div()
            .id(("elsewhere", n))
            .aria_label(format!("{label}, {} new", spot.new))
            .test_support()
            .flex_none()
            .max_w(px(220.))
            .flex()
            .items_center()
            .gap(px(7.))
            .cursor_pointer()
            .reachable(cx)
            .text_size(px(14.))
            .text_color(p.secondary)
            .hover(|s| s.text_color(p.bright))
            .child(div().min_w_0().truncate().child(name))
            // Half of all servers have a general.
            .when(!on.is_empty() && Some(&on) != here.as_ref(), |this| {
                this.child(div().min_w_0().truncate().text_color(p.muted).child(on))
            })
            .child(div().flex_none().font_weight(FontWeight::BOLD).text_color(p.gold).child(spot.new.to_string()))
            .on_click(cx.listener(move |app, event: &ClickEvent, window, cx| {
                app.go_or_beside(spot.server, spot.channel, event, window, cx);
            }));
        row = row.child(menus::on_channel(place, spot.server, spot.channel, cx));
    }
    Some(row.when(more > 0, |this| this.child(div().flex_none().text_color(p.muted).child(format!("and {more} more")))))
}

/// The voice channel that is most alive here, to join with one click. Nothing while we are in a call.
fn voice_chip(app: &Earlybird, server: ServerId, cx: &mut Context<Earlybird>) -> Option<AnyElement> {
    if app.call.is_some() || app.list_shown() {
        return None;
    }
    let p = palette(cx);
    let (home, id, name) = voice::to_join(app, server)?;
    let room = (home, id);
    let there = voice::occupants(app, room.0, &[(room.1, name.clone())]).into_iter().flatten().map(Seat::in_voice);
    let there: Vec<_> = there.collect();
    let empty = there.is_empty();
    let join = div()
        .id("join-voice")
        .aria_label(format!("Join {name}"))
        .test_support()
        .flex_none()
        .h(px(36.))
        .px(px(14.))
        .flex()
        .items_center()
        .gap_2()
        .rounded(px(11.))
        .cursor_pointer()
        .reachable(cx)
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(14.))
        .map(|this| {
            if empty {
                this.bg(p.surface).text_color(p.text).hover(|s| s.bg(p.hover))
            } else {
                this.bg(p.accent).text_color(p.on_accent).hover(|s| s.opacity(0.9))
            }
        })
        .child(Icon::new(IconName::Volume2).size(px(16.)))
        .child(div().max_w(px(130.)).truncate().child(if empty { name.clone() } else { "Join".to_owned() }))
        .on_click(cx.listener(move |app, _, window, cx| app.join_voice(room.0, room.1, window, cx)));
    let join = menus::on_room(join, room.0, room.1, cx);
    let chip = div().flex_none().h(px(40.)).flex().items_center().gap_2().when(!empty, |this| {
        let name = div().max_w(px(130.)).truncate().font_weight(FontWeight::SEMIBOLD).text_color(p.bright).child(name);
        this.pl_3().child(name).child(faces(app, 26., 98., p.bright, there, HERE + 1000, cx))
    });
    Some(chip.child(join).into_any_element())
}

/// The box one writes in, with the ink of the bar it is in: the toolkit would give it that of the theme.
struct Inked {
    style: InputEditorStyle,
    state: Entity<TextareaState>,
    inside: AnyElement,
}

impl Element for Inked {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let layout = self.inside.request_layout(window, cx);
        let style = self.style.clone();
        self.state.update(cx, |state, _| state.set_editor_style(style));
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inside.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inside.paint(window, cx);
    }
}

fn ink(p: &Palette, cx: &App) -> InputEditorStyle {
    InputEditorStyle {
        foreground: p.text,
        muted_foreground: p.muted,
        background: p.field,
        border: p.border,
        selection: p.link.opacity(0.3),
        caret: p.bright,
        highlight_styles: cx.theme().highlight_theme.clone(),
        ..InputEditorStyle::default()
    }
}

/// The line itself, light on whatever it is on.
fn bar(app: &Earlybird, server: ServerId, shape: Shape, cx: &mut Context<Earlybird>) -> Div {
    let p = palette(cx);
    let said = style(cx).said;
    let whole = shape == Shape::Whole;
    let home = (whole && !app.list_shown()).then(|| {
        let home = div()
            .id("home")
            .aria_label("Home")
            .test_support()
            .flex_none()
            .size(px(40.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(12.))
            .cursor_pointer()
            .reachable(cx)
            .hover(|s| s.bg(p.hover))
            .child(app.crow(30., cx))
            .on_click(cx.listener(|app, _, window, cx| app.go_home(window, cx)));
        menus::on_home(home, cx)
    });
    let box_ = Textarea::new(&app.composer)
        .appearance(false)
        .text_color(p.text)
        .text_size(px(said))
        .flex_1()
        .on_paste(shown::paste(cx));
    let box_ = Inked { style: ink(&p, cx), state: app.composer.clone(), inside: box_.into_any_element() };
    let chip = if whole { voice_chip(app, server, cx) } else { None };
    // There is little room in a column: a sticker can be sent from the emoji as well.
    let emoji = emoji::buttons(cx).into_iter().skip(usize::from(shape == Shape::Column));
    let high = if whole { 40. } else { 38. };
    // What is written may get higher. The buttons stay beside its last line, all in the middle of that.
    let level = || div().flex_none().h(px(high)).flex().items_center();
    let emoji = emoji.map(|button| level().child(button.text_color(p.muted)));
    chat::typing_in(cx)
        .min_h(px(if whole { 58. } else { 50. }))
        .p(px(if whole { 9. } else { 6. }))
        .rounded(px(18.))
        .bg(p.field)
        .text_color(p.text)
        .when(whole, |this| this.shadow_md())
        .children(home)
        .child(level().text_color(p.muted).child(files::button(cx)))
        .child(div().flex_1().min_w_0().min_h(px(high)).flex().items_center().child(box_))
        .children(emoji)
        .child(level().child(chat::send(app, cx)))
        .children(chip)
}

/// All that is below the messages.
pub fn foot(
    app: &Earlybird,
    server: ServerId,
    shape: Shape,
    colours: Option<Palette>,
    cx: &mut Context<Earlybird>,
) -> Div {
    let p = palette(cx);
    let whole = shape == Shape::Whole;
    let aside = if whole { 30. } else { 12. };
    let (progress, private) = chat::on_its_way(app);
    let locked = (private && shape != Shape::Column).then_some("End-to-end encrypted");
    let call = (whole && app.is_bare()).then(|| voice::strip(app, cx)).flatten();
    // What becomes of one's own words comes first.
    let new = (whole && !app.list_shown() && progress.is_none()).then(|| elsewhere(app, server, cx)).flatten();
    let line = |cx: &mut Context<Earlybird>| {
        within(colours, || {
            let over = finder::list(app, cx).or_else(|| tagging::list(app, cx));
            let above = chat::about_it(app, 18., cx).map(|this| this.mb(px(6.)).rounded(px(14.)));
            let line = div().children(over).children(above).child(bar(app, server, shape, cx));
            coloured(colours, line)
        })
    };
    let small = || div().text_size(px(13.)).text_color(p.muted);
    let said = new.is_none().then(|| {
        small()
            .id("where-it-is")
            .role(Role::Status)
            .aria_label(progress.clone().unwrap_or_default())
            .test_support()
            .flex_1()
            .min_w_0()
            .truncate()
            .children(progress)
    });
    let below = div()
        .h(px(BELOW))
        .px(px(10.))
        .flex()
        .items_center()
        .gap_3()
        .children(new)
        .children(said)
        .children(locked.map(|locked| small().flex_none().child(locked)));
    div()
        .flex_none()
        .w_full()
        // As wide as what is said above it, on however wide a screen.
        .max_w(px(PAGE))
        .mx_auto()
        .px(px(aside))
        .pt(px(4.))
        .children(call.map(|call| div().pb(px(10.)).child(call)))
        .child(match chat::unwritable(app, server, cx) {
            Some(why) => why,
            None => line(cx).into_any_element(),
        })
        .child(below)
}

/// A conversation in the colours of its server.
pub fn talk(app: &Earlybird, server: ServerId, shape: Shape, cx: &mut Context<Earlybird>) -> AnyElement {
    if let Some(instead) = chat::not_ours(app, server, cx) {
        return instead;
    }
    let (page, line) = (app.page_colours(&server, cx), app.bar_colours(&server, cx));
    let whole = within(page, || {
        div()
            .id("chat")
            .test_support()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(palette(cx).bg)
            .text_color(palette(cx).text)
            .child(head(app, server, shape, cx))
            .child(div().flex_1().min_h_0().child(app.parts.messages(cx)))
            .child(foot(app, server, shape, line, cx))
            .child(chat::drop_here(cx))
            .on_drop(cx.listener(|app, dropped: &ExternalPaths, window, cx| {
                files::offer(app, dropped.paths().to_vec(), window, cx);
            }))
    });
    div().flex_1().min_w_0().h_full().flex().child(coloured(page, whole.w_full())).into_any_element()
}
