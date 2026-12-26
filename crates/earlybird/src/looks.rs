//! Choosing a theme, making one, and sending it to a friend as a file.

use std::path::Path;

use anyhow::{Context as _, Result, ensure};
use earlybird_core::{Node, now_ms};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::{Icon, Selectable, Sizable, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::design::{self, Design};
use crate::ease::Reachable;
use crate::files;
use crate::profile::{pick_file, small_heading};
use crate::settings;
use crate::skies::sky::{self, Scenery};
use crate::skies::view::View;
use crate::theme::{self, Look, Palette, palette};

/// The setting for the theme in use, by its id, and the one that holds those people made or were sent.
const CHOSEN: &str = "theme";
const OWN: &str = "themes";
const MOST: usize = 50;
const MAX_FILE_BYTES: u64 = 64 * 1024;

/// The theme to start with, and the themes that did not come with the app.
pub fn kept(node: &Node) -> (Look, Vec<Look>) {
    let own: Vec<(String, String)> =
        node.setting(OWN).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
    let own: Vec<Look> = own.into_iter().filter_map(|(id, text)| Look::read(&text, id).ok()).collect();
    let chosen = node.setting(CHOSEN).unwrap_or_default();
    let ready = theme::ready_made();
    let found = ready.iter().chain(&own).find(|look| look.id == chosen).unwrap_or(&ready[0]).clone();
    (found, own)
}

fn read(path: &Path) -> Result<String> {
    let size = std::fs::metadata(path).context("cannot read that file")?.len();
    ensure!(size <= MAX_FILE_BYTES, "that is not a theme");
    std::fs::read_to_string(path).context("that is not a theme")
}

fn new_id() -> String {
    format!("own-{:x}", now_ms())
}

impl Earlybird {
    pub fn use_look(&mut self, look: Look, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.client.node().set_setting(CHOSEN, &look.id);
        self.look = look;
        self.dress(window, cx);
        self.report(result, window, cx);
    }

    fn write_looks(&self) -> Result<()> {
        let own: Vec<(&str, String)> = self.looks.iter().map(|look| (look.id.as_str(), look.write())).collect();
        self.client.node().set_setting(OWN, &serde_json::to_string(&own)?)
    }

    /// Keeps a theme, in place of the one with the same id, and uses it.
    fn keep_look(&mut self, look: Look, window: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        look.check()?;
        match self.looks.iter_mut().find(|one| one.id == look.id) {
            Some(one) => *one = look.clone(),
            None => {
                ensure!(self.looks.len() < MOST, "that is as many themes as fit, delete one first");
                self.looks.push(look.clone());
            }
        }
        self.write_looks()?;
        self.use_look(look, window, cx);
        Ok(())
    }

    fn drop_look(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.looks.retain(|look| look.id != id);
        if self.look.id == id {
            let [first, ..] = theme::ready_made();
            self.use_look(first, window, cx);
        }
        let result = self.write_looks();
        self.report(result, window, cx);
    }

    /// Asks for a theme file, and uses the theme in it.
    pub fn open_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = pick_file("Open", cx);
        cx.spawn_in(window, async move |this, cx| {
            let text = match picked.await {
                Ok(None) => return,
                Ok(Some(path)) => cx.background_executor().spawn(async move { read(&path) }).await,
                Err(error) => Err(error),
            };
            let _ = this.update_in(cx, |app, window, cx| {
                let look = text.and_then(|text| Look::read(&text, new_id()));
                let result = look.and_then(|look| {
                    // The one we have already is used, not kept twice.
                    let known = app.looks.iter().find(|one| one.write() == look.write()).cloned();
                    let look = known.unwrap_or(look);
                    let name = look.name.clone();
                    app.keep_look(look, window, cx).map(|()| name)
                });
                match result {
                    Ok(name) => {
                        let text = SharedString::from(format!("{name} is your theme now"));
                        window.push_notification((NotificationType::Success, text), cx);
                    }
                    Err(error) => drop(app.report(Err(error), window, cx)),
                }
            });
        })
        .detach();
    }
}

/// The window in small, in the colours of a theme.
fn miniature(p: &Palette) -> Div {
    let line = |width: f32, colour: Hsla| div().flex_none().w(px(width)).h(px(5.)).rounded_full().bg(colour);
    let dot = |colour: Hsla| div().flex_none().size(px(12.)).rounded_full().bg(colour);
    let message = |photo: Hsla, words: f32| {
        let words = div().flex().flex_col().gap(px(4.)).child(line(26., p.bright)).child(line(words, p.muted));
        div().flex().gap(px(6.)).child(dot(photo)).child(words)
    };
    let column = |colour: Hsla| div().h_full().flex().flex_col().gap(px(8.)).py(px(9.)).bg(colour);
    div()
        .w_full()
        .h(px(98.))
        .flex()
        .rounded(px(7.))
        .border_1()
        .border_color(p.border)
        .child(column(p.rail).w(px(24.)).items_center().rounded_l(px(6.)).child(dot(p.accent)).child(dot(p.button)))
        .child(
            column(p.sidebar)
                .w(px(52.))
                .px(px(8.))
                .child(line(24., p.muted))
                .child(line(34., p.bright))
                .child(line(30., p.muted)),
        )
        .child(
            column(p.bg)
                .flex_1()
                .px(px(9.))
                .justify_end()
                .rounded_r(px(6.))
                .child(message(p.online, 58.))
                .child(message(p.link, 42.))
                .child(div().w_full().h(px(12.)).rounded(px(4.)).bg(p.field)),
        )
}

/// How high the little pictures of the two designs are.
const PICTURE: f32 = 180.;

fn bar(x: f32, y: f32, wide: f32, high: f32, colour: impl Into<Hsla>) -> Div {
    let bar = div().absolute().left(px(x)).top(px(y)).w(px(wide)).h(px(high));
    bar.rounded(px(high / 2.)).bg(colour.into())
}

fn spot(x: f32, y: f32, colour: u32) -> Div {
    bar(x, y, 24., 24., rgb(colour))
}

/// Skies, drawn small.
pub fn small_skies(app: &Earlybird, cx: &mut App) -> Div {
    let sky = app.parts.skies.show(("look", 0), Scenery::Open(View::Hills, sky::CARD), cx);
    let clear = |part: f32| white().opacity(part);
    // The pictures are as wide as there is room for.
    let said = |y: f32, wide: f32| div().absolute().top(px(y)).w(relative(wide)).h(px(20.)).rounded(px(10.));
    let sheet = div()
        .absolute()
        .left(relative(0.44))
        .right(px(46.))
        .top(px(36.))
        .bottom(px(14.))
        .rounded(px(14.))
        .overflow_hidden()
        .bg(design::skies(true).sheet)
        .child(said(16., 0.6).left(px(14.)).bg(clear(0.18)))
        .child(said(44., 0.42).left(px(14.)).bg(clear(0.18)))
        .child(said(76., 0.5).right(px(14.)).bg(app.ours.behind(View::Hills)));
    let people = [0x2E7D5B, 0x2F66B3, 0x8A5A10].into_iter().enumerate();
    let people = people.map(|(n, colour)| {
        div().absolute().right(px(12.)).top(px(42. + 32. * n as f32)).size(px(22.)).rounded_full().bg(rgb(colour))
    });
    div()
        .relative()
        .h(px(PICTURE))
        .rounded(px(16.))
        .overflow_hidden()
        .child(sky)
        .child(bar(16., 14., 84., 12., white()))
        .child(spot(26., 48., 0xB5493F))
        .child(spot(56., 50., 0x7B4FB8))
        .child(bar(14., 75., 108., 2., clear(0.9)))
        .children([(94., 62.), (112., 78.), (130., 52.)].map(|(y, wide)| bar(16., y, wide, 8., clear(0.8))))
        .child(sheet)
        .children(people)
}

/// The plain design in the colours of a theme, drawn small: two servers beside each other, each in its own.
pub fn small_simple(p: &Palette) -> Div {
    let dark = p.bg.l < 0.5;
    let column = |colour: u32, said: [(u32, f32, f32); 2]| {
        let page = p.page_of(rgb(colour).into(), dark);
        let line = p.bar_of(rgb(colour).into(), dark);
        let said = said.into_iter().enumerate().map(|(n, (colour, name, words))| {
            let row = div().absolute().left(px(12.)).top(px(52. + 36. * n as f32)).child(spot(0., 0., colour));
            row.child(bar(34., 3., name, 6., page.bright)).child(bar(34., 15., words, 6., page.muted))
        });
        div()
            .relative()
            .flex_1()
            .h_full()
            .overflow_hidden()
            .bg(page.bg)
            .child(bar(12., 16., 76., 12., page.bright))
            .child(bar(12., 34., 44., 5., page.muted))
            .children(said)
            .child(
                div()
                    .absolute()
                    .left(px(10.))
                    .right(px(10.))
                    .bottom(px(10.))
                    .h(px(28.))
                    .rounded(px(9.))
                    .bg(line.field)
                    .child(bar(10., 11., 70., 6., line.muted)),
            )
    };
    let columns = [
        column(0x0F7C78, [(0xB5493F, 34., 96.), (0x7B4FB8, 42., 70.)]),
        column(0x8E4EC6, [(0x2F66B3, 40., 82.), (0xB5493F, 34., 104.)]),
    ];
    let rail = [0x0F7C78, 0x8E4EC6, 0xB3541E].into_iter().enumerate().map(|(n, colour)| {
        div().absolute().left(px(8.)).top(px(12. + 28. * n as f32)).size(px(20.)).rounded(px(6.)).bg(rgb(colour))
    });
    div()
        .h(px(PICTURE))
        .flex()
        .gap(px(2.))
        .rounded(px(16.))
        .overflow_hidden()
        .bg(p.rail)
        .child(div().relative().flex_none().w(px(34.)).h_full().children(rail))
        .children(columns)
}

/// The themes to choose from, for the settings.
pub fn chooser(app: &Entity<Earlybird>, cx: &App) -> Div {
    let p = palette(cx);
    let (chosen, own) = {
        let app = app.read(cx);
        (app.look.id.clone(), app.looks.clone())
    };
    let ready = theme::ready_made().into_iter().map(|look| (look, false));
    // Our own first, the newest at the top.
    let tiles = own.into_iter().rev().map(|look| (look, true)).chain(ready).enumerate().map(|(n, (look, own))| {
        let on = look.id == chosen;
        let name = div()
            .flex()
            .items_center()
            .gap_2()
            .text_color(p.bright)
            .child(settings::ring(on, cx))
            .child(div().flex_1().min_w_0().truncate().child(look.name.clone()));
        let choose = {
            let (app, look) = (app.clone(), look.clone());
            Button::new(("look", n))
                .ghost()
                .selected(on)
                .accessibility_label(look.name.clone())
                .w_full()
                .h_auto()
                .p(px(6.))
                .rounded(px(8.))
                .border_2()
                .border_color(if on { p.accent } else { p.border })
                .bg(p.surface)
                .cursor_pointer()
                .child(
                    div().w_full().flex().flex_col().gap_2().child(miniature(&look.palette)).child(name.px_1().pb_1()),
                )
                .on_click(move |_, window, cx| {
                    app.update(cx, |app, cx| app.use_look(look.clone(), window, cx));
                })
        };
        let tool = |id: &'static str, icon, verb: &str| {
            let label = format!("{verb} {}", look.name);
            Button::new((id, n)).icon(Icon::new(icon)).ghost().small().tooltip(label.clone()).accessibility_label(label)
        };
        let tools = own.then(|| {
            let [edited, sent, dropped] = [look.clone(), look.clone(), look.clone()];
            let [first, second, third] = [app.clone(), app.clone(), app.clone()];
            div()
                .flex()
                .justify_end()
                .child(tool("edit-look", IconName::Pencil, "Change").on_click(move |_, window, cx| {
                    first.update(cx, |app, cx| edit(app, Some(edited.clone()), window, cx));
                }))
                .child(tool("send-look", IconName::Save, "Save a file of").on_click(move |_, window, cx| {
                    let look = &sent;
                    second.update(cx, |_, cx| {
                        files::keep(&look.name, "earlybird-theme", look.write().into_bytes(), window, cx);
                    });
                }))
                .child(tool("drop-look", IconName::Trash, "Delete").on_click(move |_, window, cx| {
                    third.update(cx, |app, cx| app.drop_look(&dropped.id, window, cx));
                }))
        });
        div().w(px(172.)).flex().flex_col().child(choose).children(tools)
    });
    let (maker, opener) = (app.clone(), app.clone());
    // Above the themes, where they stay in sight however many there are.
    let buttons = div()
        .flex()
        .gap_2()
        .child(
            Button::new("make-look")
                .icon(Icon::new(IconName::Palette))
                .label("Make your own")
                .on_click(move |_, window, cx| maker.update(cx, |app, cx| edit(app, None, window, cx))),
        )
        .child(
            Button::new("open-look")
                .label("Open a theme file")
                .on_click(move |_, window, cx| opener.update(cx, |app, cx| app.open_look(window, cx))),
        );
    div().flex().flex_col().gap_3().child(buttons).child(div().flex().flex_wrap().gap_3().children(tiles))
}

/// Making a theme, or changing one. The whole window shows how it looks meanwhile.
struct Editor {
    app: Entity<Earlybird>,
    look: Look,
    name: Entity<InputState>,
    pickers: Vec<Entity<ColorPickerState>>,
    problem: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

/// Dresses the app in a theme, chosen or not.
fn show(look: &Look, cx: &mut App) {
    design::apply(Design::Simple, look.dark, look, cx);
}

fn edit(app: &mut Earlybird, look: Option<Look>, window: &mut Window, cx: &mut Context<Earlybird>) {
    let look = look.unwrap_or_else(|| Look { id: new_id(), name: String::new(), ..app.look.clone() });
    show(&look, cx);
    let app = cx.entity();
    let editor = cx.new(|cx| Editor::new(app, look, window, cx));
    window.open_dialog(cx, move |dialog, _, _| dialog.title("Your theme").w(px(640.)).child(editor.clone()));
}

impl Editor {
    fn new(app: Entity<Earlybird>, mut look: Look, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).default_value(look.name.clone()).placeholder("Its name"));
        crate::dialogs::focus_later(&name, window, cx);
        let mut subscriptions = vec![
            cx.subscribe(&name, |this, name, event, cx| {
                if let InputEvent::Change = event {
                    (this.look.name, this.problem) = (name.read(cx).value().trim().to_owned(), None);
                    cx.notify();
                }
            }),
            // Closed without saving: back to how it was. After saving, that is the new one.
            cx.on_release(|this, cx| {
                let look = this.app.read(cx).look.clone();
                show(&look, cx);
            }),
        ];
        let mut pickers = Vec::new();
        for (part, _) in Palette::PARTS {
            let now = look.palette.part(part).copied().unwrap_or_default();
            let picker = cx.new(|cx| ColorPickerState::new(window, cx).default_value(now));
            subscriptions.push(cx.subscribe(&picker, move |this, _, event, cx| {
                let ColorPickerEvent::Change(colour) = event;
                if let Some(colour) = colour {
                    this.look.set(part, *colour);
                    this.show(cx);
                }
            }));
            pickers.push(picker);
        }
        Self { app, look, name, pickers, problem: None, _subscriptions: subscriptions }
    }

    fn show(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        show(&self.look, cx);
        self.app.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let look = self.look.clone();
        let kept = self.app.update(cx, |app, cx| app.keep_look(look, window, cx));
        match kept {
            Ok(()) => window.close_dialog(cx),
            Err(error) => self.problem = Some(format!("Not yet: {error:#}.").into()),
        }
        cx.notify();
    }
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let pickers = Palette::PARTS.iter().zip(&self.pickers).enumerate().map(|(n, ((_, label), picker))| {
            let opened = picker.clone();
            let words = div()
                .id(("colour", n))
                .aria_label(*label)
                .role(Role::Button)
                .test_support()
                .flex_1()
                .cursor_pointer()
                .reachable(cx)
                .text_color(p.text)
                .child(*label)
                .on_click(move |_, _, cx| opened.update(cx, |picker, cx| picker.set_open(true, cx)));
            div()
                .w(px(284.))
                .h(px(34.))
                .flex()
                .items_center()
                .gap_3()
                .child(ColorPicker::new(picker).small().accessibility_label(*label))
                .child(words)
        });
        let kind = |id: &'static str, label: &'static str, dark: bool| {
            let on = self.look.dark == dark;
            Button::new(id).label(label).small().selected(on).when(on, |this| this.primary()).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.look.dark = dark;
                    this.show(cx);
                },
            ))
        };
        let warning = self.look.hard_to_read().map(|what| SharedString::from(format!("Hard to read: {what}.")));
        let said = self.problem.clone().or(warning).map(|text| {
            div().id("look-problem").aria_label(text.clone()).test_support().text_color(p.danger).child(text)
        });
        let height = px(320.).min(window.viewport_size().height - px(330.));
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div().flex().gap_4().child(div().w(px(200.)).flex_none().child(miniature(&self.look.palette))).child(
                    div().flex_1().min_w_0().flex().flex_col().gap_3().child(Input::new(&self.name)).child(
                        div().flex().gap_2().child(kind("dark-kind", "A dark theme", true)).child(kind(
                            "light-kind",
                            "A light theme",
                            false,
                        )),
                    ),
                ),
            )
            .child(small_heading("EVERY COLOUR", cx))
            .child(div().id("colours").h(height).overflow_y_scroll().flex().flex_wrap().gap_x_2().children(pickers))
            .children(said)
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("cancel").ghost().label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("keep-look")
                            .primary()
                            .label("Save and use it")
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            )
    }
}
