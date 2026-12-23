//! The call we are in, and how voice channels look.

use std::time::Duration;

use anyhow::Result;
use earlybird_core::{EventId, Key, Node, ServerId};
use earlybird_voice::{Audio, ScreenLinks, Session, Status};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, Sizable, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::chat::avatar;
use crate::dialogs;
use crate::screen::{self, Sharing, Watching};
use crate::theme::palette;

/// Settings holding the chosen devices. Empty means the system's default.
pub const INPUT: &str = "voice/input";
pub const OUTPUT: &str = "voice/output";

pub struct Call {
    pub session: Session,
    status: Status,
    pub sharing: Option<Sharing>,
    pub watching: Option<Watching>,
    /// The sharing numbers last drawn.
    pub numbers: Option<Vec<String>>,
    _watch: Task<()>,
}

/// Where a call's sound comes from. A build that tests can drive never opens a
/// real microphone: it talks in a made-up voice.
fn audio(node: &Node) -> Audio {
    if cfg!(feature = "driver") {
        return Audio::Test;
    }
    let chosen = |key| node.setting(key).filter(|id| !id.is_empty());
    Audio::Devices { input: chosen(INPUT), output: chosen(OUTPUT) }
}

impl Earlybird {
    pub fn join_voice(&mut self, server: ServerId, channel: EventId, window: &mut Window, cx: &mut Context<Self>) {
        let there = self.client.voice().is_some_and(|v| (v.server, v.channel) == (server, channel));
        if there && self.call.is_some() {
            return;
        }
        // The old call stops before the new one starts.
        self.call = None;
        let result = self.start_call(server, channel, window, cx);
        self.report(result, window, cx);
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
        let call =
            Call { session, status: Status::default(), sharing: None, watching: None, numbers: None, _watch: watch };
        self.call = Some(call);
        Ok(())
    }

    /// Sound for the call we are in.
    fn start_session(&self) -> Result<Session> {
        let audio = audio(&self.client.node());
        let heard = self.client.voice_heard();
        let screen = ScreenLinks { heard: self.client.share_heard(), said: self.client.share_said() };
        Session::start(audio, self.muted, self.deafened, heard, self.client.voice_said(), screen)
    }

    /// Redraws when who is speaking changes. False once there is no call.
    fn watch_call(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // We are put out of the call if we stop being a member.
        if self.client.voice().is_none() {
            self.end_call(window, cx);
        }
        let Some(call) = &mut self.call else { return false };
        let status = call.session.status();
        if status != call.status {
            call.status = status;
            cx.notify();
        }
        self.watch_screens(window, cx);
        true
    }

    pub fn leave_voice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.client.leave_voice();
        self.end_call(window, cx);
    }

    fn end_call(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.call = None;
        // The call's controls go away, and would take the keyboard with them.
        if !window.has_active_dialog(cx) {
            self.focus_composer(window, cx);
        }
        cx.notify();
    }

    pub fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        if self.call.is_none() {
            return;
        }
        // Unmuting while deafened means wanting to talk, and so to hear.
        if self.deafened {
            (self.muted, self.deafened) = (false, false);
        } else {
            self.muted = !self.muted;
        }
        self.apply_voice_flags(cx);
    }

    pub fn toggle_deafen(&mut self, cx: &mut Context<Self>) {
        if self.call.is_none() {
            return;
        }
        self.deafened = !self.deafened;
        self.apply_voice_flags(cx);
    }

    fn apply_voice_flags(&mut self, cx: &mut Context<Self>) {
        if let Some(call) = &self.call {
            call.session.set_muted(self.muted);
            call.session.set_deafened(self.deafened);
            self.client.set_voice_flags(self.muted || self.deafened, self.deafened);
        }
        cx.notify();
    }

    /// Remembers a microphone or speakers, and switches to them at once.
    pub fn choose_device(&mut self, key: &str, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let saved = self.client.node().set_setting(key, id);
        let result = saved.and_then(|()| self.switch_devices());
        self.report(result, window, cx);
    }

    /// Moves the call to the chosen devices without leaving it, so sharing carries on.
    fn switch_devices(&mut self) -> Result<()> {
        let Some(call) = self.call.take() else { return Ok(()) };
        let Call { session, status, sharing, watching, numbers, _watch } = call;
        // The old devices are let go before the new ones are opened.
        drop(session);
        let session = self.start_session().inspect_err(|_| self.client.leave_voice())?;
        if let Some(sharing) = &sharing {
            session.share_sound(sharing.sound.clone());
        }
        self.call = Some(Call { session, status, sharing, watching, numbers, _watch });
        Ok(())
    }

    pub fn create_voice_channel(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(server) = self.server else { return false };
        let result = self.client.act(server, |node| node.create_voice_channel(server, name.trim()));
        self.report(result, window, cx)
    }
}

struct Person {
    key: Key,
    name: String,
    muted: bool,
    deafened: bool,
    speaking: bool,
    sharing: bool,
}

/// Who is in each of these voice channels, ourselves first.
fn occupants(app: &Earlybird, server: ServerId, channels: &[(EventId, String)]) -> Vec<Vec<Person>> {
    let mine = app.client.voice().filter(|v| v.server == server);
    let others: Vec<_> = channels.iter().map(|(id, _)| app.client.voice_members(server, *id)).collect();
    let sharers: Vec<_> = channels.iter().map(|(id, _)| app.client.sharers(server, *id)).collect();
    let sharing = app.client.sharing();
    let node = app.client.node();
    let me = node.me();
    let name = |key: &Key| node.server(&server).map_or_else(String::new, |s| s.name_of(key));
    let status = app.call.as_ref().map(|c| &c.status);
    channels
        .iter()
        .zip(others.into_iter().zip(sharers))
        .map(|((id, _), (others, sharers))| {
            let ours = mine.is_some_and(|v| v.channel == *id);
            let us = ours.then(|| Person {
                key: me,
                name: name(&me),
                muted: app.muted || app.deafened,
                deafened: app.deafened,
                speaking: status.is_some_and(|s| s.talking),
                sharing,
            });
            us.into_iter()
                .chain(others.into_iter().map(|m| Person {
                    key: m.key,
                    name: name(&m.key),
                    muted: m.muted,
                    deafened: m.deafened,
                    // We only hear the channel we are in.
                    speaking: ours && status.is_some_and(|s| s.speakers.contains(&m.key)),
                    sharing: sharers.contains(&m.key),
                }))
                .collect()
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
    let p = palette(cx);
    let joined = app.client.voice().map(|v| (v.server, v.channel));
    let people = occupants(app, server, &channels);
    let mut rows = Vec::new();
    let mut person_index = 0usize;
    for (index, ((id, name), people)) in channels.into_iter().zip(people).enumerate() {
        let here = joined == Some((server, id));
        rows.push(
            div()
                .id(("voice", index))
                .aria_label(format!("Voice channel {name}"))
                .test_support()
                .mx_2()
                .px_2()
                .py(px(5.))
                .flex()
                .items_center()
                .gap_2()
                .rounded(px(4.))
                .cursor_pointer()
                .text_color(if here { p.text } else { p.secondary })
                .when(here, |this| this.bg(p.active))
                .hover(|s| s.bg(p.hover))
                .on_click(cx.listener(move |app, _, window, cx| app.join_voice(server, id, window, cx)))
                .child(Icon::new(IconName::Volume2).small().text_color(p.muted))
                .child(div().flex_1().min_w_0().truncate().child(name))
                .into_any_element(),
        );
        for person in people {
            person_index += 1;
            let mut label = format!("{} in voice", person.name);
            for (on, word) in [
                (person.muted, ", muted"),
                (person.deafened, ", deafened"),
                (person.speaking, ", speaking"),
                (person.sharing, ", sharing their screen"),
            ] {
                if on {
                    label.push_str(word);
                }
            }
            let mark = person.sharing.then(|| screen::mark(app, person.key, &person.name, here, person_index, cx));
            rows.push(
                div()
                    .id(("voice-person", person_index))
                    .aria_label(label)
                    .test_support()
                    .ml(px(34.))
                    .mr_3()
                    .py(px(1.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_none()
                            .rounded_full()
                            .border_2()
                            .border_color(if person.speaking { p.online } else { transparent_black() })
                            .child(avatar(&person.key, &person.name, 20.)),
                    )
                    .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).child(person.name))
                    .when(person.muted, |this| this.child(Icon::new(IconName::MicOff).xsmall().text_color(p.muted)))
                    .when(person.deafened, |this| {
                        this.child(Icon::new(IconName::HeadphoneOff).xsmall().text_color(p.muted))
                    })
                    .children(mark)
                    .into_any_element(),
            );
        }
    }
    rows
}

/// The controls for the call we are in, whichever server is on screen.
pub fn panel(app: &Earlybird, cx: &mut Context<Earlybird>) -> Option<AnyElement> {
    let p = palette(cx);
    let call = app.call.as_ref()?;
    let spot = app.client.voice()?;
    let place = {
        let node = app.client.node();
        let state = node.server(&spot.server)?;
        format!("{} · {}", state.channel(&spot.channel)?.name, state.name)
    };
    let problem = call.status.problem.clone();
    let (muted, deafened) = (app.muted || app.deafened, app.deafened);
    let sharing = call.sharing.is_some();
    let screens = screen::status(app, cx);
    let control = |id: &'static str, icon: IconName, hint: &'static str, on: bool| {
        Button::new(id)
            .icon(Icon::new(icon))
            .tooltip(hint)
            .accessibility_label(hint)
            .small()
            .when(on, |this| this.danger())
    };
    Some(
        div()
            .p_2()
            .flex()
            .flex_col()
            .gap_2()
            .border_t_1()
            .border_color(p.border)
            .child(
                div()
                    .id("voice-status")
                    .aria_label(format!("Voice connected: {place}"))
                    .test_support()
                    .px_1()
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.online)
                            .child("Voice connected"),
                    )
                    .child(div().text_size(px(11.)).text_color(p.muted).truncate().child(place)),
            )
            .when_some(problem, |this, problem| {
                this.child(div().px_1().text_size(px(11.)).text_color(p.danger).child(problem))
            })
            .children(screens)
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(
                        control(
                            "mute",
                            if muted { IconName::MicOff } else { IconName::Mic },
                            if muted { "Unmute (Ctrl+Shift+M)" } else { "Mute (Ctrl+Shift+M)" },
                            muted,
                        )
                        .on_click(cx.listener(|app, _, window, cx| {
                            app.toggle_mute(cx);
                            // A click takes the keyboard; give it back to the message box.
                            app.focus_composer(window, cx);
                        })),
                    )
                    .child(
                        control(
                            "deafen",
                            if deafened { IconName::HeadphoneOff } else { IconName::Headphones },
                            if deafened { "Undeafen (Ctrl+Shift+D)" } else { "Deafen (Ctrl+Shift+D)" },
                            deafened,
                        )
                        .on_click(cx.listener(|app, _, window, cx| {
                            app.toggle_deafen(cx);
                            app.focus_composer(window, cx);
                        })),
                    )
                    .child(
                        control(
                            "share",
                            if sharing { IconName::ScreenShareOff } else { IconName::ScreenShare },
                            if sharing { "Stop sharing (Ctrl+Shift+S)" } else { "Share screen (Ctrl+Shift+S)" },
                            sharing,
                        )
                        .on_click(cx.listener(|app, _, window, cx| app.toggle_share(window, cx))),
                    )
                    .child(
                        control("devices", IconName::AudioLines, "Microphone and speakers", false)
                            .on_click(cx.listener(|app, _, window, cx| dialogs::devices(app, window, cx))),
                    )
                    .child(div().flex_1())
                    .child(
                        control("leave-voice", IconName::PhoneOff, "Leave voice", true)
                            .on_click(cx.listener(|app, _, window, cx| app.leave_voice(window, cx))),
                    ),
            )
            .into_any_element(),
    )
}
