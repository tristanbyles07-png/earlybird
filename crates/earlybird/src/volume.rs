//! How loud each person is here. Only we notice, and it is remembered for the next call.

use anyhow::Result;
use earlybird_core::{Key, Node};
use earlybird_voice::Volumes;
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState, SliderValue};
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::design::letters;
use crate::format::hex;
use crate::profile::small_heading;
use crate::stage;
use crate::theme::palette;

/// In percent, as people set it.
const NORMAL: f32 = 100.;
const LOUDEST: f32 = earlybird_voice::MAX_VOLUME * 100.;

/// Where a panel is: on their profile, over their screen, or in the menu about them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum On {
    Profile,
    Stage,
    Menu,
}

/// What of a person can be turned up and down by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of {
    Voice,
    Screen,
}

fn setting(of: Of, key: &Key) -> String {
    let kind = match of {
        Of::Voice => "volume",
        Of::Screen => "stream-volume",
    };
    format!("{kind}/{}", hex(key))
}

fn percent(node: &Node, of: Of, key: &Key) -> f32 {
    let kept = node.setting(&setting(of, key)).and_then(|text| text.parse().ok());
    kept.map_or(NORMAL, |percent: f32| if percent.is_finite() { percent.clamp(0., LOUDEST) } else { NORMAL })
}

impl Earlybird {
    /// Tells the call how loud everyone in it is. Cheap when nothing has changed, so it is asked often.
    pub fn apply_volumes(&mut self) {
        let Some(spot) = self.client.voice() else { return };
        let there = self.client.voice_members(spot.server, spot.channel);
        let Some(call) = &mut self.call else { return };
        let volumes = {
            let node = self.client.node();
            let voices = there.iter().map(|member| (member.key, percent(&node, Of::Voice, &member.key) / 100.));
            let watched = call.watching.as_ref().map(|watching| percent(&node, Of::Screen, &watching.from) / 100.);
            Volumes { voices: voices.collect(), screen: watched.unwrap_or(1.) }
        };
        if volumes != call.volumes {
            call.session.set_volumes(volumes.clone());
            call.volumes = volumes;
        }
    }

    /// What unmuting somebody goes back to, in percent.
    fn loud_before(&self, of: Of, key: &Key) -> f32 {
        let kept = self.client.node().setting(&format!("before-{}", setting(of, key)));
        let kept = kept.and_then(|text| text.parse::<f32>().ok()).filter(|percent| percent.is_finite());
        kept.map_or(NORMAL, |percent| percent.clamp(5., LOUDEST))
    }

    fn set_volume(&mut self, of: Of, key: &Key, percent: f32) -> Result<()> {
        let kept = {
            let node = self.client.node();
            let before = self::percent(&node, of, key);
            if percent <= 0. && before > 0. {
                let _ = node.set_setting(&format!("before-{}", setting(of, key)), &format!("{before:.0}"));
            }
            node.set_setting(&setting(of, key), &format!("{percent:.0}"))
        };
        self.apply_volumes();
        kept
    }
}

struct Knob {
    of: Of,
    state: Entity<SliderState>,
    /// What unmuting goes back to.
    before: f32,
    _changes: Subscription,
}

/// The volumes of one person, on their profile.
pub struct Panel {
    app: Entity<Earlybird>,
    key: Key,
    name: SharedString,
    knobs: Vec<Knob>,
    on: On,
    problem: Option<SharedString>,
}

/// How loud their screen is to be, in percent.
pub fn of_screen(app: &Earlybird, key: &Key) -> f32 {
    percent(&app.client.node(), Of::Screen, key)
}

/// Only that of their screen, to go over it.
pub fn on_stage(app: &Earlybird, key: Key, name: &str, cx: &mut Context<Earlybird>) -> Entity<Panel> {
    Panel::new(app, key, name, &[(Of::Screen, of_screen(app, &key))], On::Stage, cx)
}

/// `None` if there is nothing of them to hear now.
pub fn panel(app: &Earlybird, key: Key, name: &str, cx: &mut Context<Earlybird>) -> Option<Entity<Panel>> {
    let spot = app.client.voice().filter(|_| app.call.is_some())?;
    if !app.client.voice_members(spot.server, spot.channel).iter().any(|member| member.key == key) {
        return None;
    }
    let shares = app.client.sharers(spot.server, spot.channel).contains(&key);
    let volumes = [Of::Voice, Of::Screen].map(|of| (of, percent(&app.client.node(), of, &key)));
    let shown = volumes.into_iter().filter(|(of, percent)| *of == Of::Voice || shares || *percent != NORMAL);
    let shown: Vec<_> = shown.collect();
    Some(Panel::new(app, key, name, &shown, On::Profile, cx))
}

/// Only that of their voice, for the menu about them.
pub fn in_menu(app: &Earlybird, key: Key, name: &str, cx: &mut Context<Earlybird>) -> Option<Entity<Panel>> {
    let spot = app.client.voice().filter(|_| app.call.is_some())?;
    let there = app.client.voice_members(spot.server, spot.channel).iter().any(|member| member.key == key);
    let percent = percent(&app.client.node(), Of::Voice, &key);
    there.then(|| Panel::new(app, key, name, &[(Of::Voice, percent)], On::Menu, cx))
}

impl Knob {
    fn new(of: Of, percent: f32, before: f32, cx: &mut Context<Panel>) -> Self {
        let state = cx.new(|_| SliderState::new().min(0.).max(LOUDEST).step(5.).default_value(percent));
        let changes = cx.subscribe(&state, move |panel, _, event, cx| {
            if let SliderEvent::Change(SliderValue::Single(percent)) = event {
                panel.set(of, *percent, cx);
            }
        });
        Self { of, state, before: if percent > 0. { percent } else { before }, _changes: changes }
    }
}

impl Panel {
    fn new(
        app: &Earlybird,
        key: Key,
        name: &str,
        volumes: &[(Of, f32)],
        on: On,
        cx: &mut Context<Earlybird>,
    ) -> Entity<Self> {
        let before = |of| app.loud_before(of, &key);
        let volumes: Vec<_> = volumes.iter().map(|(of, percent)| (*of, *percent, before(*of))).collect();
        let (app, name) = (cx.entity(), SharedString::from(name.to_owned()));
        cx.new(|cx| Self {
            app,
            key,
            name,
            knobs: volumes.into_iter().map(|(of, percent, before)| Knob::new(of, percent, before, cx)).collect(),
            on,
            problem: None,
        })
    }

    /// Shows this volume, if it was changed somewhere else.
    pub fn follow(&mut self, percent: f32, window: &mut Window, cx: &mut Context<Self>) {
        for knob in &self.knobs {
            if knob.state.read(cx).value().end() != percent {
                knob.state.update(cx, |state, cx| state.set_value(percent, window, cx));
            }
        }
    }

    fn set(&mut self, of: Of, percent: f32, cx: &mut Context<Self>) {
        if let Some(knob) = self.knobs.iter_mut().find(|knob| knob.of == of && percent > 0.) {
            knob.before = percent;
        }
        let key = self.key;
        let kept = self.app.update(cx, |app, _| app.set_volume(of, &key, percent));
        self.problem = kept.err().map(|error| format!("Not kept for the next time: {error:#}").into());
        cx.notify();
    }

    /// Whether we have turned them off altogether.
    pub fn is_mute(&self, cx: &App) -> bool {
        self.knobs.iter().any(|knob| knob.state.read(cx).value().end() <= 0.)
    }

    /// Mutes them for us, or turns them back up to where they were.
    pub fn toggle(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Knob { of, state, before, .. } = &self.knobs[index];
        let (of, before, state) = (*of, *before, state.clone());
        let percent = if state.read(cx).value().end() > 0. { 0. } else { before };
        state.update(cx, |state, cx| state.set_value(percent, window, cx));
        self.set(of, percent, cx);
    }
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let knobs: Vec<_> = self
            .knobs
            .iter()
            .enumerate()
            .map(|(index, knob)| {
                let percent = knob.state.read(cx).value().end();
                let (heading, what) = match knob.of {
                    Of::Voice => ("VOICE VOLUME", "voice"),
                    Of::Screen => ("SCREEN VOLUME", "screen"),
                };
                let (icon, verb) = match percent > 0. {
                    true => (IconName::Volume2, "Mute"),
                    false => (IconName::VolumeX, "Unmute"),
                };
                let label = format!("{verb} {}'s {what} for you", self.name);
                let toggle = cx.listener(move |panel, _: &ClickEvent, window, cx| panel.toggle(index, window, cx));
                let slider = Slider::new(&knob.state)
                    .horizontal()
                    .accessibility_label(format!("Volume of {}'s {what}", self.name));
                let text = format!("{percent:.0}%");
                if self.on == On::Stage {
                    return div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(stage::control("stage-mute", icon, label, toggle))
                        .child(div().flex_1().child(slider.bg(white()).text_color(white())))
                        .child(
                            div()
                                .id("stage-volume")
                                .aria_label(text.clone())
                                .test_support()
                                .w(px(40.))
                                .text_size(letters(12., cx))
                                .child(text),
                        );
                }
                let mute = (self.on == On::Profile).then(|| {
                    Button::new(("mute-them", index))
                        .icon(Icon::new(icon))
                        .tooltip(label.clone())
                        .accessibility_label(label)
                        .ghost()
                        .small()
                        .on_click(toggle)
                });
                div().flex().flex_col().gap_1().child(small_heading(heading, cx)).child(
                    div().flex().items_center().gap_2().children(mute).child(div().flex_1().child(slider)).child(
                        div()
                            .id(("volume-text", index))
                            .aria_label(text.clone())
                            .test_support()
                            .w(px(40.))
                            .text_right()
                            .text_color(p.bright)
                            .child(text),
                    ),
                )
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .children(knobs)
            .children(self.problem.clone().map(|problem| div().text_color(p.danger).child(problem)))
    }
}
