//! What a server's admins add for everyone: emoji, stickers and sounds. Also the soundboard those sounds are played on.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use earlybird_core::{Asset, AssetKind, Custom, PictureId, Power, ServerId, valid_asset_name};
use earlybird_voice::{MAX_BOARD_SECONDS, pack_sound, unpack_sound};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Disableable, Icon, Selectable, Sizable, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::gallery::Clock;
use crate::pictures::{self, Kind};
use crate::profile::{pick_file, small_heading};
use crate::theme::palette;
use crate::{emoji, roles};

/// The setting for how loud the soundboard is, in percent.
const VOLUME: &str = "soundboard/volume";
pub const VOLUMES: [(u32, &str); 4] = [(0, "Off"), (35, "Quiet"), (70, "Normal"), (100, "Loud")];
const NORMAL: u32 = 70;

const KINDS: [(AssetKind, &str, &str); 3] = [
    (AssetKind::Emoji, "Emoji", "PNG, JPEG, WebP or GIF. Typed as its name between colons, like :crow:"),
    (AssetKind::Sticker, "Stickers", "PNG, JPEG, WebP or GIF, shown large and sent on its own."),
    (AssetKind::Sound, "Sounds", "MP3, WAV, M4A or FLAC. The first 10 seconds are kept."),
];

pub struct Extras {
    app: Entity<Earlybird>,
    server: ServerId,
    open: AssetKind,
    name: Entity<InputState>,
    problem: Option<SharedString>,
    preparing: bool,
    work: Option<Task<()>>,
}

/// Opens the list of what a server has, where admins change it.
pub fn open(server: ServerId, window: &mut Window, cx: &mut Context<Earlybird>) {
    let app = cx.entity();
    let name = cx.new(|cx| InputState::new(window, cx).placeholder("Name, such as happy_crow"));
    let extras =
        cx.new(|_| Extras { app, server, open: AssetKind::Emoji, name, problem: None, preparing: false, work: None });
    window.open_dialog(cx, move |dialog, _, _| {
        dialog.title("Emoji, stickers and sounds").w(px(560.)).child(extras.clone())
    });
}

fn prepare(path: PathBuf, kind: AssetKind) -> Result<Vec<u8>> {
    match kind {
        AssetKind::Emoji => pictures::prepare(&path, Kind::Emoji),
        AssetKind::Sticker => pictures::prepare(&path, Kind::Sticker),
        AssetKind::Sound => pack_sound(&earlybird_screen::read_sound(&path, MAX_BOARD_SECONDS)?),
    }
}

impl Extras {
    fn add(&mut self, cx: &mut Context<Self>) {
        let (kind, server) = (self.open, self.server);
        let name = self.name.read(cx).value().trim().to_owned();
        if let Err(error) = valid_asset_name(&name) {
            self.problem = Some(format!("{error}.").into());
            cx.notify();
            return;
        }
        let picked = pick_file("Add", cx);
        self.problem = None;
        self.work = Some(cx.spawn(async move |this, cx| {
            let prepared = match picked.await {
                Ok(None) => return,
                Ok(Some(path)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.preparing = true;
                        cx.notify();
                    });
                    cx.background_executor().spawn(async move { prepare(path, kind) }).await
                }
                Err(error) => Err(error),
            };
            let _ = this.update(cx, |this, cx| {
                this.preparing = false;
                let added = prepared.and_then(|data| {
                    this.app.update(cx, |app, cx| {
                        cx.notify();
                        app.client.act(server, |node| node.add_asset(server, kind, &name, &data))
                    })
                });
                this.problem = added.err().map(|error| format!("That did not work: {error:#}.").into());
                cx.notify();
            });
        }));
    }

    fn row(&self, n: usize, asset: &Asset, admin: bool, cx: &mut Context<Self>) -> Div {
        let p = palette(cx);
        let (id, server, part) = (asset.id, self.server, cx.entity_id());
        let picture = if asset.kind == AssetKind::Sound {
            let sound = asset.file;
            Button::new(("listen", n))
                .icon(Icon::new(IconName::Play))
                .accessibility_label(format!("Listen to {}", asset.name))
                .ghost()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.app.update(cx, |app, cx| app.hear_sound(sound, cx));
                }))
                .into_any_element()
        } else {
            let custom = Custom::from(asset);
            let shown =
                self.app.update(cx, |app, cx| Clock::drawing(part, cx, |cx| emoji::show(app, &custom, 32., cx)));
            shown.into_any_element()
        };
        let by = {
            let app = self.app.read(cx);
            let node = app.client.node();
            node.server(&server).map(|s| s.name_of(&asset.added_by)).unwrap_or_default()
        };
        let remove = admin.then(|| {
            Button::new(("remove", n))
                .icon(Icon::new(IconName::Trash))
                .accessibility_label(format!("Remove {}", asset.name))
                .ghost()
                .small()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.app.update(cx, |app, cx| {
                        let result = app.client.act(server, |node| node.remove_asset(server, id));
                        app.report(result, window, cx);
                    });
                    cx.notify();
                }))
        });
        div()
            .h(px(44.))
            .px_2()
            .flex()
            .items_center()
            .gap_3()
            .border_b_1()
            .border_color(p.border)
            .child(picture)
            .child(div().flex_1().min_w_0().truncate().text_color(p.bright).child(asset.name.clone()))
            .child(div().flex_none().text_size(px(12.)).text_color(p.muted).child(format!("Added by {by}")))
            .children(remove)
    }
}

impl Render for Extras {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let (assets, admin) = {
            let app = self.app.read(cx);
            let node = app.client.node();
            let state = node.server(&self.server);
            let assets: Vec<Asset> = state.map_or_else(Vec::new, |s| s.assets_of(self.open).cloned().collect());
            (assets, roles::may(&node, app.sight, &self.server, Power::Extras))
        };
        let tabs = KINDS.map(|(kind, label, _)| {
            Button::new(label)
                .label(label)
                .selected(kind == self.open)
                .when(kind == self.open, |this| this.primary())
                .on_click(cx.listener(move |this, _, _, cx| {
                    (this.open, this.problem) = (kind, None);
                    cx.notify();
                }))
        });
        let about = KINDS.iter().find(|(kind, ..)| *kind == self.open).map_or("", |(.., about)| about);
        let rows: Vec<_> = assets.iter().enumerate().map(|(n, asset)| self.row(n, asset, admin, cx)).collect();
        let none = rows.is_empty().then(|| div().py_4().text_color(p.muted).child("None yet."));
        let add = admin.then(|| {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(small_heading("ADD ONE", cx))
                .child(
                    div().flex().gap_2().child(div().flex_1().child(Input::new(&self.name))).child(
                        Button::new("add-asset")
                            .primary()
                            .label(if self.preparing { "Adding…" } else { "Pick a file" })
                            .disabled(self.preparing)
                            .on_click(cx.listener(|this, _, _, cx| this.add(cx))),
                    ),
                )
                .child(div().text_size(px(12.)).text_color(p.muted).child(about))
                .children(self.problem.clone().map(|problem| {
                    div()
                        .id("asset-problem")
                        .aria_label(problem.clone())
                        .test_support()
                        .text_color(p.danger)
                        .child(problem)
                }))
        });
        let height = px(280.).min(window.viewport_size().height - px(330.));
        div().flex().flex_col().gap_4().child(div().flex().gap_2().children(tabs)).children(add).child(
            div()
                // Each kind starts at its own top.
                .id(("assets", self.open as usize))
                .h(height)
                .overflow_y_scroll()
                .children(none)
                .children(rows),
        )
    }
}

/// Opens the sounds to play to the voice channel we are in.
pub fn soundboard(server: ServerId, window: &mut Window, cx: &mut Context<Earlybird>) {
    let app = cx.entity();
    window.open_dialog(cx, move |dialog, _, cx| {
        let p = palette(cx);
        let (sounds, volume) = {
            let app = app.read(cx);
            // Before the lock on our copy is taken: this takes it too.
            let volume = board_volume(app);
            let node = app.client.node();
            let sounds: Vec<_> = node
                .server(&server)
                .map_or_else(Vec::new, |s| s.assets_of(AssetKind::Sound).map(|a| (a.name.clone(), a.file)).collect());
            (sounds, volume)
        };
        let none = sounds.is_empty().then(|| {
            div()
                .text_color(p.secondary)
                .child("No sounds yet. Admins add them from the server menu, under \"Emoji, stickers and sounds\".")
        });
        let tiles = sounds.into_iter().enumerate().map(|(n, (name, sound))| {
            let app = app.clone();
            Button::new(("sound", n)).icon(Icon::new(IconName::Volume2)).label(name).on_click(move |_, window, cx| {
                app.update(cx, |app, cx| {
                    let result = app.client.play_sound(sound);
                    app.report(result, window, cx);
                });
            })
        });
        let volumes = VOLUMES.map(|(level, label)| {
            let app = app.clone();
            Button::new(("board-volume", level as usize))
                .label(label)
                .accessibility_label(format!("Soundboard: {label}"))
                .small()
                .selected(level == volume)
                .when(level == volume, |this| this.primary())
                .on_click(move |_, window, cx| {
                    app.update(cx, |app, cx| {
                        let saved = app.client.node().set_setting(VOLUME, &level.to_string());
                        app.report(saved, window, cx);
                    });
                })
        });
        dialog.title("Soundboard").w(px(460.)).child(
            div()
                .flex()
                .flex_col()
                .gap_4()
                .children(none)
                .child(
                    div().id("sounds").max_h(px(320.)).overflow_y_scroll().flex().flex_wrap().gap_2().children(tiles),
                )
                .child(small_heading("HOW LOUD YOU HEAR THEM", cx))
                .child(div().flex().gap_2().children(volumes)),
        )
    });
}

fn board_volume(app: &Earlybird) -> u32 {
    let saved = app.client.node().setting(VOLUME).and_then(|v| v.parse().ok());
    saved.filter(|saved| VOLUMES.iter().any(|(volume, _)| volume == saved)).unwrap_or(NORMAL)
}

impl Earlybird {
    /// Plays a soundboard sound for us alone: one someone played to our channel, or one an admin listens to.
    pub fn hear_sound(&mut self, sound: PictureId, cx: &mut Context<Self>) {
        let volume = board_volume(self);
        // Not here yet, or turned off.
        let Some(data) = self.client.node().picture(&sound).filter(|_| volume > 0) else { return };
        // Test builds make no sound, and say so instead.
        if cfg!(feature = "driver") {
            eprintln!("soundboard: {} at {volume}%", crate::format::hex(&sound[..4]));
        }
        let output = self.client.node().setting(crate::voice::OUTPUT).filter(|id| !id.is_empty());
        cx.spawn(async move |this, cx| {
            let unpack = async move { unpack_sound(&data, volume as f32 / 100.0) };
            let Ok(samples) = cx.background_executor().spawn(unpack).await else { return };
            let samples = Arc::new(samples);
            let _ = this.update(cx, |app, _| match &app.call {
                Some(call) => call.session.play_board(samples.to_vec()),
                None if cfg!(feature = "driver") => {}
                None => earlybird_voice::play_alone(samples.to_vec(), output),
            });
        })
        .detach();
    }
}
