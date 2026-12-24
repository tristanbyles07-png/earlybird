//! Sound packs: choosing one, making one, and sending it to a friend as a file. They are kept beside our data.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, ensure};
use earlybird_core::now_ms;
use earlybird_voice::{Chime, MAX_CHIME_SECONDS, MAX_SOUND_PACK_BYTES, SoundPack};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::{Disableable, Icon, Sizable, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::files;
use crate::profile::pick_file;
use crate::settings::{self, Section};
use crate::theme::palette;

/// The setting for the pack in use, by its id. Nothing stands for Earlybird's own sounds.
const CHOSEN: &str = "sounds/pack";
const FOLDER: &str = "sounds";
pub const END: &str = "earlybird-sounds";
const MOST: usize = 50;

/// What each sound is for.
const WHEN: [(Chime, &str); 3] =
    [(Chime::Join, "Someone joins"), (Chime::Leave, "Someone leaves"), (Chime::Live, "Someone goes live")];

/// A pack we have, by the name of its file.
#[derive(Clone)]
pub struct Kept {
    pub id: String,
    pub pack: SoundPack,
}

fn read(path: &Path) -> Result<SoundPack> {
    let size = std::fs::metadata(path).context("cannot read that file")?.len();
    ensure!(size <= MAX_SOUND_PACK_BYTES as u64, "that is not a sound pack");
    SoundPack::read(&std::fs::read(path).context("cannot read that file")?)
}

fn place(data_dir: &Path, id: &str) -> PathBuf {
    data_dir.join(FOLDER).join(format!("{id}.{END}"))
}

/// The packs kept, the newest first. One that cannot be read is left out.
pub fn kept(data_dir: &Path) -> Vec<Kept> {
    let files = std::fs::read_dir(data_dir.join(FOLDER)).into_iter().flatten().flatten().map(|entry| entry.path());
    let files = files.filter(|path| path.extension().is_some_and(|end| end == END));
    let mut kept: Vec<Kept> = files
        .filter_map(|path| Some(Kept { id: path.file_stem()?.to_str()?.to_owned(), pack: read(&path).ok()? }))
        .collect();
    kept.sort_by(|one, other| other.id.cmp(&one.id));
    kept
}

impl Earlybird {
    /// Has the sounds of the chosen pack ready to play.
    pub fn load_sounds(&mut self, cx: &mut Context<Self>) {
        let chosen = self.client.node().setting(CHOSEN).unwrap_or_default();
        let pack = self.sounds.iter().find(|kept| kept.id == chosen).map(|kept| kept.pack.clone());
        self.chimes.sounds = Default::default();
        let Some(pack) = pack else { return };
        let unpacked = cx.background_executor().spawn(async move { Chime::ALL.map(|chime| pack.samples(chime)) });
        self.chimes.loading = cx.spawn(async move |this, cx| {
            let sounds = unpacked.await;
            let _ = this.update(cx, |app, _| app.chimes.sounds = sounds);
        });
    }

    fn use_sounds(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.client.node().set_setting(CHOSEN, id);
        self.report(result, window, cx);
        self.load_sounds(cx);
        cx.notify();
    }

    /// Keeps a pack, in place of the one with the same id, and uses it.
    fn keep_sounds(&mut self, id: String, pack: SoundPack, window: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let data = pack.write()?;
        let known = self.sounds.iter().position(|kept| kept.id == id);
        ensure!(known.is_some() || self.sounds.len() < MOST, "that is as many packs as fit, delete one first");
        std::fs::create_dir_all(self.data_dir.join(FOLDER)).context("cannot make a folder for sounds")?;
        std::fs::write(place(&self.data_dir, &id), data).context("cannot keep the sounds")?;
        match known {
            Some(n) => self.sounds[n].pack = pack,
            None => self.sounds.insert(0, Kept { id: id.clone(), pack }),
        }
        self.use_sounds(&id, window, cx);
        Ok(())
    }

    fn drop_sounds(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let gone = std::fs::remove_file(place(&self.data_dir, id)).context("cannot delete those sounds");
        if self.report(gone, window, cx) {
            self.sounds.retain(|kept| kept.id != id);
            if self.client.node().setting(CHOSEN).as_deref() == Some(id) {
                self.use_sounds("", window, cx);
            }
        }
        cx.notify();
    }

    fn open_sounds(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = pick_file("Open", cx);
        cx.spawn_in(window, async move |this, cx| {
            let pack = match picked.await {
                Ok(None) => return,
                Ok(Some(path)) => cx.background_executor().spawn(async move { read(&path) }).await,
                Err(error) => Err(error),
            };
            let _ = this.update_in(cx, |app, window, cx| {
                let result = pack.and_then(|pack| {
                    // The one we have already is used, not kept twice.
                    let known = app.sounds.iter().find(|kept| kept.pack == pack).map(|kept| kept.id.clone());
                    let name = pack.name.clone();
                    app.keep_sounds(known.unwrap_or_else(new_id), pack, window, cx).map(|()| name)
                });
                match result {
                    Ok(name) => {
                        let text = SharedString::from(format!("{name} is what you hear now"));
                        window.push_notification((NotificationType::Success, text), cx);
                    }
                    Err(error) => drop(app.report(Err(error), window, cx)),
                }
            });
        })
        .detach();
    }
}

fn new_id() -> String {
    format!("{:013}", now_ms())
}

/// The packs to choose from, for the settings.
pub fn chooser(app: &Entity<Earlybird>, cx: &App) -> Div {
    let p = palette(cx);
    let (chosen, kept) = {
        let app = app.read(cx);
        let chosen = app.client.node().setting(CHOSEN).unwrap_or_default();
        (chosen, app.sounds.clone())
    };
    let chosen = if kept.iter().any(|kept| kept.id == chosen) { chosen } else { String::new() };
    let packs = kept.into_iter().map(|kept| (kept.id, Some(kept.pack)));
    let rows = std::iter::once((String::new(), None)).chain(packs).enumerate().map(|(n, (id, pack))| {
        let on = id == chosen;
        let name = pack.as_ref().map_or("Earlybird".to_owned(), |pack| pack.name.clone());
        let choose = {
            let (app, id) = (app.clone(), id.clone());
            Button::new(("sounds-of", n))
                .ghost()
                .accessibility_label(format!("Sounds of {name}"))
                .flex_1()
                .min_w_0()
                .cursor_pointer()
                .child(settings::ring(on, cx))
                .child(div().flex_1().min_w_0().truncate().text_color(p.bright).child(name.clone()))
                .on_click(move |_, window, cx| app.update(cx, |app, cx| app.use_sounds(&id, window, cx)))
        };
        let tool = |id: &'static str, icon, label: String| {
            Button::new((id, n)).icon(Icon::new(icon)).ghost().small().tooltip(label.clone()).accessibility_label(label)
        };
        let tools =
            pack.map(|pack| {
                let [first, second, third] = [app.clone(), app.clone(), app.clone()];
                let (edited, sent, dropped) = ((id.clone(), pack.clone()), pack, id);
                div()
                    .flex()
                    .child(tool("edit-sounds", IconName::Pencil, format!("Change {name}")).on_click(
                        move |_, window, cx| {
                            window.close_dialog(cx);
                            first.update(cx, |_, cx| edit(Some(edited.clone()), window, cx));
                        },
                    ))
                    .child(tool("send-sounds", IconName::Save, format!("Save a file of {name}")).on_click(
                        move |_, window, cx| {
                            second.update(cx, |app, cx| match sent.write() {
                                Ok(data) => files::keep(&sent.name, END, data, window, cx),
                                Err(error) => drop(app.report(Err(error), window, cx)),
                            });
                        },
                    ))
                    .child(tool("drop-sounds", IconName::Trash, format!("Delete {name}")).on_click(
                        move |_, window, cx| third.update(cx, |app, cx| app.drop_sounds(&dropped, window, cx)),
                    ))
            });
        div()
            .rounded(px(4.))
            .bg(if on { p.active } else { p.surface })
            .pr_1()
            .flex()
            .items_center()
            .child(choose)
            .children(tools)
    });
    let hear = WHEN.map(|(chime, what)| {
        let app = app.clone();
        Button::new(what)
            .icon(Icon::new(IconName::Play))
            .label(what)
            .small()
            .on_click(move |_, _, cx| app.update(cx, |app, _| app.play_chime(chime)))
    });
    let (maker, opener) = (app.clone(), app.clone());
    let make = Button::new("make-sounds").icon(Icon::new(IconName::Music)).label("Make your own").on_click(
        move |_, window, cx| {
            window.close_dialog(cx);
            maker.update(cx, |_, cx| edit(None, window, cx));
        },
    );
    let open = Button::new("open-sounds")
        .label("Open a sound pack")
        .on_click(move |_, window, cx| opener.update(cx, |app, cx| app.open_sounds(window, cx)));
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(div().flex().gap_2().child(make).child(open))
        .child(div().flex().flex_col().gap_1().children(rows))
        .child(div().flex().flex_wrap().gap_2().children(hear))
}

/// Making a pack, or changing one.
struct Editor {
    app: Entity<Earlybird>,
    id: String,
    pack: SoundPack,
    name: Entity<InputState>,
    problem: Option<SharedString>,
    preparing: bool,
    work: Task<()>,
    _typing: Subscription,
}

fn edit(kept: Option<(String, SoundPack)>, window: &mut Window, cx: &mut Context<Earlybird>) {
    let app = cx.entity();
    let (id, pack) = kept.unwrap_or_else(|| (new_id(), SoundPack::default()));
    let editor = cx.new(|cx| {
        let name = cx.new(|cx| InputState::new(window, cx).default_value(pack.name.clone()).placeholder("Its name"));
        crate::dialogs::focus_later(&name, window, cx);
        let typing = cx.subscribe(&name, |this: &mut Editor, name, event, cx| {
            if let InputEvent::Change = event {
                (this.pack.name, this.problem) = (name.read(cx).value().trim().to_owned(), None);
                cx.notify();
            }
        });
        Editor { app, id, pack, name, problem: None, preparing: false, work: Task::ready(()), _typing: typing }
    });
    window.open_dialog(cx, move |dialog, _, _| dialog.title("Your sounds").w(px(520.)).child(editor.clone()));
}

impl Editor {
    fn pick(&mut self, chime: Chime, cx: &mut Context<Self>) {
        let picked = pick_file("Use", cx);
        self.problem = None;
        self.work = cx.spawn(async move |this, cx| {
            let samples = match picked.await {
                Ok(None) => return,
                Ok(Some(path)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.preparing = true;
                        cx.notify();
                    });
                    let read = async move { earlybird_screen::read_sound(&path, MAX_CHIME_SECONDS) };
                    cx.background_executor().spawn(read).await
                }
                Err(error) => Err(error),
            };
            let _ = this.update(cx, |this, cx| {
                this.preparing = false;
                let set = samples.and_then(|samples| this.pack.set(chime, &samples));
                this.problem = set.err().map(|error| format!("That did not work: {error:#}.").into());
                cx.notify();
            });
        });
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (id, pack) = (self.id.clone(), self.pack.clone());
        match self.app.update(cx, |app, cx| app.keep_sounds(id, pack, window, cx)) {
            Ok(()) => {
                window.close_dialog(cx);
                let app = self.app.clone();
                // Once this pop-up has gone.
                window.defer(cx, move |window, cx| {
                    app.update(cx, |app, cx| settings::open(app, Some(Section::Sounds), window, cx));
                });
            }
            Err(error) => self.problem = Some(format!("Not yet: {error:#}.").into()),
        }
        cx.notify();
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let rows = WHEN.into_iter().enumerate().map(|(n, (chime, what))| {
            let own = self.pack.has(chime);
            let listen = Button::new(("hear", n))
                .icon(Icon::new(IconName::Play))
                .ghost()
                .small()
                .accessibility_label(format!("Listen: {what}"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let sound = this.pack.samples(chime);
                    this.app.update(cx, |app, _| app.play_sound_of(chime, sound));
                }));
            let back = own.then(|| {
                Button::new(("own", n))
                    .icon(Icon::new(IconName::Undo2))
                    .ghost()
                    .small()
                    .tooltip("Use Earlybird's own")
                    .accessibility_label(format!("Use Earlybird's own: {what}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pack.clear(chime);
                        cx.notify();
                    }))
            });
            let pick = Button::new(("pick", n))
                .label("Pick a file")
                .small()
                .accessibility_label(format!("Pick a file: {what}"))
                .disabled(self.preparing)
                .on_click(cx.listener(move |this, _, _, cx| this.pick(chime, cx)));
            let now = if own { "Your sound" } else { "Earlybird's own" };
            div()
                .h(px(44.))
                .flex()
                .items_center()
                .gap_2()
                .child(listen)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_color(p.bright).child(what))
                        .child(div().text_size(px(12.)).text_color(p.muted).child(now)),
                )
                .children(back)
                .child(pick)
        });
        let rows: Vec<_> = rows.collect();
        let problem = self.problem.clone().map(|text| {
            div().id("sounds-problem").aria_label(text.clone()).test_support().text_color(p.danger).child(text)
        });
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(Input::new(&self.name))
            .child(div().flex().flex_col().children(rows))
            .child(div().text_size(px(12.)).text_color(p.muted).child(
                "MP3, WAV, M4A or FLAC. The first 5 seconds are kept, and made about as loud as any other sound.",
            ))
            .children(problem)
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("cancel").ghost().label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("keep-sounds")
                            .primary()
                            .label("Save and use them")
                            .disabled(self.preparing)
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            )
    }
}
