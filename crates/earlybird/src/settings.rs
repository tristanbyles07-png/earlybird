//! The settings of the app, each on a page of its own.

use std::rc::Rc;
use std::time::Duration;

use earlybird_core::Key;
use earlybird_net::Reach;
use earlybird_voice::{DeviceInfo, Noise, keys};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Icon, Selectable};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::{BACKED_UP, Earlybird};
use crate::birds::maker::{DOT, ringed, rings, row_of};
use crate::design::{Design, Light, quietly};
use crate::ease::Reachable;
use crate::ease::{self, Ease};
use crate::format::{day_label, hex, local};
use crate::notices::Messages;
use crate::pages::{self, boxed, head, note, part};
use crate::skies::ours::{self, Ours};
use crate::skies::view::View;
use crate::soundcheck::{self, Gauge};
use crate::theme::palette;
use crate::update::{self, News};
use crate::{binds, chimes, dialogs, files, install, looks, mood, notices, skies, sounds, tray, voice};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    You,
    Bird,
    Look,
    Ease,
    Voice,
    Sounds,
    Away,
    Identity,
    Files,
    Network,
    Updates,
    Keys,
}

impl Section {
    pub const ALL: [(Self, IconName, &'static str); 12] = [
        (Self::You, IconName::CircleUserRound, "You"),
        (Self::Bird, IconName::Bird, "Your bird"),
        (Self::Look, IconName::Palette, "Look"),
        (Self::Ease, IconName::Accessibility, "Ease of use"),
        (Self::Voice, IconName::Mic, "Voice and screen"),
        (Self::Sounds, IconName::Bell, "Sounds"),
        (Self::Away, IconName::Moon, "While you are away"),
        (Self::Identity, IconName::KeyRound, "Identity and backup"),
        (Self::Files, IconName::Folder, "Shared files"),
        (Self::Network, IconName::Globe, "Privacy and network"),
        (Self::Updates, IconName::Download, "Updates"),
        (Self::Keys, IconName::Keyboard, "Key binds"),
    ];
}

pub struct Settings {
    app: Entity<Earlybird>,
    me: Key,
    open: Section,
    /// Where one speaks and listens.
    voice: Option<VoiceParts>,
    /// How large everything is, and could be on this screen.
    sizes: (u32, u32),
    /// Whether Windows holds our notifications back.
    held_back: bool,
    /// Mixes a colour for our own messages.
    mixer: Option<(Entity<ColorPickerState>, Subscription)>,
    keys: Option<Entity<binds::Page>>,
    /// Draws how far an update is.
    _updates: Subscription,
}

struct VoiceParts {
    /// What the microphone and the speakers in use are called.
    names: [SharedString; 2],
    gauge: Entity<Gauge>,
    /// Waits for the key that is to be held to talk.
    picking: Option<(Task<()>, Rc<()>)>,
}

/// Microphones first, and then speakers.
const DEVICES: [(&str, &str); 2] = [("MICROPHONE", voice::INPUT), ("HEADPHONES OR SPEAKERS", voice::OUTPUT)];
const DEFAULT: &str = "System default";

/// How wide a page of settings is at the most.
const WIDEST: f32 = 860.;
/// What is between the two lists of devices.
const BETWEEN: f32 = 16.;
/// How much of a list shows before one scrolls, in lines of text: it ends in the middle of one, so one sees that it
/// goes on.
const IN_SIGHT: f32 = 13.3;

/// What the device in use is called. While the one chosen is not plugged in, that is the usual one.
fn in_use(chosen: &str, found: &[DeviceInfo]) -> String {
    match found.iter().find(|device| device.id == chosen) {
        Some(device) => device.name.clone(),
        None if chosen.is_empty() => DEFAULT.to_owned(),
        None => format!("{DEFAULT}, as yours is not plugged in"),
    }
}

/// The page itself.
pub fn page(app: &Earlybird, section: Section, window: &mut Window, cx: &mut Context<Earlybird>) -> AnyView {
    let (entity, me) = (cx.entity(), app.client.node().me());
    let (updates, ours) = (app.updates.clone(), app.ours);
    let voice = (section == Section::Voice).then(|| {
        let chosen = |key| app.client.node().setting(key).unwrap_or_default();
        let names = DEVICES.map(|(_, key)| in_use(&chosen(key), &voice::devices(key)).into());
        VoiceParts { names, gauge: soundcheck::gauge(app, window, cx), picking: None }
    });
    let keys = (section == Section::Keys).then(|| binds::page(entity.clone(), cx));
    let settings = cx.new(|cx| {
        let updates = cx.observe(&updates, |_, _, cx| cx.notify());
        let held_back = section == Section::Away && notices::are_held_back();
        let mixer = (section == Section::Look).then(|| mixer(ours, window, cx));
        Settings { app: entity, me, open: section, voice, sizes: (100, 100), held_back, mixer, keys, _updates: updates }
    });
    settings.into()
}

fn mixer(ours: Ours, window: &mut Window, cx: &mut Context<Settings>) -> (Entity<ColorPickerState>, Subscription) {
    let Ours::Plain(now) = ours else { return mixer(Ours::Plain(ours::PLAIN[0].1), window, cx) };
    let state = cx.new(|cx| ColorPickerState::new(window, cx).default_value(rgb(now)));
    let changes = cx.subscribe_in(&state, window, |this, _, event, window, cx| {
        let ColorPickerEvent::Change(colour) = event;
        if let Some(colour) = *colour {
            this.act(|app, window, cx| app.use_ours(Ours::mixed(colour), window, cx), window, cx);
        }
    });
    (state, changes)
}

/// The ring beside things to choose from, filled for the one chosen.
pub fn ring(on: bool, cx: &App) -> Div {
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

/// One of a few things to choose from. The one chosen stands out.
pub fn choice(id: impl Into<ElementId>, label: &'static str, on: bool, cx: &App) -> Button {
    Button::new(id).label(label).selected(on).when(on, |this| this.primary().bg(palette(cx).accent))
}

impl Settings {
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

    /// One of the two designs, with a little picture of it.
    fn design_card(&self, design: Design, on: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = palette(cx);
        let (name, about) = match design {
            Design::Skies => ("Skies", "Every server has a view, and people in voice sit on its wire."),
            Design::Simple => {
                ("Simple", "One conversation at a time or several side by side, and what is new when you come home.")
            }
        };
        let picture = self.app.update(cx, |app, cx| match design {
            Design::Skies => looks::small_skies(app, cx),
            Design::Simple => looks::small_simple(&app.look.palette),
        });
        let words = div()
            .flex_1()
            .min_w_0()
            .child(div().text_size(px(18.)).font_weight(FontWeight::BOLD).text_color(p.bright).child(name))
            .child(div().text_color(p.secondary).child(about));
        // The ring is around the card, with some room between them.
        div()
            .id(name)
            .aria_label(format!("{name}{}", if on { ", in use" } else { "" }))
            .test_support()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .p(px(3.))
            .rounded(px(29.))
            .border_2()
            .border_color(if on { p.bright } else { transparent_black() })
            .cursor_pointer()
            .reachable(cx)
            .hover(|s| s.opacity(0.94))
            .child(
                // As high as the one beside it, whose words may take more lines.
                boxed(cx).flex_1().rounded(px(24.)).p(px(10.)).child(picture).child(
                    div().px_2().pt(px(14.)).pb_2().flex().items_center().gap_4().child(words).child(ring(on, cx)),
                ),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.act(|app, window, cx| app.use_design(design, window, cx), window, cx);
            }))
    }

    fn look(&self, cx: &mut Context<Self>) -> Div {
        let (design, light, always) = {
            let app = self.app.read(cx);
            (app.design, app.light, app.always_move)
        };
        let cards = [Design::Skies, Design::Simple].map(|one| self.design_card(one, one == design, cx));
        let colours = match design {
            Design::Skies => {
                let lights = [(Light::Night, "Night"), (Light::Day, "Day"), (Light::Windows, "As Windows does")];
                let lights = lights.map(|(one, label)| {
                    let button = choice(("light", one as usize), label, one == light, cx);
                    button.accessibility_label(format!("Light: {label}")).on_click(cx.listener(
                        move |this, _, window, cx| {
                            this.act(|app, window, cx| app.use_light(one, window, cx), window, cx);
                        },
                    ))
                });
                let light = part("LIGHT", cx).child(div().flex().gap_2().children(lights));
                div().flex().flex_col().gap_6().child(light).child(self.own_messages(cx))
            }
            Design::Simple => div()
                .flex()
                .flex_col()
                .gap_6()
                .child(part("THEME", cx).child(looks::chooser(&self.app, cx)))
                .child(self.simple(cx)),
        };
        let motion = |id: &'static str, label: &'static str, on: bool, value: bool| {
            choice(id, label, on, cx).on_click(cx.listener(move |this, _, window, cx| {
                this.act(|app, window, cx| app.set_always_move(value, window, cx), window, cx);
            }))
        };
        let motions =
            [motion("when-pointed", "When pointed at", !always, false), motion("always-move", "Always", always, true)];
        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(div().mx(px(-5.)).flex().gap(px(10.)).children(cards))
            .child(colours)
            .child(
                part("PLAY GIF PHOTOS", cx)
                    .child(div().flex().gap_2().children(motions))
                    .child(note("In lists and messages. On a profile they always play.", cx)),
            )
    }

    /// What can be chosen about Simple.
    fn simple(&self, cx: &mut Context<Self>) -> Div {
        type Change = fn(&mut Earlybird, bool, &mut Window, &mut Context<Earlybird>);
        let (kept, colourful) = {
            let simple = &self.app.read(cx).simple;
            (simple.kept, simple.colourful)
        };
        let line = |id: &'static str, label: &'static str, on: bool, about: &'static str, change: Change| {
            let switch = Switch::new(id).checked(on).accessibility_label(label);
            let switch = switch.on_click(cx.listener(move |this, on: &bool, window, cx| {
                let on = *on;
                this.act(|app, window, cx| change(app, on, window, cx), window, cx);
            }));
            let words = div().flex_1().min_w_0().child(div().child(label)).child(note(about, cx));
            div().flex().items_center().gap_4().child(words).child(switch)
        };
        part("CONVERSATIONS", cx)
            .child(line(
                "keep-list",
                "Keep the list of places open",
                kept,
                "Beside every conversation. Without it, one click or Ctrl+B brings it, and so does writing the name of a \
                 place.",
                Earlybird::keep_list,
            ))
            .child(line(
                "server-colours",
                "Every server in its own colour",
                colourful,
                "Without it, conversations have the colours of the theme.",
                Earlybird::use_colours,
            ))
    }

    fn ease(&self, cx: &mut Context<Self>) -> Div {
        let now = *cx.global::<Ease>();
        let (shown, room) = self.sizes;
        let sizes = ease::SIZES.map(|size| {
            choice(("size", size as usize), "", size == shown, cx)
                .label(format!("{size} %"))
                .disabled(size > room)
                .accessibility_label(format!("Size: {size} percent"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(|app, window, cx| app.use_size(size, window, cx), window, cx);
                }))
        });
        let about = if room < ease::SIZES[ease::SIZES.len() - 1] {
            "Text, pictures and buttons. Ctrl++ and Ctrl+− do it anywhere. There is no room on this screen for the \
             largest ones."
        } else {
            "Text, pictures and buttons. There are keys for it too."
        };
        let size = part("SIZE", cx).child(div().flex().flex_wrap().gap_2().children(sizes)).child(note(about, cx));
        type Change = fn(&mut Earlybird, bool, &mut Window, &mut Context<Earlybird>);
        let line = |id: &'static str, label: &'static str, on: bool, about: &'static str, change: Change| {
            let switch = Switch::new(id).checked(on).accessibility_label(label);
            let switch = switch.on_click(cx.listener(move |this, on: &bool, window, cx| {
                let on = *on;
                this.act(|app, window, cx| change(app, on, window, cx), window, cx);
            }));
            let words = div().flex_1().min_w_0().child(div().child(label)).child(note(about, cx));
            div().flex().items_center().gap_4().child(words).child(switch)
        };
        let seeing = part("SEEING", cx)
            .child(line(
                "stronger-contrast",
                "Stronger contrast",
                now.strong,
                "Words, lines and buttons stand out more, and no view shows through behind them.",
                Earlybird::use_strong,
            ))
            .child(line(
                "less-motion",
                "Less motion",
                now.calm,
                "Nothing slides or grows, and GIFs stay still.",
                Earlybird::use_calm,
            ))
            .child(note("Until you change them, all three are as you have set them in Windows.", cx));
        let button = Button::new("to-shortcuts").label("All keys, and changing them").on_click(cx.listener(
            |this, _, window, cx| {
                let there = pages::Place::App(Section::Keys);
                this.act(|app, window, cx| app.open_page(there, window, cx), window, cx);
            },
        ));
        let keys = part("WITHOUT A MOUSE", cx)
            .child(note(
                "Tab goes to the next thing to click, and Enter clicks it. F6 goes from one part of the window to the \
                 next, and the arrow keys from message to message.",
                cx,
            ))
            .child(div().flex().child(button));
        div().flex().flex_col().gap_6().child(size).child(seeing).child(keys)
    }

    /// What lies behind the messages we send, with one to see it on.
    fn own_messages(&self, cx: &mut Context<Self>) -> Div {
        let p = palette(cx);
        let (chosen, here) = {
            let app = self.app.read(cx);
            (app.ours, app.server.map_or(View::City, |id| skies::view_of(app, &id)))
        };
        let cell = |ours: Ours, cx: &mut Context<Self>| {
            let icon = Icon::new(IconName::Mountain).size(px(20.)).text_color(white());
            let inside = div()
                .size(px(DOT))
                .rounded_full()
                .bg(ours.behind(here))
                // Some are as dark as the page, or as bright.
                .border_1()
                .border_color(p.muted.opacity(0.45))
                .flex()
                .items_center()
                .justify_center()
                .children((ours == Ours::Here).then_some(icon));
            let label = format!("Your messages: {}", ours.name());
            ringed(SharedString::from(label.clone()), label, ours == chosen, DOT / 2., cx)
                .test_support()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(|app, window, cx| app.use_ours(ours, window, cx), window, cx);
                    // So that mixing goes on from there.
                    if let (Ours::Plain(colour), Some((mixer, _))) = (ours, &this.mixer) {
                        mixer.update(cx, |mixer, cx| mixer.set_value(rgb(colour), window, cx));
                    }
                }))
                .child(inside)
        };
        let blends: Vec<_> =
            std::iter::once(Ours::Here).chain(View::ALL.map(Ours::Blend)).map(|ours| cell(ours, cx)).collect();
        let plain: Vec<_> = ours::PLAIN.iter().map(|(_, colour)| cell(Ours::Plain(*colour), cx)).collect();
        let is_plain = matches!(chosen, Ours::Plain(_));
        let named = |on: bool| on.then(|| chosen.name());
        let mix = self.mixer.as_ref().map(|(mixer, _)| {
            let opened = mixer.clone();
            let open = Button::new("mix").label("Mix your own").on_click(move |_, _, cx| {
                opened.update(cx, |mixer, cx| mixer.set_open(true, cx));
            });
            let picker = ColorPicker::new(mixer).accessibility_label("The colour you mix");
            div().flex().items_center().gap_3().child(picker).child(open)
        });
        let said = div()
            .max_w(px(420.))
            .px(px(17.))
            .py(px(11.))
            .rounded(px(20.))
            .rounded_br(px(6.))
            .bg(chosen.behind(here))
            .text_color(chosen.ink())
            .child("This is how the messages you send look");
        let shown = boxed(cx).p(px(16.)).flex().justify_end().child(said);
        part("YOUR MESSAGES", cx)
            .child(shown)
            .child(
                div()
                    .pt_2()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(row_of("Two colours", named(!is_plain), cx).child(rings(blends)))
                    .child(row_of("One colour", named(is_plain), cx).child(rings(plain)).children(mix)),
            )
            .child(note("Only you see this. Your friends choose for themselves.", cx))
    }

    fn voice(&self, cx: &mut Context<Self>) -> Div {
        let Some(VoiceParts { names, gauge, .. }) = &self.voice else { return div() };
        let wide = px((pages::room(self.app.read(cx)).min(WIDEST) - BETWEEN) / 2.);
        let lists = [0, 1].map(|which| {
            let list = Self::device_list(which, names[which].clone(), wide, cx);
            part(DEVICES[which].0, cx).w(wide).child(list)
        });
        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(div().flex().gap(px(BETWEEN)).children(lists))
            .child(div().flex().gap(px(BETWEEN)).child(self.when_heard(cx).w(wide)).child(self.noise(cx).w(wide)))
            .child(gauge.clone())
            .child(note(
                "Sound and shared screens go straight to the people in a channel, encrypted on the way. \
                 Nothing is recorded, and what you say in the test stays on this PC.",
                cx,
            ))
    }

    /// The microphone or the speakers in use, and all others in a list that opens below.
    fn device_list(which: usize, name: SharedString, wide: Pixels, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = palette(cx);
        let (heading, key) = DEVICES[which];
        let what = quietly(heading);
        let settings = cx.entity();
        let button = Button::new(key)
            .accessibility_label(format!("{what}: {name}"))
            .w_full()
            .bg(p.surface)
            .cursor_pointer()
            .child(div().flex_1().min_w_0().truncate().child(name))
            .child(Icon::new(IconName::ChevronDown).size(px(18.)).text_color(p.secondary));
        // Looked up whenever it is opened, as something may have been plugged in.
        button.dropdown_menu(move |menu, window, cx| {
            let chosen = settings.read(cx).app.read(cx).client.node().setting(key).unwrap_or_default();
            let usual = DeviceInfo { id: String::new(), name: DEFAULT.to_owned() };
            let menu = menu.min_w(wide).max_w(wide).max_h(window.rem_size() * IN_SIGHT).scrollable(true);
            let menu = menu.accessibility_label(what.clone());
            std::iter::once(usual).chain(voice::devices(key)).fold(menu, |menu, DeviceInfo { id, name }| {
                let settings = settings.clone();
                let item = PopupMenuItem::new(name.clone()).checked(id == chosen);
                menu.item(item.on_click(move |_, window, cx| {
                    settings.update(cx, |this, cx| this.choose_device(which, &id, name.clone(), window, cx));
                }))
            })
        })
    }

    fn choose_device(&mut self, which: usize, id: &str, name: String, window: &mut Window, cx: &mut Context<Self>) {
        self.act(|app, window, cx| app.choose_device(DEVICES[which].1, id, window, cx), window, cx);
        if let Some(voice) = &mut self.voice {
            voice.names[which] = name.into();
            voice.gauge.update(cx, |gauge, cx| gauge.follow_choice(window, cx));
        }
    }

    /// Whether talking is enough to be heard, or a key has to be held.
    fn when_heard(&self, cx: &mut Context<Self>) -> Div {
        let (by_key, key) = voice::key(&self.app.read(cx).client.node());
        let choices = [(false, "When you speak"), (true, "While you hold a key")].map(|(this_one, label)| {
            choice(("heard", usize::from(this_one)), label, this_one == by_key, cx)
                .accessibility_label(format!("You are heard: {label}"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.stop_picking();
                    this.act(|app, window, cx| app.choose_key(this_one, key, window, cx), window, cx);
                }))
        });
        let picking = self.voice.as_ref().is_some_and(|voice| voice.picking.is_some());
        let name = if picking { "Press a key…".to_owned() } else { keys::name(key) };
        let chosen = by_key.then(|| {
            Button::new("key-to-talk")
                .accessibility_label(format!("Key to talk: {name}"))
                .label(name)
                .selected(picking)
                .on_click(cx.listener(|this, _, window, cx| this.pick_key(window, cx)))
        });
        let about = if by_key {
            "Works whichever program is in front, so choose one you do not type with, such as a button on the side of \
             your mouse. The test below hears you without it."
        } else {
            "The microphone opens by itself when you talk."
        };
        part("YOU ARE HEARD", cx)
            .child(div().flex().flex_wrap().items_center().gap_2().children(choices).children(chosen))
            .child(note(about, cx))
    }

    fn stop_picking(&mut self) {
        if let Some(voice) = &mut self.voice {
            voice.picking = None;
        }
    }

    /// Takes the next key that is pressed while this window is in front. Esc, or a second click, keeps the one before.
    fn pick_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let alone = self.app.update(cx, |app, _| app.choosing_key());
        let Some(voice) = &mut self.voice else { return };
        if voice.picking.take().is_some() {
            return cx.notify();
        }
        let held = || if cfg!(feature = "driver") { keys::pretended().into_iter().collect() } else { keys::held() };
        let picks = cx.spawn_in(window, async move |this, cx| {
            // The one that pressed this button may still be down.
            let mut before = held();
            loop {
                cx.background_executor().timer(Duration::from_millis(15)).await;
                let now = held();
                before.retain(|key| now.contains(key));
                let new = now.into_iter().find(|key| !before.contains(key));
                let done = this.update_in(cx, |this, window, cx| {
                    let away = !cfg!(feature = "driver") && (!window.is_window_active() || keys::is_escape_down());
                    if new.is_none() && !away {
                        return false;
                    }
                    if let Some(key) = new.filter(|_| !away) {
                        this.act(|app, window, cx| app.choose_key(true, key, window, cx), window, cx);
                    }
                    cx.notify();
                    true
                });
                if done.unwrap_or(true) {
                    break;
                }
            }
            let _ = this.update(cx, |this, _| this.stop_picking());
        });
        voice.picking = Some((picks, alone));
        cx.notify();
    }

    fn noise(&self, cx: &mut Context<Self>) -> Div {
        let now = voice::noise(&self.app.read(cx).client.node());
        let choices = [(Noise::Off, "Off"), (Noise::Standard, "Standard"), (Noise::Strong, "Strong")];
        let choices = choices.map(|(noise, label)| {
            choice(("noise", noise as usize), label, noise == now, cx)
                .accessibility_label(format!("Noise cancelling: {label}"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(|app, window, cx| app.choose_noise(noise, window, cx), window, cx);
                }))
        });
        let meaning = match now {
            Noise::Off => "The others hear everything around you.",
            Noise::Standard => "Takes out steady noise, such as a fan. Typing and clicks can still be heard.",
            Noise::Strong => {
                "AI on this PC takes out all but voices: typing, clicks, fans, knocking. \
                 You are heard 0.02 seconds later."
            }
        };
        let meaning = div().id("noise-meaning").aria_label(meaning).test_support().child(note(meaning, cx));
        part("NOISE CANCELLING", cx).child(div().flex().gap_2().children(choices)).child(meaning)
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
        let volumes = part("HOW LOUD", cx)
            .child(div().flex().gap_2().children(volumes))
            .child(note("For someone joining or leaving your voice channel, or going live. Only you hear them.", cx));
        let packs = part("SOUNDS", cx).child(sounds::chooser(&self.app, cx));
        div().flex().flex_col().gap_6().child(volumes).child(packs)
    }

    fn away(&self, cx: &mut Context<Self>) -> Div {
        let (messages, words, calls, stays) = {
            let node = self.app.read(cx).client.node();
            (notices::messages(&node), notices::words(&node), notices::calls(&node), tray::stays(&node))
        };
        let kinds = [
            (Messages::All, "all", "All"),
            (Messages::Private, "private", "Private ones and tags"),
            (Messages::None, "none", "None"),
        ];
        let kinds = kinds.map(|(kind, value, label)| {
            choice(("notices", kind as usize), label, kind == messages, cx)
                .accessibility_label(format!("Messages: {label}"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(|app, window, cx| app.choose_notice(notices::MESSAGES, value, window, cx), window, cx);
                }))
        });
        let line = |id: &'static str, label: &'static str, on: bool, about: &'static str, cx: &App| {
            let switch = Switch::new(id).checked(on).accessibility_label(label);
            let words = div().flex_1().min_w_0().child(div().child(label)).child(note(about, cx));
            (switch, words)
        };
        let row = |(switch, words): (Switch, Div)| div().flex().items_center().gap_4().child(words).child(switch);
        let notice = |id, label, on, about, key: &'static str, cx: &mut Context<Self>| {
            let (switch, words) = line(id, label, on, about, cx);
            let switch = switch.on_click(cx.listener(move |this, on: &bool, window, cx| {
                let value = if *on { "on" } else { "off" };
                this.act(|app, window, cx| app.choose_notice(key, value, window, cx), window, cx);
            }));
            row((switch, words))
        };
        let shown = notice(
            "notice-words",
            "Show what was written",
            words,
            "Turned off, a notification only says who wrote. Windows keeps notifications for a while.",
            notices::WORDS,
            cx,
        );
        let called = notice(
            "notice-calls",
            "Say when a call starts",
            calls,
            "When someone joins an empty voice channel on one of your servers.",
            notices::CALLS,
            cx,
        );
        let (switch, words) = line(
            "keep-running",
            "Keep running when the window is closed",
            stays,
            "Earlybird waits by the clock, as a small crow. Right-click it to quit. A call ends when you close the window.",
            cx,
        );
        let switch = switch.on_click(cx.listener(|this, on: &bool, window, cx| {
            this.act(|app, window, cx| app.choose_stays(*on, window, cx), window, cx);
        }));
        let running = part("IN THE BACKGROUND", cx).child(row((switch, words)));
        let running = match install::installed_here() {
            Some(places) => {
                let on = places.starts_with_windows();
                let about = "It starts out of sight, by the clock.";
                let (switch, words) = line("start-with-windows", "Start with Windows", on, about, cx);
                let switch = switch.on_click(cx.listener(move |this, on: &bool, window, cx| {
                    let done = places.start_with_windows(*on);
                    this.act(|app, window, cx| app.report(done, window, cx), window, cx);
                }));
                running.child(row((switch, words)))
            }
            None => running.child(note("Once Earlybird is installed, it can start with Windows too.", cx)),
        };
        let held_back = self.held_back.then(|| {
            div()
                .flex()
                .items_center()
                .gap_4()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(palette(cx).danger)
                        .child("Notifications are turned off in Windows, so none of these show up."),
                )
                .child(
                    Button::new("windows-settings")
                        .label("Open Windows settings")
                        .on_click(|_, _, cx| cx.open_url("ms-settings:notifications")),
                )
        });
        let told = part("WINDOWS NOTIFICATIONS FOR MESSAGES", cx)
            .children(held_back)
            .child(div().flex().gap_2().children(kinds))
            .child(note(
                "Only while you are not in Earlybird. They make no sound. Private messages and tags also pop up in the \
                 window, while you are in another chat.",
                cx,
            ))
            .child(shown)
            .child(called);
        let asleep = self.app.update(cx, |app, cx| mood::asleep_after(app, cx));
        let asleep = part("FALL ASLEEP AFTER A QUIET", cx).child(asleep);
        div().flex().flex_col().gap_6().child(asleep).child(running).child(told).child(self.mailbox(cx))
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
                    |this, _, window, cx| this.act(|_, window, cx| dialogs::back_up(window, cx), window, cx),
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

    /// What friends who are away find when they come back, and what we do.
    fn mailbox(&self, cx: &mut Context<Self>) -> Div {
        type Change = fn(&mut Earlybird, bool) -> anyhow::Result<()>;
        let (there, leaves, fetches) = {
            let client = &self.app.read(cx).client;
            let node = client.node();
            (client.has_mailbox(), node.leaves_mail(), node.fetches_files())
        };
        let line = |id: &'static str, label: &'static str, on: bool, about: &'static str, change: Change| {
            let switch = Switch::new(id).checked(on).accessibility_label(label);
            let switch = switch.on_click(cx.listener(move |this, on: &bool, window, cx| {
                let on = *on;
                let change = |app: &mut Earlybird, window: &mut Window, cx: &mut Context<Earlybird>| {
                    let result = change(app, on);
                    app.report(result, window, cx);
                };
                this.act(change, window, cx);
            }));
            let words = div().flex_1().min_w_0().child(div().child(label)).child(note(about, cx));
            div().flex().items_center().gap_4().child(words).child(switch)
        };
        let leaving = there.then(|| {
            line(
                "leave-mail",
                "Leave things in the mailbox",
                leaves,
                "Friends who are away find there what you said, locked so that only they can read it. Whoever runs the \
                 mailbox sees who leaves something for whom, when and how much.",
                |app, on| app.client.set_leaves_mail(on),
            )
        });
        let fetching = line(
            "fetch-files",
            "Fetch files up to 100 MB by themselves",
            fetches,
            "They wait in Earlybird's own folder, 5 GB at most, until you save them. Nothing opens them.",
            |app, on| app.client.set_fetches_files(on),
        );
        let none = "There is no mailbox for you: friends get what you say once you are both online.";
        let none = (!there).then(|| note(none, cx));
        part("WHILE A FRIEND IS AWAY", cx).children(none).children(leaving).child(fetching)
    }

    /// Whether friends see that we have read what they wrote.
    fn reads(&self, cx: &mut Context<Self>) -> Div {
        let on = self.app.read(cx).client.node().tells_reads();
        let label = "Show who has read a message, and when";
        let switch = Switch::new("tell-reads").checked(on).accessibility_label(label);
        let switch = switch.on_click(cx.listener(|this, on: &bool, window, cx| {
            let on = *on;
            let change = |app: &mut Earlybird, window: &mut Window, cx: &mut Context<Earlybird>| {
                let result = app.client.node().set_tells_reads(on);
                app.report(result, window, cx);
            };
            this.act(change, window, cx);
        }));
        let about = "Whoever wrote it learns when you read it, and you when they read yours. Nobody else is told. \
                     Turned off, neither of you is.";
        let words = div().flex_1().min_w_0().child(div().child(label)).child(note(about, cx));
        part("WHAT YOU READ", cx).child(div().flex().items_center().gap_4().child(words).child(switch))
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
        let reads = self.reads(cx);
        div().flex().flex_col().gap_6().child(reads).child(part("NETWORK", cx).child(note(network, cx))).child(
            part("DATA FOLDER", cx)
                .child(note(folder, cx))
                .child(note("Messages, pictures and files in it are not encrypted.", cx)),
        )
    }

    fn updates(&self, cx: &mut Context<Self>) -> Div {
        let (updates, on, install) = {
            let app = self.app.read(cx);
            (app.updates.clone(), update::is_on(app), install::could(app.reach).is_some())
        };
        let look = Button::new("look-now").label("Look now").on_click({
            let updates = updates.clone();
            move |_, _, cx| updates.update(cx, |updates, cx| updates.look(cx))
        });
        let state = div().flex().flex_col().gap_3();
        let state = match &updates.read(cx).news {
            _ if !updates.read(cx).can_look() => state.child(note("This copy does not look for new versions.", cx)),
            News::Nothing => state.child(div().flex().child(look)),
            News::Looking => state.child(note("Looking…", cx)),
            News::Latest => state.child(note("This is the newest version.", cx)).child(div().flex().child(look)),
            News::Found(release) => {
                let now = Button::new("update-now").primary().label("Update now");
                let updates = updates.clone();
                let now = now.on_click(move |_, _, cx| updates.update(cx, |updates, cx| updates.change(cx)));
                let found = format!("Version {} is ready. Earlybird closes and opens again.", release.version);
                state.child(note(found, cx)).child(div().flex().child(now))
            }
            News::Coming(release, so_far) => state.child(update::progress(release, so_far, cx)),
            News::Problem(problem) => state
                .child(note(problem.clone(), cx))
                .child(div().flex().gap_2().child(look).child(update::page_button())),
        };
        let switch = [(true, "look-by-itself", "By itself"), (false, "look-when-asked", "Only when I ask")];
        let switch = switch.map(|(value, id, label)| {
            choice(id, label, on == value, cx).on_click(cx.listener(move |this, _, window, cx| {
                this.act(|app, _, _| update::turn(app, value), window, cx);
            }))
        });
        let install = install.then(|| {
            part("THIS PC", cx).child(note("Earlybird runs from the file you opened. It is not installed.", cx)).child(
                div().flex().child(
                    Button::new("install-now")
                        .label("Install")
                        .on_click(cx.listener(|this, _, window, cx| this.act(install::offer, window, cx))),
                ),
            )
        });
        let version = concat!("EARLYBIRD ", env!("CARGO_PKG_VERSION"));
        let looking = part("LOOK FOR NEW VERSIONS", cx).child(div().flex().gap_2().children(switch)).child(note(
            "When it opens and every four hours, Earlybird asks GitHub for the newest version. GitHub sees your IP \
             address, and nothing about you or your messages.",
            cx,
        ));
        div().flex().flex_col().gap_6().child(part(version, cx).child(state)).child(looking).children(install)
    }
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.open == Section::Ease {
            self.sizes = (ease::shown(window), ease::largest(window));
        }
        let title = Section::ALL.iter().find(|(section, ..)| *section == self.open).map_or("", |(.., name)| *name);
        let (about, page) = match self.open {
            // They have pages of their own, in `you.rs` and `birds/maker.rs`.
            Section::You | Section::Bird => return div(),
            Section::Look => (
                "Two looks, one app. Everything works the same in both, and only you see which one you use.",
                self.look(cx),
            ),
            Section::Ease => ("How large everything is, what moves, and how much colours stand out.", self.ease(cx)),
            Section::Voice => ("Your microphone, your headphones, and what the others hear of you.", self.voice(cx)),
            Section::Sounds => ("What you hear when something happens in a call.", self.sounds(cx)),
            Section::Away => ("What Earlybird does while you do not look at it.", self.away(cx)),
            Section::Identity => {
                ("Who you are is a key on this PC. A backup is the only other one.", self.identity(cx))
            }
            Section::Files => ("They go straight from one PC to the other.", self.files(cx)),
            Section::Network => {
                ("What friends see of you, how your PC finds theirs, and what it keeps.", self.network(cx))
            }
            Section::Updates => ("New versions of Earlybird.", self.updates(cx)),
            Section::Keys => ("Which keys do what, here and while you play.", div().children(self.keys.clone())),
        };
        div().max_w(px(WIDEST)).child(head(title, about, None, cx)).child(page)
    }
}
