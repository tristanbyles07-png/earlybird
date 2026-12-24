//! The settings: what there is to set at the left, and the part that is open beside it.

use earlybird_core::Key;
use earlybird_net::Reach;
use earlybird_voice::DeviceInfo;
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, Selectable, Sizable, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::{BACKED_UP, Earlybird};
use crate::format::{day_label, hex, local};
use crate::profile::{card, small_heading};
use crate::theme::palette;
use crate::{chimes, dialogs, files, theme, voice};

/// How large the window is, if there is room for it.
const SIZE: (f32, f32) = (820., 580.);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Profile,
    Look,
    Voice,
    Sounds,
    Identity,
    Files,
    Network,
    Keys,
}

impl Section {
    const ALL: [(Self, IconName, &'static str); 8] = [
        (Self::Profile, IconName::CircleUserRound, "Profile"),
        (Self::Look, IconName::Palette, "Look"),
        (Self::Voice, IconName::Mic, "Voice and screen"),
        (Self::Sounds, IconName::Bell, "Sounds"),
        (Self::Identity, IconName::KeyRound, "Identity and backup"),
        (Self::Files, IconName::Folder, "Shared files"),
        (Self::Network, IconName::Globe, "Network and data"),
        (Self::Keys, IconName::Keyboard, "Keyboard shortcuts"),
    ];
}

const SHORTCUTS: [(&str, &str); 9] = [
    ("Ctrl+K", "Jump to a server or channel"),
    ("Alt+↑   Alt+↓", "Channel above or below"),
    ("↑ in an empty box", "Edit your last message"),
    ("Esc", "Stop replying or editing"),
    ("Ctrl+U", "Show or hide members"),
    ("Ctrl+Shift+M", "Mute or unmute"),
    ("Ctrl+Shift+D", "Deafen or undeafen"),
    ("Ctrl+Shift+S", "Share your screen, or stop"),
    ("Ctrl+,", "Settings"),
];

pub struct Settings {
    app: Entity<Earlybird>,
    me: Key,
    open: Section,
    /// Microphones and speakers, looked up once they are wanted.
    devices: Option<[Vec<DeviceInfo>; 2]>,
}

/// Opens the settings at `section`, or where they start.
pub fn open(app: &mut Earlybird, section: Option<Section>, window: &mut Window, cx: &mut Context<Earlybird>) {
    let (entity, me) = (cx.entity(), app.client.node().me());
    let settings = cx.new(|_| {
        let mut settings = Settings { app: entity, me, open: Section::Profile, devices: None };
        settings.show(section.unwrap_or(Section::Profile));
        settings
    });
    window.open_dialog(cx, move |dialog, window, _| {
        let height = px(SIZE.1).min(window.viewport_size().height - px(48.));
        dialog.p_0().w(px(SIZE.0)).centered().child(div().h(height).child(settings.clone()))
    });
}

fn part(heading: &'static str, cx: &App) -> Div {
    div().flex().flex_col().gap_2().child(small_heading(heading, cx))
}

fn note(text: impl Into<SharedString>, cx: &App) -> Div {
    div().text_size(px(13.)).line_height(px(19.)).text_color(palette(cx).secondary).child(text.into())
}

/// The ring beside things to choose from, filled for the one chosen.
fn ring(on: bool, cx: &App) -> Div {
    let p = palette(cx);
    div()
        .flex_none()
        .size(px(18.))
        .rounded_full()
        .border_2()
        .border_color(if on { p.accent } else { p.muted })
        .flex()
        .items_center()
        .justify_center()
        .when(on, |this| this.child(div().size(px(8.)).rounded_full().bg(p.accent)))
}

/// The window in small, in the colours of one of the themes.
fn miniature(dark: bool) -> Div {
    let p = theme::of(dark);
    let line = |width: f32, colour: Hsla| div().flex_none().w(px(width)).h(px(5.)).rounded_full().bg(colour);
    let dot = |colour: Hsla| div().flex_none().size(px(12.)).rounded_full().bg(colour);
    let message = |photo: Hsla, words: f32| {
        let words = div().flex().flex_col().gap(px(4.)).child(line(26., p.bright)).child(line(words, p.muted));
        div().flex().gap(px(6.)).child(dot(photo)).child(words)
    };
    let column = |colour: Hsla| div().h_full().flex().flex_col().gap(px(8.)).py(px(9.)).bg(colour);
    div()
        .w_full()
        .h(px(112.))
        .flex()
        .child(column(p.rail).w(px(24.)).items_center().rounded_l(px(6.)).child(dot(p.accent)).child(dot(p.field)))
        .child(
            column(p.sidebar)
                .w(px(56.))
                .px(px(8.))
                .child(line(26., p.muted))
                .child(line(38., p.bright))
                .child(line(32., p.muted)),
        )
        .child(
            column(p.bg)
                .flex_1()
                .px(px(9.))
                .justify_end()
                .rounded_r(px(6.))
                .child(message(p.online, 70.))
                .child(message(p.accent, 48.))
                .child(div().w_full().h(px(14.)).rounded(px(4.)).bg(p.field)),
        )
}

/// One of a few things to choose from. The one chosen stands out.
fn choice(id: impl Into<ElementId>, label: &'static str, on: bool, cx: &App) -> Button {
    Button::new(id).label(label).selected(on).when(on, |this| this.primary().bg(palette(cx).accent))
}

impl Settings {
    fn show(&mut self, section: Section) {
        self.open = section;
        if section == Section::Voice && self.devices.is_none() {
            self.devices = Some([earlybird_voice::input_devices(), earlybird_voice::output_devices()]);
        }
    }

    /// Does something in the app itself.
    fn act<R>(
        &self,
        act: impl FnOnce(&mut Earlybird, &mut Window, &mut Context<Earlybird>) -> R,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> R {
        cx.notify();
        self.app.update(cx, |app, cx| act(app, window, cx))
    }

    fn profile(&self, cx: &mut Context<Self>) -> Div {
        let me = self.me;
        let card = self.app.update(cx, |app, cx| card(app, me, None, None, cx));
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(note("Your name, photo and banner, as your friends see them.", cx))
            .child(div().w(px(340.)).rounded(px(8.)).bg(palette(cx).panel).child(card))
    }

    fn look(&self, cx: &mut Context<Self>) -> Div {
        let (dark, always) = {
            let app = self.app.read(cx);
            (app.dark, app.always_move)
        };
        let p = palette(cx);
        let theme = |label: &'static str, value: bool| {
            let on = dark == value;
            let name = div().flex().items_center().gap_2().text_color(p.bright).child(ring(on, cx)).child(label);
            Button::new(label)
                .ghost()
                .selected(on)
                .accessibility_label(label)
                .w(px(220.))
                .h_auto()
                .p(px(6.))
                .rounded(px(8.))
                .border_2()
                .border_color(if on { p.accent } else { p.border })
                .bg(p.surface)
                .cursor_pointer()
                .child(div().w_full().flex().flex_col().gap_2().child(miniature(value)).child(name.px_1().pb_1()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(|app, window, cx| app.set_dark(value, window, cx), window, cx);
                }))
        };
        let motion = |id: &'static str, label: &'static str, on: bool, value: bool| {
            choice(id, label, on, cx).on_click(cx.listener(move |this, _, window, cx| {
                this.act(|app, window, cx| app.set_always_move(value, window, cx), window, cx);
            }))
        };
        let themes = [theme("Dark", true), theme("Light", false)];
        let motions =
            [motion("when-pointed", "When pointed at", !always, false), motion("always-move", "Always", always, true)];
        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(part("THEME", cx).child(div().flex().flex_wrap().gap_3().children(themes)))
            .child(
                part("PLAY GIF PHOTOS", cx)
                    .child(div().flex().gap_2().children(motions))
                    .child(note("In lists and messages. On a profile they always play.", cx)),
            )
    }

    fn voice(&self, cx: &mut Context<Self>) -> Div {
        let p = palette(cx);
        let chosen = {
            let app = self.app.read(cx);
            let node = app.client.node();
            [voice::INPUT, voice::OUTPUT].map(|key| node.setting(key).unwrap_or_default())
        };
        let mut page = div().flex().flex_col().gap_6();
        let kinds = [("MICROPHONE", voice::INPUT), ("SPEAKERS", voice::OUTPUT)];
        for ((heading, key), (found, chosen)) in kinds.into_iter().zip(self.devices.iter().flatten().zip(chosen)) {
            let choices = std::iter::once((String::new(), "System default".to_owned()))
                .chain(found.iter().map(|d| (d.id.clone(), d.name.clone())));
            let mut list = part(heading, cx);
            for (n, (id, name)) in choices.enumerate() {
                let on = id == chosen;
                list = list.child(
                    Button::new((heading, n))
                        .accessibility_label(name.clone())
                        .w_full()
                        .bg(if on { p.active } else { p.surface })
                        .cursor_pointer()
                        .child(ring(on, cx))
                        .child(div().flex_1().min_w_0().truncate().child(name))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.act(|app, window, cx| app.choose_device(key, &id, window, cx), window, cx);
                        })),
                );
            }
            page = page.child(list);
        }
        page.child(note(
            "Sound and shared screens go straight to the people in a channel, encrypted on the way. \
             Nothing is recorded.",
            cx,
        ))
    }

    fn sounds(&self, cx: &mut Context<Self>) -> Div {
        let now = chimes::volume(&self.app.read(cx).client.node());
        let volumes = chimes::VOLUMES.map(|(level, label)| {
            choice(("sounds", level as usize), label, level == now, cx)
                .accessibility_label(format!("Sounds: {label}"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(|app, window, cx| app.choose_volume(level, window, cx), window, cx);
                }))
        });
        part("VOICE CHANNEL SOUNDS", cx)
            .child(div().flex().gap_2().children(volumes))
            .child(note("For someone joining or leaving your voice channel, or going live.", cx))
    }

    fn identity(&self, cx: &mut Context<Self>) -> Div {
        let p = palette(cx);
        let backed_up = self.app.read(cx).client.node().setting(BACKED_UP).and_then(|at| at.parse().ok());
        let backup = match backed_up {
            Some(at) => format!("Last backed up: {}.", day_label(local(at).date_naive())),
            None => "It has no backup: if you lose this PC or reinstall Windows, nobody can give it back.".to_owned(),
        };
        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(
                part("KEY FINGERPRINT", cx)
                    .child(
                        div().font_family("Consolas").text_size(px(13.)).text_color(p.text).child(hex(&self.me[..16])),
                    )
                    .child(note(
                        "Who you are is a key, not an account. Windows encrypts it, for your account on this PC only.",
                        cx,
                    )),
            )
            .child(part("BACKUP", cx).child(note(backup, cx)).child(div().flex().child(
                Button::new("back-up").primary().label("Back up identity").on_click(cx.listener(
                    |this, _, window, cx| {
                        window.close_dialog(cx);
                        this.act(|_, window, cx| dialogs::back_up(window, cx), window, cx);
                    },
                )),
            )))
    }

    fn files(&self, cx: &mut Context<Self>) -> Div {
        let [shares, downloads] = self.app.update(cx, |app, cx| files::overview(app, cx));
        let list = |heading, empty: &'static str, cards: Vec<AnyElement>, cx: &App| {
            let none = cards.is_empty().then(|| note(empty, cx));
            part(heading, cx).children(none).children(cards)
        };
        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(list("DOWNLOADS", "Folders and files you download from friends show up here.", downloads, cx))
            .child(list(
                "SHARED FROM THIS PC",
                "Nothing yet. Use the + beside the message box, or drop a folder on a chat.",
                shares,
                cx,
            ))
    }

    fn network(&self, cx: &mut Context<Self>) -> Div {
        let (reach, folder) = {
            let app = self.app.read(cx);
            (app.reach, app.data_dir.display().to_string())
        };
        let network = match reach {
            Reach::Internet => {
                "Public relays and address lookup run by the makers of iroh help computers find each other. \
                 Messages are encrypted between computers: a relay sees who connects and when, not what is said. \
                 People you connect to can see your IP address."
            }
            Reach::ThisComputer => "Local test mode: only copies on this computer can connect.",
        };
        div().flex().flex_col().gap_6().child(part("NETWORK", cx).child(note(network, cx))).child(
            part("DATA FOLDER", cx)
                .child(note(folder, cx))
                .child(note("Messages and pictures in it are not encrypted.", cx)),
        )
    }

    fn keys(cx: &App) -> Div {
        let p = palette(cx);
        let rows = SHORTCUTS.iter().map(|(keys, what)| {
            div()
                .py_2()
                .flex()
                .items_center()
                .border_b_1()
                .border_color(p.border)
                .child(div().flex_1().child(*what))
                .child(
                    div()
                        .flex_none()
                        .px_2()
                        .py(px(2.))
                        .rounded(px(4.))
                        .bg(p.surface)
                        .text_size(px(12.))
                        .text_color(p.secondary)
                        .child(*keys),
                )
        });
        div().flex().flex_col().children(rows)
    }
}

impl Render for Settings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let sections = Section::ALL.map(|(section, icon, name)| {
            Button::new(name)
                .ghost()
                .w_full()
                .selected(section == self.open)
                .when(section == self.open, |this| this.bg(p.active))
                .accessibility_label(name)
                .cursor_pointer()
                .child(Icon::new(icon).small().text_color(p.secondary))
                .child(div().flex_1().child(name))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.show(section);
                    cx.notify();
                }))
        });
        let title = Section::ALL.iter().find(|(section, ..)| *section == self.open).map_or("", |(.., name)| name);
        let page = match self.open {
            Section::Profile => self.profile(cx),
            Section::Look => self.look(cx),
            Section::Voice => self.voice(cx),
            Section::Sounds => self.sounds(cx),
            Section::Identity => self.identity(cx),
            Section::Files => self.files(cx),
            Section::Network => self.network(cx),
            Section::Keys => Self::keys(cx),
        };
        div()
            .size_full()
            .flex()
            .child(
                div()
                    .w(px(220.))
                    .flex_none()
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .rounded_l(px(8.))
                    .bg(p.sidebar)
                    .child(div().px_2().pt_1().pb_2().child(small_heading("SETTINGS", cx)))
                    .children(sections)
                    .child(div().flex_1())
                    .child(
                        div()
                            .px_2()
                            .text_size(px(11.))
                            .text_color(p.muted)
                            .child(concat!("Earlybird ", env!("CARGO_PKG_VERSION"))),
                    ),
            )
            .child(
                div()
                    // Each part starts at its own top.
                    .id(("section", self.open as usize))
                    .aria_label(format!("Settings: {title}"))
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .p_6()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(div().text_size(px(20.)).font_weight(FontWeight::BOLD).text_color(p.bright).child(title))
                    .child(page),
            )
    }
}
