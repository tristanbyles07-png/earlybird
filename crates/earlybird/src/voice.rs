//! The call we are in, and how voice channels look.

use std::time::Duration;

use anyhow::Result;
use earlybird_core::{ChannelKind, EventId, Key, Node, ServerId};
use earlybird_voice::keys::{self, KeyCode};
use earlybird_voice::{
    Audio, Chime, Cuts, DeviceInfo, Noise, SILENCE, ScreenLinks, Session, SoundCheck, Status, Volumes,
};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::ContextMenu;
use gpui_kit::component::{Icon, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::binds::{Does, hint};
use crate::chimes::Room;
use crate::design::{Design, corner, letters};
use crate::ease::Reachable;
use crate::model::Who;
use crate::profile::{self, face};
use crate::screen::{self, Sharing, Watching};
use crate::settings::Section;
use crate::sidebar::{place, tool};
use crate::skies::wire::{Seat, faces};
use crate::theme::palette;
use crate::{dialogs, extras, menus, pages, talks};

/// Settings holding the chosen devices. Empty means the system's default.
pub const INPUT: &str = "voice/input";
pub const OUTPUT: &str = "voice/output";
/// The one holding what to do about noise around the microphone, and what it says for each choice.
const NOISE: &str = "voice/noise";
/// The one saying that a key has to be held to talk, and the one with its number.
const BY_KEY: &str = "voice/by key";
const KEY: &str = "voice/key";
/// The one holding what is too quiet to be sent from each microphone.
pub const CUTS: &str = "voice/cuts";
const NOISES: [(Noise, &str); 3] = [(Noise::Off, "off"), (Noise::Standard, "standard"), (Noise::Strong, "strong")];

pub struct Call {
    pub session: Session,
    pub status: Status,
    pub sharing: Option<Sharing>,
    pub watching: Option<Watching>,
    /// Who else was in the channel when we last looked.
    pub room: Room,
    /// The sharing numbers last drawn.
    pub numbers: Option<Vec<String>>,
    /// How loud everyone is, as the session was last told.
    pub volumes: Volumes,
    /// When our microphone last heard us, or when we joined.
    pub heard: Instant,
    _watch: Task<()>,
}

/// Where a call's sound comes from. A build that tests can drive never opens a
/// real microphone: it talks in a made-up voice.
pub fn audio(node: &Node) -> Audio {
    let chosen = |key| node.setting(key).filter(|id| !id.is_empty());
    if cfg!(feature = "driver") {
        return Audio::Test { input: chosen(INPUT).unwrap_or_else(|| devices(INPUT).remove(0).id) };
    }
    Audio::Devices { input: chosen(INPUT), output: chosen(OUTPUT) }
}

/// The id of the microphone a call would use now.
pub fn microphone_id(node: &Node) -> Option<String> {
    match audio(node) {
        Audio::Devices { input, .. } => earlybird_voice::microphone(input.as_deref()),
        Audio::Test { input } => Some(input),
    }
}

/// What to do about noise around the microphone.
pub fn noise(node: &Node) -> Noise {
    let saved = node.setting(NOISE);
    NOISES.into_iter().find(|(_, name)| saved.as_deref() == Some(name)).map_or_else(Noise::default, |(noise, _)| noise)
}

/// Whether one has to hold a key to be heard, and which one that is, or would be.
pub fn key(node: &Node) -> (bool, KeyCode) {
    let chosen = node.setting(KEY).and_then(|key| key.parse().ok()).filter(|key| keys::can_be_held(*key));
    (node.setting(BY_KEY).as_deref() == Some("yes"), chosen.unwrap_or(keys::RIGHT_CTRL))
}

/// Every microphone there is, or all one can listen with. A build that tests can drive makes them up as well.
pub fn devices(key: &str) -> Vec<DeviceInfo> {
    if cfg!(feature = "driver") {
        let kind = if key == INPUT { "Microphone" } else { "Headphones" };
        let made_up = |n| DeviceInfo { id: format!("{kind} {n}"), name: format!("{kind} {n} (made up for tests)") };
        return (1..=12).map(made_up).collect();
    }
    if key == INPUT { earlybird_voice::input_devices() } else { earlybird_voice::output_devices() }
}

/// What is too quiet to be sent, for each microphone where that is not left to Earlybird.
pub fn cuts(node: &Node) -> Cuts {
    let mut cuts: Cuts = node.setting(CUTS).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
    cuts.retain(|_, cut| (SILENCE..=0.).contains(cut));
    cuts
}

impl Earlybird {
    /// The sound that runs now: that of a test if there is one, and then that of the call.
    pub fn sessions(&self) -> impl Iterator<Item = &Session> {
        self.sound_check.iter().map(SoundCheck::session).chain(self.call.iter().map(|call| &call.session))
    }

    pub fn join_voice(&mut self, server: ServerId, channel: EventId, window: &mut Window, cx: &mut Context<Self>) {
        // The call belongs to the main window.
        if self.in_main(cx, move |app, window, cx| app.join_voice(server, channel, window, cx)) {
            return;
        }
        let there = self.client.voice().is_some_and(|v| (v.server, v.channel) == (server, channel));
        if there && self.call.is_some() {
            // Whoever watches a screen there gets to see it again.
            return match self.design {
                Design::Skies => self.open_lounge(window, cx),
                Design::Simple => self.show_stage(window, cx),
            };
        }
        // The old call stops before the new one starts, and so does a test.
        self.call = None;
        self.sound_check = None;
        let result = self.start_call(server, channel, window, cx);
        self.report(result, window, cx);
        // From home, and from elsewhere, one can join and stay.
        if self.beside() == Some(server) || self.client.visiting().is_some() {
            self.open_lounge(window, cx);
        }
    }

    /// Joins and starts the sound. Leaves us in no channel if either fails.
    fn start_call(
        &mut self,
        server: ServerId,
        channel: EventId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let (muted, deafened) = (self.muted, self.deafened);
        let session = self
            .client
            .join_voice(server, channel, muted || deafened, deafened)
            .and_then(|()| self.start_session())
            .inspect_err(|_| self.client.leave_voice())?;
        let watch = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(150)).await;
                if !this.update_in(cx, |app, window, cx| app.watch_call(window, cx)).unwrap_or(false) {
                    break;
                }
            }
        });
        // Those already here make no sound; we do, so we know we are in.
        let room = self.room();
        self.call = Some(Call {
            session,
            status: Status::default(),
            sharing: None,
            watching: None,
            room,
            numbers: None,
            volumes: Volumes::default(),
            heard: Instant::now(),
            _watch: watch,
        });
        self.apply_volumes();
        self.listen_for_keys(window, cx);
        self.chime(Chime::Join);
        Ok(())
    }

    /// Sound for the call we are in.
    fn start_session(&self) -> Result<Session> {
        let node = self.client.node();
        let (audio, noise) = (audio(&node), noise(&node));
        let (muted, deafened) = self.quiet();
        let heard = self.client.voice_heard();
        let screen = ScreenLinks { heard: self.client.share_heard(), said: self.client.share_said() };
        let session = Session::start(audio, muted, deafened, noise, heard, self.client.voice_said(), screen)?;
        session.set_cuts(cuts(&node));
        let (by_key, key) = key(&node);
        session.set_key(by_key.then_some(key));
        Ok(session)
    }

    /// Whether the call hears nothing from us, and we nothing from it. Both while we test our sound, whatever is chosen.
    fn quiet(&self) -> (bool, bool) {
        let testing = self.sound_check.is_some();
        (self.muted || testing, self.deafened || testing)
    }

    /// Redraws when who is speaking changes. False once there is no call.
    fn watch_call(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // We are put out of the call if we stop being a member.
        if self.client.voice().is_none() {
            self.end_call(window, cx);
        }
        let Some(call) = &mut self.call else { return false };
        let status = call.session.status();
        if status.talking {
            call.heard = Instant::now();
        }
        if status != call.status {
            call.status = status;
            cx.notify();
        }
        call.session.set_light(self.client.weak_lines() > 0);
        self.watch_screens(window, cx);
        self.apply_volumes();
        true
    }

    pub fn leave_voice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.client.leave_voice();
        self.end_call(window, cx);
    }

    fn end_call(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.call, self.lounge) = (None, false);
        self.stop_listening();
        self.chime(Chime::Leave);
        // The call's controls go away, and would take the keyboard with them.
        if !window.has_active_dialog(cx) {
            self.focus_composer(window, cx);
        }
        cx.notify();
    }

    /// In a call or before one: it holds for the next call too.
    pub fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        // Unmuting while deafened means wanting to talk, and so to hear.
        if self.deafened {
            (self.muted, self.deafened) = (false, false);
        } else {
            self.muted = !self.muted;
        }
        self.apply_voice_flags(cx);
    }

    pub fn toggle_deafen(&mut self, cx: &mut Context<Self>) {
        self.deafened = !self.deafened;
        self.apply_voice_flags(cx);
    }

    pub fn apply_voice_flags(&mut self, cx: &mut Context<Self>) {
        if let Some(call) = &self.call {
            let (muted, deafened) = self.quiet();
            call.session.set_muted(muted);
            call.session.set_deafened(deafened);
            self.client.set_voice_flags(self.muted || self.deafened, self.deafened);
        }
        cx.notify();
    }

    /// Remembers a microphone or speakers, and switches to them at once.
    pub fn choose_device(&mut self, key: &str, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let saved = self.client.node().set_setting(key, id);
        let mut result = saved.and_then(|()| self.switch_devices());
        if self.sound_check.is_some() {
            result = result.and_then(|()| self.start_sound_check(cx));
        }
        self.report(result, window, cx);
    }

    /// Remembers what to do about noise around the microphone, and does so at once.
    pub fn choose_noise(&mut self, noise: Noise, window: &mut Window, cx: &mut Context<Self>) {
        let name = NOISES.into_iter().find(|(one, _)| *one == noise).map_or("", |(_, name)| name);
        let saved = self.client.node().set_setting(NOISE, name);
        self.sessions().for_each(|session| session.set_noise(noise));
        self.report(saved, window, cx);
    }

    /// Remembers whether a key has to be held to be heard, and which one. A test hears us without.
    pub fn choose_key(&mut self, by_key: bool, key: KeyCode, window: &mut Window, cx: &mut Context<Self>) {
        let node = self.client.node();
        let saved = node.set_setting(BY_KEY, if by_key { "yes" } else { "" });
        let saved = saved.and_then(|()| node.set_setting(KEY, &key.to_string()));
        drop(node);
        if let Some(call) = &self.call {
            call.session.set_key(by_key.then_some(key));
        }
        self.report(saved, window, cx);
    }

    /// Moves the call to the chosen devices without leaving it, so sharing carries on.
    fn switch_devices(&mut self) -> Result<()> {
        let Some(call) = self.call.take() else { return Ok(()) };
        let Call { session, status, sharing, watching, room, numbers, heard, _watch, .. } = call;
        // The old devices are let go before the new ones are opened.
        drop(session);
        let session = self.start_session().inspect_err(|_| self.client.leave_voice())?;
        if let Some(sharing) = &sharing {
            session.share_sound(sharing.sound.clone());
        }
        let volumes = Volumes::default();
        self.call = Some(Call { session, status, sharing, watching, room, numbers, volumes, heard, _watch });
        self.apply_volumes();
        Ok(())
    }
}

/// Someone in a voice channel.
pub struct Person {
    pub who: Who,
    /// The server that the channel is on.
    pub server: ServerId,
    pub muted: bool,
    pub deafened: bool,
    pub speaking: bool,
    pub sharing: bool,
    pub guest: bool,
    /// If they have only just come: which arrival this is.
    pub landed: Option<usize>,
}

impl Person {
    /// All of it in words.
    pub fn label(&self) -> String {
        let mut label = format!("{} in voice", self.who.name);
        for (on, word) in [
            (self.guest, ", a guest"),
            (self.muted, ", muted"),
            (self.deafened, ", deafened"),
            (self.speaking, ", speaking"),
            (self.sharing, ", sharing their screen"),
        ] {
            if on {
                label.push_str(word);
            }
        }
        label
    }
}

impl Person {
    /// The one thing worth saying about them now.
    pub fn doing(&self) -> &'static str {
        match self {
            Self { sharing: true, .. } => "Showing their screen",
            Self { speaking: true, .. } => "Talking",
            Self { deafened: true, .. } => "Not listening",
            Self { muted: true, .. } => "Muted",
            Self { guest: true, .. } => "A guest",
            _ => "Listening",
        }
    }
}

/// Who is in each of these voice channels, ourselves first.
pub fn occupants(app: &Earlybird, server: ServerId, channels: &[(EventId, String)]) -> Vec<Vec<Person>> {
    let mine = app.client.voice().filter(|v| v.server == server);
    let others: Vec<_> = channels.iter().map(|(id, _)| app.client.voice_members(server, *id)).collect();
    let sharers: Vec<_> = channels.iter().map(|(id, _)| app.client.sharers(server, *id)).collect();
    let sharing = app.client.sharing();
    let node = app.client.node();
    let me = node.me();
    let who = |key: &Key| {
        let member = node.server(&server).filter(|state| state.members.contains_key(key));
        member.map(|state| Who::on(state, key)).or_else(|| profile::known(&app.client, &node, None, key))
    };
    let status = app.call.as_ref().map(|c| &c.status);
    let now = Instant::now();
    channels
        .iter()
        .zip(others.into_iter().zip(sharers))
        .map(|((id, _), (others, sharers))| {
            let ours = mine.is_some_and(|v| v.channel == *id);
            let us = who(&me).filter(|_| ours).map(|who| Person {
                who,
                server,
                muted: app.muted || app.deafened,
                deafened: app.deafened,
                speaking: status.is_some_and(|s| s.talking),
                sharing,
                guest: false,
                landed: app.moves.landed(id, &me, now),
            });
            let others = others.into_iter().filter_map(|m| {
                Some(Person {
                    who: who(&m.key)?,
                    server,
                    muted: m.muted,
                    deafened: m.deafened,
                    // We only hear the channel we are in.
                    speaking: ours && status.is_some_and(|s| s.speakers.contains(&m.key)),
                    sharing: sharers.contains(&m.key),
                    guest: app.client.let_in_by(&m.key).is_some(),
                    landed: app.moves.landed(id, &m.key, now),
                })
            });
            us.into_iter().chain(others).collect()
        })
        .collect()
}

/// The voice channels of a server, each followed by who is in it. Click to join.
pub fn channel_rows(
    app: &Earlybird,
    server: ServerId,
    channels: Vec<(EventId, String)>,
    cx: &mut Context<Earlybird>,
) -> Vec<AnyElement> {
    let joined = app.client.voice().map(|v| (v.server, v.channel));
    let people = occupants(app, server, &channels);
    let mut rows = Vec::new();
    let mut person_index = 0usize;
    for (index, ((id, name), people)) in channels.into_iter().zip(people).enumerate() {
        let here = joined == Some((server, id));
        let label = format!("Voice channel {name}");
        let line = place(("voice", index), IconName::Volume2, name, here, false, cx)
            .aria_label(label)
            .test_support()
            .on_click(cx.listener(move |app, _, window, cx| app.join_voice(server, id, window, cx)));
        rows.push(div().px_2().child(menus::on_room(line, server, id, cx)).into_any_element());
        for person in people {
            person_index += 1;
            let key = person.who.key;
            let row = occupant(app, server, person, here, person_index, cx);
            rows.push(menus::on_person(row, Some(server), key, cx).into_any_element());
        }
    }
    rows
}

fn occupant(
    app: &Earlybird,
    server: ServerId,
    person: Person,
    here: bool,
    index: usize,
    cx: &mut Context<Earlybird>,
) -> impl InteractiveElement + ParentElement + Styled + IntoElement + use<> {
    let p = palette(cx);
    let label = person.label();
    let Person { who, muted, deafened, speaking, sharing, guest, .. } = person;
    let key = who.key;
    let mark = sharing.then(|| screen::mark(app, key, &who.name, here, index, cx));
    // A photo that moves does so while they speak.
    let photo = face(app, &who, 24., speaking, cx);
    let icon = |icon| Icon::new(icon).size(px(15.)).text_color(p.muted);
    div()
        .id(("voice-person", index))
        .aria_label(label)
        .test_support()
        .ml(px(34.))
        .mr_2()
        .h(px(32.))
        .px(px(4.))
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded(corner(4., cx))
        .cursor_pointer()
        .reachable(cx)
        .hover(|s| s.bg(p.hover))
        .on_click(cx.listener(move |app, _, window, cx| profile::show(app, key, Some(server), window, cx)))
        .child(
            div()
                .flex_none()
                .rounded_full()
                .border_2()
                .border_color(if speaking { p.online } else { transparent_black() })
                .child(photo),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(if speaking { p.bright } else { p.secondary })
                .child(who.name),
        )
        .when(guest, |this| {
            this.child(
                div()
                    .flex_none()
                    .px(px(5.))
                    .rounded(corner(4., cx))
                    .bg(p.elevated)
                    .text_size(letters(10., cx))
                    .line_height(px(16.))
                    .text_color(p.secondary)
                    .child("GUEST"),
            )
        })
        .when(muted, |this| this.child(icon(IconName::MicOff)))
        .when(deafened, |this| this.child(icon(IconName::HeadphoneOff)))
        .children(mark)
}

impl Earlybird {
    /// How many are in our call, ourselves included.
    pub fn people_in_call(&self) -> usize {
        let spot = self.client.voice().filter(|_| self.call.is_some());
        spot.map_or(0, |spot| self.client.voice_members(spot.server, spot.channel).len() + 1)
    }
}

/// What the button says that mutes us. Whoever holds a key to talk may have forgotten which.
pub fn mute_hint(app: &Earlybird, cx: &App) -> String {
    let (by_key, key) = key(&app.client.node());
    let first = if by_key { format!("Hold {} to talk. ", keys::name(key)) } else { String::new() };
    first + &hint("Mute", Does::Mute, cx)
}

/// Turns our microphone off, or on again.
pub fn microphone(app: &Earlybird, cx: &mut Context<Earlybird>) -> ContextMenu<Button> {
    let button = if app.muted || app.deafened {
        tool("mute", IconName::MicOff, hint("Unmute", Does::Mute, cx)).text_color(palette(cx).danger)
    } else {
        tool("mute", IconName::Mic, hint("Mute", Does::Mute, cx)).tooltip(mute_hint(app, cx))
    };
    menus::on_our_sound(button.on_click(cx.listener(|app, _, _, cx| app.toggle_mute(cx))), cx)
}

/// Stops us hearing anyone, or has us hear them again.
pub fn headphones(app: &Earlybird, cx: &mut Context<Earlybird>) -> ContextMenu<Button> {
    let button = if app.deafened {
        tool("deafen", IconName::HeadphoneOff, hint("Undeafen", Does::Deafen, cx)).text_color(palette(cx).danger)
    } else {
        tool("deafen", IconName::Headphones, hint("Deafen", Does::Deafen, cx))
    };
    menus::on_our_sound(button.on_click(cx.listener(|app, _, _, cx| app.toggle_deafen(cx))), cx)
}

/// How high a person is in the small window, and everything else in it.
pub const SMALL_ROW: f32 = 40.;
pub const SMALL_AROUND: f32 = 94.;

/// The call, for a small window: who is in it, who is speaking, and what we need most.
pub fn small(app: &mut Earlybird, cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    let Some(spot) = app.client.voice() else { return div().into_any_element() };
    let place = app.client.visiting().map(|place| place.channel_name).or_else(|| {
        let node = app.client.node();
        Some(node.server(&spot.server)?.channel(&spot.channel)?.name.clone())
    });
    let people = occupants(app, spot.server, &[(spot.channel, String::new())]).into_iter().flatten();
    let rows: Vec<_> = people
        .enumerate()
        .map(|(n, person)| {
            let Person { who, muted, speaking, .. } = person;
            let words = if speaking { ", speaking" } else { "" };
            div()
                .id(("small-person", n))
                .aria_label(format!("{} in the call{words}", who.name))
                .test_support()
                .h(px(SMALL_ROW))
                .flex_none()
                .px_2()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_none()
                        .rounded_full()
                        .border_2()
                        .border_color(if speaking { p.online } else { transparent_black() })
                        .child(face(app, &who, 28., speaking, cx)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(if speaking { p.bright } else { p.secondary })
                        .child(who.name),
                )
                .when(muted, |this| this.child(Icon::new(IconName::MicOff).size(px(15.)).text_color(p.muted)))
        })
        .collect();
    let (muted, deafened) = (app.muted || app.deafened, app.deafened);
    let control = |id: &'static str, icon: IconName, said: SharedString, off: bool| {
        let button = Button::new(id).icon(Icon::new(icon)).tooltip(said.clone()).accessibility_label(said).flex_1();
        if off { button.danger() } else { button }
    };
    let mute = if muted { (IconName::MicOff, "Unmute") } else { (IconName::Mic, "Mute") };
    let deafen = if deafened { (IconName::HeadphoneOff, "Undeafen") } else { (IconName::Headphones, "Deafen") };
    div()
        .size_full()
        .flex()
        .flex_col()
        .text_size(px(14.))
        .child(
            // Held here, the window moves.
            div()
                .id("small-bar")
                .window_control_area(WindowControlArea::Drag)
                .h(px(40.))
                .flex_none()
                .pl_3()
                .pr_1()
                .flex()
                .items_center()
                .gap_2()
                .child(Icon::new(IconName::Volume2).size(px(16.)).text_color(p.online))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.bright)
                        .children(place),
                ),
        )
        .child(div().id("small-people").flex_1().min_h_0().overflow_y_scroll().children(rows))
        .child(
            div()
                .flex_none()
                .p_2()
                .flex()
                .gap_2()
                .child(control("small-mute", mute.0, mute.1.into(), muted).on_click(cx.listener(|app, _, _, cx| {
                    app.toggle_mute(cx);
                })))
                .child(control("small-deafen", deafen.0, deafen.1.into(), deafened).on_click(cx.listener(
                    |app, _, _, cx| {
                        app.toggle_deafen(cx);
                    },
                )))
                .child(control("small-close", IconName::X, "Close this window".into(), false).on_click(cx.listener(
                    |app, _, window, cx| {
                        app.small_call = None;
                        cx.notify();
                        window.remove_window();
                    },
                )))
                .child(
                    control("small-leave", IconName::PhoneOff, "Leave the call".into(), false)
                        .on_click(cx.listener(|app, _, window, cx| app.leave_voice(window, cx))),
                ),
        )
        .into_any_element()
}

/// The voice channel that is most alive on a server, or on the one a conversation belongs to: the first of those with
/// the most people.
pub fn to_join(app: &Earlybird, server: ServerId) -> Option<(ServerId, EventId, String)> {
    let node = app.client.node();
    let home = if node.talk(&server).is_some() { talks::home_of(&node, &server) } else { Some(server) }?;
    let rooms = node.server(&home)?.channels_of(ChannelKind::Voice).map(|room| (home, room.id, room.name.clone()));
    let rooms: Vec<_> = rooms.collect();
    drop(node);
    rooms.into_iter().rev().max_by_key(|(_, id, _)| app.client.voice_members(home, *id).len())
}

/// The voice channel we are in, and on which server.
fn where_we_are(app: &Earlybird) -> Option<String> {
    let spot = app.client.voice()?;
    if let Some(place) = app.client.visiting() {
        return Some(format!("{} · {}, as a guest", place.channel_name, place.server_name));
    }
    let node = app.client.node();
    let state = node.server(&spot.server)?;
    Some(format!("{} · {}", state.channel(&spot.channel)?.name, state.name))
}

/// The call we are in, in one line across the window: for Simple, while the list with the panel is away.
pub fn strip(app: &Earlybird, cx: &mut Context<Earlybird>) -> Option<AnyElement> {
    /// Tells its birds apart from others.
    const HERE: usize = 50_000;
    let p = palette(cx);
    let call = app.call.as_ref()?;
    let spot = app.client.voice()?;
    let place = where_we_are(app)?;
    let there = occupants(app, spot.server, &[(spot.channel, String::new())]).into_iter().flatten();
    let there: Vec<_> = there.map(Seat::in_voice).collect();
    let problem = call.status.problem.clone();
    let sharing = call.sharing.is_some();
    let visiting = app.client.visiting().is_some();
    let screens = screen::status(app, cx);
    let faces = faces(app, 32., 232., p.bright, there, HERE, cx);
    let words = div()
        .id("voice-status")
        .aria_label(format!("Voice connected: {place}"))
        .test_support()
        .min_w_0()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.online)
                .child(Icon::new(IconName::SignalHigh).size(px(16.)).text_color(p.online))
                .child("In a call"),
        )
        .child(div().truncate().text_size(px(13.)).text_color(p.secondary).child(place));
    let share = if sharing {
        tool("share", IconName::ScreenShareOff, hint("Stop sharing", Does::Share, cx)).text_color(p.danger)
    } else {
        tool("share", IconName::ScreenShare, hint("Share screen", Does::Share, cx))
    };
    let more = [
        tool("small-call", IconName::PictureInPicture2, "Small window that stays on top")
            .on_click(cx.listener(|app, _, window, cx| app.toggle_small_call(window, cx))),
        tool("devices", IconName::AudioLines, "Microphone and speakers")
            .on_click(cx.listener(|app, _, window, cx| app.open_page(pages::Place::App(Section::Voice), window, cx))),
        tool("leave-voice", IconName::PhoneOff, "Leave voice")
            .text_color(p.danger)
            .on_click(cx.listener(|app, _, window, cx| app.leave_voice(window, cx))),
    ];
    let controls = div()
        .flex_none()
        .flex()
        .items_center()
        .gap_1()
        .child(microphone(app, cx))
        .child(headphones(app, cx))
        .child(share.on_click(cx.listener(|app, _, window, cx| app.toggle_share(window, cx))))
        .when(!visiting, |this| {
            this.child(
                tool("soundboard", IconName::Music, "Soundboard")
                    .on_click(cx.listener(move |_, _, window, cx| extras::soundboard(spot.server, window, cx))),
            )
            .child(
                tool("guest", IconName::UserPlus, "Invite a guest")
                    .on_click(cx.listener(|app, _, window, cx| dialogs::invite_guest(app, window, cx))),
            )
        })
        .children(more);
    Some(
        div()
            .pl_4()
            .pr_2()
            .py(px(8.))
            .flex()
            .flex_col()
            .gap_2()
            .rounded(px(18.))
            .bg(p.panel)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(words)
                    .child(div().flex_1().min_w_0().overflow_hidden().child(faces))
                    .child(controls),
            )
            .children(problem.map(|problem| div().text_size(px(13.)).text_color(p.danger).child(problem)))
            .when(!screens.is_empty(), |this| this.child(div().flex().gap_4().children(screens)))
            .into_any_element(),
    )
}

/// Those listed in the panel are numbered from here on, to be told apart from those beside it.
const IN_PANEL: usize = 10_000;

/// The call we are in, whichever server is on screen. Our microphone's buttons are below it, in a call or not.
pub fn panel(app: &Earlybird, cx: &mut Context<Earlybird>) -> Option<AnyElement> {
    let p = palette(cx);
    let call = app.call.as_ref()?;
    let spot = app.client.voice()?;
    let visiting = app.client.visiting();
    let place = where_we_are(app)?;
    // The channel is not beside us, so who is there is said here.
    let there: Vec<_> = visiting
        .iter()
        .flat_map(|_| occupants(app, spot.server, &[(spot.channel, String::new())]).into_iter().flatten())
        .collect();
    let there: Vec<_> = there
        .into_iter()
        .enumerate()
        .map(|(n, person)| occupant(app, spot.server, person, true, IN_PANEL + n, cx).into_any_element())
        .collect();
    let problem = call.status.problem.clone();
    let sharing = call.sharing.is_some();
    let screens = screen::status(app, cx);
    let connected = div()
        .id("voice-status")
        .aria_label(format!("Voice connected: {place}"))
        .test_support()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.online)
                .child(Icon::new(IconName::SignalHigh).size(px(16.)).text_color(p.online))
                .child("Voice connected"),
        )
        .child(div().text_size(letters(12., cx)).text_color(p.secondary).truncate().child(place));
    let control = |id: &'static str, icon: IconName, said: SharedString| {
        Button::new(id)
            .icon(Icon::new(icon))
            .tooltip(said.clone())
            .accessibility_label(said)
            .cursor_pointer()
            .w_auto()
            .flex_1()
    };
    let share = if sharing {
        control("share", IconName::ScreenShareOff, hint("Stop sharing", Does::Share, cx)).danger()
    } else {
        control("share", IconName::ScreenShare, hint("Share screen", Does::Share, cx))
    };
    Some(
        div()
            .p_2()
            .flex()
            .flex_col()
            .gap_2()
            .border_b_1()
            .border_color(p.border)
            .child(
                div().pl_1().flex().items_center().gap_1().child(connected).child(
                    tool("leave-voice", IconName::PhoneOff, "Leave voice")
                        .on_click(cx.listener(|app, _, window, cx| app.leave_voice(window, cx))),
                ),
            )
            .when_some(problem, |this, problem| {
                this.child(div().px_1().text_size(letters(12., cx)).text_color(p.danger).child(problem))
            })
            .when(!there.is_empty(), |this| {
                this.child(div().id("in-the-call").ml(px(-26.)).max_h(px(200.)).overflow_y_scroll().children(there))
            })
            .children(screens)
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(share.on_click(cx.listener(|app, _, window, cx| app.toggle_share(window, cx))))
                    .when(visiting.is_none(), |this| {
                        this.child(
                            control("soundboard", IconName::Music, "Soundboard".into()).on_click(
                                cx.listener(move |_, _, window, cx| extras::soundboard(spot.server, window, cx)),
                            ),
                        )
                        .child(
                            control("guest", IconName::UserPlus, "Invite a guest".into())
                                .on_click(cx.listener(|app, _, window, cx| dialogs::invite_guest(app, window, cx))),
                        )
                    })
                    .child(
                        control("small-call", IconName::PictureInPicture2, "Small window that stays on top".into())
                            .on_click(cx.listener(|app, _, window, cx| app.toggle_small_call(window, cx))),
                    )
                    .child(control("devices", IconName::AudioLines, "Microphone and speakers".into()).on_click(
                        cx.listener(|app, _, window, cx| app.open_page(pages::Place::App(Section::Voice), window, cx)),
                    )),
            )
            .into_any_element(),
    )
}
