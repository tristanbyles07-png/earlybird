//! Folders and files in the chat: the cards they show as, sharing them and fetching them.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{Context as _, Result};
use earlybird_core::share::{downloads_folder, gather};
use earlybird_core::{EventId, Gathered, Key, Node, ServerId, ShareId, Shared, files_shared_in};
use earlybird_net::{Away, DownloadNow, DownloadState};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Disableable, Icon, Sizable, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::design::corner;
use crate::dialogs;
use crate::format::hex;
use crate::gallery::{Reel, draw, reel};
use crate::model::Who;
use crate::pictures::open_file;
use crate::sidebar::tool;
use crate::theme::{self, palette};
use crate::{shown, talks};

const WIDTH: f32 = 440.;
/// The room for a picture that is about to be shared.
const OFFERED: (f32, f32) = (412., 260.);
/// What the icon and the name have at least, before the buttons go below them.
const NAME: f32 = 200.;

/// As Windows counts them.
pub fn size(bytes: u64) -> String {
    let mut size = bytes as f64;
    for unit in ["bytes", "KB", "MB", "GB", "TB"] {
        if size < 1000. || unit == "TB" {
            return match unit {
                "bytes" if bytes == 1 => "1 byte".into(),
                "bytes" => format!("{bytes} bytes"),
                _ if size < 10. => format!("{size:.2} {unit}"),
                _ if size < 100. => format!("{size:.1} {unit}"),
                _ => format!("{size:.0} {unit}"),
            };
        }
        size /= 1024.;
    }
    String::new()
}

/// "1,234 files", or "1 file".
fn count(files: u64) -> String {
    let digits = files.to_string();
    let mut text = String::new();
    for (n, digit) in digits.chars().enumerate() {
        if n > 0 && (digits.len() - n).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    format!("{text} {}", if files == 1 { "file" } else { "files" })
}

/// About how long something takes.
fn about(seconds: f64) -> String {
    match seconds {
        s if s < 60. => "less than a minute".into(),
        s if s < 90. => "about a minute".into(),
        s if s < 90. * 60. => format!("about {:.0} minutes", s / 60.),
        s if s < 36. * 3600. => format!("about {:.0} hours", s / 3600.),
        s => format!("about {:.0} days", s / 86400.),
    }
}

fn describe(what: &Shared) -> String {
    if what.folder { format!("{} · {}", count(what.files), size(what.bytes)) } else { size(what.bytes) }
}

/// How far a download is, in words, and whether it can be told how far along.
fn progress(now: &DownloadNow, from: &str, online: bool) -> String {
    let total = now.download.what.bytes;
    let part = format!("{} of {}", size(now.done), size(total));
    match &now.download.state {
        DownloadState::Going if now.running && now.speed >= 1. => {
            let left = total.saturating_sub(now.done) as f64 / now.speed;
            format!("{part} · {}/s · {} left", size(now.speed as u64), about(left))
        }
        DownloadState::Going if now.running || online => format!("{part} · getting ready"),
        // Nobody asked for it, so nobody waits.
        DownloadState::Going if now.by_itself && now.done == 0 => {
            format!("{} · starts when {from} is online", describe(&now.download.what))
        }
        DownloadState::Going => format!("{part} · waiting for {from} to be online"),
        DownloadState::Paused => format!("{part} · paused"),
        DownloadState::Failed(why) => format!("Stopped: {why}"),
        DownloadState::Done if now.by_itself && now.download.missed.is_empty() => {
            format!("{} · here on this PC", describe(&now.download.what))
        }
        DownloadState::Done => {
            let folder = now.download.into.parent().and_then(|at| at.file_name());
            let at = folder.map_or_else(|| "this PC".into(), |name| name.to_string_lossy());
            match now.download.missed.len() {
                0 => format!("{} · saved in {at}", describe(&now.download.what)),
                // Only so many are listed.
                missed => {
                    let files = if missed >= 100 { "Many files".into() } else { count(missed as u64) };
                    format!("Saved in {at}. {files} had changed and did not come along")
                }
            }
        }
    }
}

/// Where something of ours is for people who are away, in words.
fn away(what: &Shared, away: &Away, name_of: impl Fn(&Key) -> String) -> String {
    let names = |people: &[Key]| match people.len() {
        1..=3 => people.iter().map(&name_of).collect::<Vec<_>>().join(", "),
        more => format!("{more} people"),
    };
    let what = describe(what);
    match away {
        Away::Leaving(who, part) => format!("{what} · leaving it for {}, {:.0}%", names(who), part * 100.),
        Away::Waiting(who) => {
            format!("{what} · waiting for {} in the mailbox. You can close Earlybird.", names(who))
        }
    }
}

fn name_of(node: &Node, server: Option<ServerId>, key: &Key) -> SharedString {
    Who::find(node, server, key).map_or_else(|| "someone".into(), |who| who.name)
}

/// The card for something shared by `from`.
pub fn card(app: &Earlybird, what: &Shared, from: Key, cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    let (mine, name, here) = {
        let node = app.client.node();
        (from == node.me(), name_of(&node, app.server, &from), node.my_share(&what.id).is_some())
    };
    let now = app.client.download_of(&what.id).filter(|_| !mine);
    let online = app.client.is_online(&from);
    let id = what.id;
    let press = |button: Button, act: fn(&mut Earlybird, ShareId, &mut Window, &mut Context<Earlybird>)| {
        button.on_click(cx.listener(move |app, _, window, cx| act(app, id, window, cx)))
    };
    let small = |id: &'static str, icon, tip: &'static str| tool(id, icon, tip).small();
    let give_up = |id| small(id, IconName::X, "Give up this download");

    let mut bar = None;
    let mut buttons = Vec::new();
    let about = if mine {
        if here {
            let who = app.client.fetching_from_us(&id);
            buttons.push(press(small("show", IconName::FolderOpen, "Show it on this PC"), Earlybird::show_my_share));
            buttons.push(press(small("stop", IconName::CircleX, "Stop sharing it"), |_, id, window, cx| {
                dialogs::confirm(
                    "Stop sharing this?",
                    "Nobody can download it from then on. What people have downloaded already stays theirs.",
                    "Stop sharing",
                    move |app, window, cx| {
                        let result = app.client.node().stop_sharing_files(&id);
                        app.report(result, window, cx);
                    },
                    window,
                    cx,
                );
            }));
            match who.as_slice() {
                [] => match app.client.away_with(&id) {
                    Some(how) => {
                        let node = app.client.node();
                        away(what, &how, |key| name_of(&node, app.server, key).to_string())
                    }
                    None => format!("{} · shared from this PC", describe(what)),
                },
                [one] => {
                    format!("{} · {} is downloading it", describe(what), name_of(&app.client.node(), app.server, one))
                }
                many => format!("{} · {} people are downloading it", describe(what), many.len()),
            }
        } else {
            format!("{} · no longer shared", describe(what))
        }
    } else if let Some(now) = &now {
        let part = if what.bytes == 0 { 1. } else { now.done as f32 / what.bytes as f32 };
        match now.download.state {
            DownloadState::Going => {
                bar = Some((part, p.accent));
                if !now.by_itself {
                    buttons.push(press(small("pause", IconName::Pause, "Pause"), |app, id, window, cx| {
                        let result = app.client.pause_download(&id);
                        app.report(result, window, cx);
                    }));
                }
                buttons.push(press(give_up("give-up"), Earlybird::give_up_download));
            }
            DownloadState::Paused | DownloadState::Failed(_) => {
                bar = Some((part, p.muted));
                buttons.push(press(small("resume", IconName::Play, "Go on"), |app, id, window, cx| {
                    let result = app.client.resume_download(&id);
                    app.report(result, window, cx);
                }));
                buttons.push(press(give_up("give-up"), Earlybird::give_up_download));
            }
            DownloadState::Done if now.by_itself => {
                buttons.push(press(
                    small("save-to", IconName::FolderInput, "Save it in a folder of your choice"),
                    |_, id, window, cx| choose_and_save(id, window, cx),
                ));
                let save = Button::new("save").primary().small().label("Save");
                buttons.push(press(save, |app, id, window, cx| app.save_kept(id, downloads(), window, cx)));
            }
            DownloadState::Done => {
                let open = Button::new("open").label(if what.folder { "Open" } else { "Show" }).small();
                buttons.push(press(open, Earlybird::open_download));
            }
        }
        progress(now, &name, online)
    } else {
        let card = what.clone();
        buttons.push(small("save-to", IconName::FolderInput, "Download to a folder of your choice").on_click(
            cx.listener({
                let card = card.clone();
                move |_, _, window, cx| choose_and_download(from, card.clone(), window, cx)
            }),
        ));
        buttons.push(Button::new("download").primary().small().label("Download").on_click(cx.listener(
            move |app, _, window, cx| {
                let folder = downloads();
                app.download(from, card.clone(), folder, window, cx);
            },
        )));
        let when = if online { String::new() } else { format!(" · starts when {name} is online") };
        format!("{}{when}", describe(what))
    };
    let icon = if what.folder { IconName::Folder } else { IconName::File };
    let buttons =
        (!buttons.is_empty()).then(|| div().flex_none().ml_auto().flex().items_center().gap_1().children(buttons));
    div()
        .id(SharedString::from(hex(&id[..8])))
        .role(Role::Article)
        .aria_label(format!("{}: {about}", what.name))
        .test_support()
        .my_1()
        .w(px(WIDTH))
        .max_w_full()
        .p_3()
        .flex()
        .flex_col()
        .gap_2()
        .rounded(corner(8., cx))
        .border_1()
        .border_color(p.border)
        .bg(p.surface)
        .child(
            // Where there is little room, as beside a stream, the buttons would leave the name a few letters.
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x_3()
                .gap_y_2()
                .child(
                    div()
                        .flex_1()
                        .flex_basis(px(NAME))
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(Icon::new(icon).flex_none().size(px(30.)).text_color(p.accent))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .id("file-name")
                                        .test_support()
                                        .truncate()
                                        .text_size(px(15.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.bright)
                                        .child(what.name.clone()),
                                )
                                .child(div().text_size(px(13.)).text_color(p.secondary).child(about)),
                        ),
                )
                .children(buttons),
        )
        .children(bar.map(|(part, colour)| {
            div()
                .h(px(4.))
                .w_full()
                .rounded_full()
                .bg(p.field)
                .child(div().h_full().rounded_full().bg(colour).w(relative(part.clamp(0., 1.))))
        }))
        .into_any_element()
}

/// Where downloads go when nothing else is said. Tests have a place of their own.
pub fn downloads() -> Result<PathBuf> {
    match std::env::var_os("EARLYBIRD_TEST_DOWNLOADS").filter(|_| cfg!(feature = "driver")) {
        Some(folder) => Ok(folder.into()),
        None => downloads_folder(),
    }
}

/// Asks for folders or files. A build that tests can drive takes what it was told.
pub fn pick(folders: bool, button: &'static str, cx: &mut App) -> Task<Result<Vec<PathBuf>>> {
    if cfg!(feature = "driver") {
        let told = std::env::var_os("EARLYBIRD_TEST_SHARE").map(PathBuf::from);
        return Task::ready(Ok(told.into_iter().collect()));
    }
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: !folders,
        directories: folders,
        multiple: !folders,
        prompt: Some(button.into()),
    });
    cx.background_executor().spawn(async move { Ok(picked.await??.unwrap_or_default()) })
}

/// A name for new files in `folder`, one with each of `ends`, that is never one of something that is there.
pub fn free_name(folder: &Path, name: &str, ends: &[&str]) -> Result<String> {
    let safe: String = name.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '_' }).collect();
    let stem = match safe.trim() {
        "" => "Earlybird",
        stem => stem,
    };
    let free = |stem: &String| ends.iter().all(|end| !folder.join(format!("{stem}.{end}")).exists());
    let numbered = (2..1000).map(|n| format!("{stem} ({n})"));
    std::iter::once(stem.to_owned()).chain(numbered).find(free).context("no name is free in that folder")
}

/// Asks for a folder, and writes a file there.
pub fn keep(name: &str, end: &'static str, data: Vec<u8>, window: &mut Window, cx: &mut Context<Earlybird>) {
    let (picked, name) = (pick(true, "Save it here", cx), name.to_owned());
    cx.spawn_in(window, async move |this, cx| {
        let written = match picked.await.map(|folders| folders.into_iter().next()) {
            Ok(None) => return,
            Ok(Some(folder)) => {
                let write = async move {
                    let file = folder.join(format!("{}.{end}", free_name(&folder, &name, &[end])?));
                    std::fs::write(&file, data).with_context(|| format!("cannot write to {}", folder.display()))?;
                    Ok(file)
                };
                cx.background_executor().spawn(write).await
            }
            Err(error) => Err(error),
        };
        let _ = this.update_in(cx, |app, window, cx| match written {
            Ok(file) => {
                let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let note = Notification::success(format!("Saved as {name}. Click here to see it."))
                    .on_click(move |_, _, cx| cx.reveal_path(&file));
                window.push_notification(note, cx);
            }
            Err(error) => {
                app.report(Err(error), window, cx);
            }
        });
    })
    .detach();
}

fn choose_and_save(id: ShareId, window: &mut Window, cx: &mut Context<Earlybird>) {
    let picked = pick(true, "Save it here", cx);
    cx.spawn_in(window, async move |this, cx| {
        let folder = picked.await;
        let _ = this.update_in(cx, |app, window, cx| match folder.map(|mut paths| paths.pop()) {
            Ok(Some(folder)) => app.save_kept(id, Ok(folder), window, cx),
            Ok(None) => {}
            Err(error) => {
                app.report(Err(error), window, cx);
            }
        });
    })
    .detach();
}

fn choose_and_download(from: Key, what: Shared, window: &mut Window, cx: &mut Context<Earlybird>) {
    let picked = pick(true, "Download here", cx);
    cx.spawn_in(window, async move |this, cx| {
        let folder = picked.await;
        let _ = this.update_in(cx, |app, window, cx| match folder.map(|mut paths| paths.pop()) {
            Ok(Some(folder)) => app.download(from, what, Ok(folder), window, cx),
            Ok(None) => {}
            Err(error) => {
                app.report(Err(error), window, cx);
            }
        });
    })
    .detach();
}

impl Earlybird {
    fn download(
        &mut self,
        from: Key,
        what: Shared,
        folder: Result<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = folder.and_then(|folder| self.client.download(from, what, &folder));
        self.report(result, window, cx);
    }

    /// Moves something that came by itself to where the person wants it.
    fn save_kept(&mut self, id: ShareId, folder: Result<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let folder = match folder {
            Ok(folder) => folder,
            Err(error) => {
                self.report(Err(error), window, cx);
                return;
            }
        };
        let saved = self.client.save_kept(id, folder);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(saved) = saved.recv().await else { return };
            let _ = this.update_in(cx, |app, window, cx| match saved {
                Ok(at) => {
                    let name = at.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    let note = Notification::success(format!("Saved as {name}. Click here to see it."))
                        .on_click(move |_, _, cx| cx.reveal_path(&at));
                    window.push_notification(note, cx);
                }
                Err(error) => {
                    app.report(Err(error), window, cx);
                }
            });
        })
        .detach();
    }

    fn give_up_download(&mut self, id: ShareId, window: &mut Window, cx: &mut Context<Self>) {
        let some = self.client.download_of(&id).is_some_and(|now| now.done > 0);
        let forget = move |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            let result = app.client.forget_download(&id);
            app.report(result, window, cx);
        };
        if !some {
            return forget(self, window, cx);
        }
        dialogs::confirm(
            "Give up this download?",
            "Files that have arrived entirely stay where they are. Downloading it again starts from the beginning.",
            "Give up",
            forget,
            window,
            cx,
        );
    }

    fn show_my_share(&mut self, id: ShareId, _: &mut Window, cx: &mut Context<Self>) {
        let node = self.client.node();
        let Some(root) = node.my_share(&id) else { return };
        cx.open_with_system(&root);
    }

    fn open_download(&mut self, id: ShareId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(now) = self.client.download_of(&id) else { return };
        let at = &now.download.into;
        if !at.exists() {
            // So that it can be downloaded again.
            let result = self.client.forget_download(&id);
            window.push_notification((NotificationType::Info, SharedString::from("It is not there any more")), cx);
            self.report(result, window, cx);
        } else if now.download.what.folder {
            cx.open_with_system(at);
        } else {
            // Never opened outright: it could be a program.
            cx.reveal_path(at);
        }
    }

    /// Says so when something has arrived.
    pub fn on_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let all = self.client.downloads();
        // Those that come by themselves came with a message, which says enough.
        let going = |now: &&DownloadNow| now.download.state == DownloadState::Going && !now.by_itself;
        let still: BTreeSet<ShareId> = all.iter().filter(going).map(|now| now.download.what.id).collect();
        for now in &all {
            let id = now.download.what.id;
            if !self.arriving.contains(&id) || still.contains(&id) {
                continue;
            }
            let name = &now.download.what.name;
            let app = cx.entity();
            let news = match &now.download.state {
                DownloadState::Done => Notification::success(format!("{name} has arrived. Click here to open it."))
                    .on_click(move |_, window, cx| app.update(cx, |app, cx| app.open_download(id, window, cx))),
                DownloadState::Failed(why) => Notification::error(format!("{name} did not arrive: {why}.")),
                _ => continue,
            };
            window.push_notification(news, cx);
        }
        self.arriving = still;
        self.tell_outside(cx, |_, _, cx| cx.notify());
        cx.notify();
    }
}

/// The button beside the message box, to share something.
pub fn button(cx: &mut Context<Earlybird>) -> impl IntoElement + use<> {
    let app = cx.entity();
    let button = tool("share-files", IconName::CirclePlus, "Share a folder or files");
    // On a page of its own colour, that of the theme may not show.
    let button = button.when_some(theme::here(), |button, p| button.text_color(p.secondary));
    button.dropdown_menu(move |menu, _, _| {
        let item = |label: &'static str, icon: IconName, folders: bool| {
            let app = app.clone();
            PopupMenuItem::new(label).icon(Icon::new(icon)).on_click(move |_, window, cx| {
                app.update(cx, |_, cx| {
                    let picked = pick(folders, "Share", cx);
                    cx.spawn_in(window, async move |this, cx| {
                        let picked = picked.await;
                        let _ = this.update_in(cx, |app, window, cx| match picked {
                            Ok(paths) if paths.is_empty() => {}
                            Ok(paths) => offer(app, paths, window, cx),
                            Err(error) => {
                                app.report(Err(error), window, cx);
                            }
                        });
                    })
                    .detach();
                });
            })
        };
        menu.item(item("Share a folder", IconName::Folder, true)).item(item("Share files", IconName::File, false))
    })
}

/// How far the listing is. Stops it when nobody waits for it any more.
#[derive(Default)]
struct Listing {
    files: AtomicU64,
    bytes: AtomicU64,
    stop: AtomicBool,
}

struct StopListing(Arc<Listing>);

impl Drop for StopListing {
    fn drop(&mut self) {
        self.0.stop.store(true, Ordering::Relaxed);
    }
}

/// What is about to be shared, while it is looked through and until it is confirmed.
struct Offer {
    app: Entity<Earlybird>,
    place: ServerId,
    channel: EventId,
    /// Who will be able to fetch it.
    who: SharedString,
    listing: StopListing,
    /// What it looks like, if it is a picture.
    look: Option<Arc<Reel>>,
    /// A file made for this alone, which goes away again if it is not shared.
    made: Option<PathBuf>,
    found: Option<Result<Gathered>>,
    focus: FocusHandle,
    _work: Task<()>,
}

impl Drop for Offer {
    fn drop(&mut self) {
        if let Some(made) = self.made.take() {
            let _ = std::fs::remove_file(made);
        }
    }
}

/// Looks through these and asks whether to share them here.
pub fn offer(app: &mut Earlybird, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Earlybird>) {
    offer_made(app, paths, None, window, cx);
}

/// The same. `made` is a file that was only made to be shared.
pub fn offer_made(
    app: &mut Earlybird,
    paths: Vec<PathBuf>,
    made: Option<PathBuf>,
    window: &mut Window,
    cx: &mut Context<Earlybird>,
) {
    let Some((place, channel)) = app.server.zip(app.channel) else { return };
    let who = {
        let node = app.client.node();
        let talk = node.talk(&place).is_some();
        let name = if talk { talks::title(&node, &place) } else { String::new() };
        match node.server(&place) {
            _ if talk => format!("Only {name} can download it"),
            Some(state) => format!("Everyone on {} can download it", state.name),
            None => return,
        }
    };
    let keep_out = app.data_dir.clone();
    let picture = match paths.as_slice() {
        [one] if shown::is_picture_file(one) => Some(one.clone()),
        _ => None,
    };
    let room = (app.gallery.pixels(OFFERED.0), app.gallery.pixels(OFFERED.1));
    let app = cx.entity();
    let listing = Arc::new(Listing::default());
    let offer = cx.new(|cx| {
        let gathering = cx.background_executor().spawn({
            let listing = listing.clone();
            async move {
                gather(&paths, &keep_out, &mut |files, bytes| {
                    listing.files.store(files, Ordering::Relaxed);
                    listing.bytes.store(bytes, Ordering::Relaxed);
                    !listing.stop.load(Ordering::Relaxed)
                })
            }
        });
        if let Some(picture) = picture {
            let opened = cx.background_executor().spawn(async move { open_file(&picture, room).map(reel) });
            cx.spawn(async move |this, cx| {
                let look = opened.await.ok();
                let _ = this.update(cx, |this: &mut Offer, cx| {
                    this.look = look;
                    cx.notify();
                });
            })
            .detach();
        }
        let work = cx.spawn(async move |this, cx| {
            let counting = cx.spawn({
                let this = this.clone();
                async move |cx| {
                    while this.update(cx, |_: &mut Offer, cx| cx.notify()).is_ok() {
                        cx.background_executor().timer(Duration::from_millis(150)).await;
                    }
                }
            });
            let found = gathering.await;
            drop(counting);
            let _ = this.update(cx, |this, cx| {
                this.found = Some(found);
                cx.notify();
            });
        });
        let (who, listing, focus) = (who.into(), StopListing(listing), cx.focus_handle());
        Offer { app, place, channel, who, listing, look: None, made, found: None, focus, _work: work }
    });
    // The keyboard comes along once the pop-up is open, so that Enter shares it.
    let focus = offer.read(cx).focus.clone();
    window.defer(cx, move |window, cx| focus.focus(window, cx));
    window.open_dialog(cx, move |dialog, _, _| {
        let on_enter = offer.clone();
        dialog.title("Share").w(px(460.)).child(offer.clone()).on_ok(move |_, window, cx| {
            on_enter.update(cx, |offer, cx| offer.share(window, cx));
            false
        })
    });
}

/// After a key was pressed, gpui takes nothing to be under the pointer until the mouse moves. It does not count files held
/// over the window as that, so they could not be dropped after writing. This moves the mouse to where they are.
pub fn notice_files_held() -> impl IntoElement {
    let listen = |_, (), window: &mut Window, _: &mut App| {
        window.on_mouse_event(|event: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture && window.last_input_was_keyboard() && cx.has_active_drag() {
                let event = event.clone();
                window.defer(cx, |window, cx| {
                    window.dispatch_event(PlatformInput::MouseMove(event), cx);
                });
            }
        });
    };
    canvas(|_, _, _| (), listen).absolute().size_0()
}

/// Tests have no hand to drag something over the window with, so two keys stand in: F9 holds what they share above the
/// pointer, and F10 lets go of it there.
#[cfg(feature = "driver")]
pub fn stand_in_for_a_hand(event: &KeyDownEvent, window: &mut Window, cx: &mut App) {
    let let_go = match event.keystroke.key.as_str() {
        "f9" => false,
        "f10" => true,
        _ => return,
    };
    window.defer(cx, move |window, cx| {
        let position = window.mouse_position();
        if let_go {
            // Windows says once more where it is before it is dropped.
            window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Pending { position }), cx);
            window.defer(cx, move |window, cx| {
                window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Submit { position }), cx);
            });
        } else {
            let dragged = std::env::var_os("EARLYBIRD_TEST_SHARE").map(PathBuf::from);
            let paths = ExternalPaths(dragged.into_iter().collect());
            window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Entered { position, paths }), cx);
        }
    });
}

impl Offer {
    fn share(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Ok(found)) = &self.found else { return };
        let (place, channel) = (self.place, self.channel);
        self.app.update(cx, |app, cx| {
            let result = app.client.act(place, |node| node.share_files(place, channel, found));
            if app.report(result, window, cx) {
                self.made = None;
                app.list.scroll_to_end();
                window.close_dialog(cx);
            }
            app.focus_composer(window, cx);
        });
    }
}

impl Render for Offer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let line = |text: String| div().text_color(p.secondary).child(text);
        let body = match &self.found {
            None => {
                let listing = &self.listing.0;
                let (files, bytes) = (listing.files.load(Ordering::Relaxed), listing.bytes.load(Ordering::Relaxed));
                div().child(line(format!("Looking through it… {}, {}", count(files), size(bytes))))
            }
            Some(Err(error)) => div().text_color(p.danger).child(format!("That cannot be shared: {error:#}.")),
            Some(Ok(found)) => {
                let icon = if found.shared.folder { IconName::Folder } else { IconName::File };
                let title = div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .p_3()
                    .rounded(corner(8., cx))
                    .bg(p.surface)
                    .child(Icon::new(icon).flex_none().size(px(30.)).text_color(p.accent))
                    .child(
                        div()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.bright)
                                    .child(found.shared.name.clone()),
                            )
                            .child(line(describe(&found.shared)).text_size(px(13.))),
                    );
                let about = format!(
                    "{}, straight from this PC, whenever you both have Earlybird open. Keep it where it is: files you \
                     change or move can no longer be downloaded.",
                    self.who
                );
                let left_out = (found.left_out_count > 0).then(|| {
                    let more = found.left_out_count - found.left_out.len();
                    let names = found.left_out.iter().map(|name| div().truncate().child(name.clone()));
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(line(format!(
                            "Left out, as they are links, cannot be read, or belong to Earlybird: {}",
                            found.left_out_count
                        )))
                        .child(
                            div()
                                .max_h(px(96.))
                                .px_2()
                                .py_1()
                                .rounded(corner(6., cx))
                                .bg(p.rail)
                                .text_size(px(13.))
                                .text_color(p.muted)
                                .overflow_y_scrollbar()
                                .children(names)
                                .when(more > 0, |this| this.child(format!("and {more} more"))),
                        )
                });
                let look = self.look.as_ref().and_then(|look| {
                    let (w, h) = shown::laid_out(look, window.scale_factor());
                    let picture = draw(look, true, |image| image.rounded(corner(8., cx)), cx)?;
                    Some(div().flex().justify_center().child(div().w(w).h(h).child(picture)))
                });
                div().flex().flex_col().gap_3().children(look).child(title).child(line(about)).children(left_out)
            }
        };
        let ready = matches!(self.found, Some(Ok(_)));
        div().track_focus(&self.focus).flex().flex_col().gap_4().child(body).child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(Button::new("cancel").ghost().label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
                .child(
                    Button::new("share")
                        .primary()
                        .label("Share")
                        .disabled(!ready)
                        .on_click(cx.listener(|this, _, window, cx| this.share(window, cx))),
                ),
        )
    }
}

/// Everything we share and fetch, wherever it was posted.
pub fn overview(app: &Earlybird, cx: &mut Context<Earlybird>) -> [Vec<AnyElement>; 2] {
    let (me, shares) = {
        let node = app.client.node();
        (node.me(), node.my_shares())
    };
    let shares = shares.iter().map(|what| card(app, what, me, cx)).collect();
    let downloads = app.client.downloads();
    let downloads = downloads.iter().map(|now| card(app, &now.download.what, now.download.from, cx)).collect();
    [shares, downloads]
}

/// The cards in a message.
pub fn cards(app: &Earlybird, text: &str, from: Key, pointed: bool, cx: &mut Context<Earlybird>) -> Vec<AnyElement> {
    let one = |what| shown::view(app, &what, from, pointed, cx).unwrap_or_else(|| card(app, &what, from, cx));
    files_shared_in(text).map(one).collect()
}

#[cfg(test)]
mod tests {
    use earlybird_core::Shared;
    use earlybird_net::Away;

    #[test]
    fn a_card_says_when_one_can_close() {
        let what = Shared { id: [1; 32], folder: false, name: "Trip.zip".into(), bytes: 50_541_363, files: 1 };
        let say = |away| super::away(&what, &away, |key| ["Bo", "Cy", "Dee", "Eve"][key[0] as usize].into());
        assert_eq!(say(Away::Leaving(vec![[0; 32]], 0.4)), "48.2 MB · leaving it for Bo, 40%");
        let both = "48.2 MB · waiting for Bo, Cy in the mailbox. You can close Earlybird.";
        assert_eq!(say(Away::Waiting(vec![[0; 32], [1; 32]])), both);
        let all = "48.2 MB · waiting for 4 people in the mailbox. You can close Earlybird.";
        assert_eq!(say(Away::Waiting((0..4).map(|n| [n; 32]).collect())), all);
    }

    #[test]
    fn sizes_and_times_read_well() {
        let sizes = [0, 1, 999, 1000, 1024, 123_456, 9_999_999, 1_500_000_000, 700_000_000_000, 5_000_000_000_000_000];
        let words = ["0 bytes", "1 byte", "999 bytes", "0.98 KB", "1.00 KB", "121 KB", "9.54 MB", "1.40 GB", "652 GB"];
        for (bytes, words) in sizes.into_iter().zip(words) {
            assert_eq!(super::size(bytes), words);
        }
        assert_eq!(super::size(sizes[9]), "4547 TB");
        assert_eq!(super::count(1), "1 file");
        assert_eq!(super::count(1_234_567), "1,234,567 files");
        assert_eq!(super::count(123), "123 files");
        assert_eq!(super::about(30.), "less than a minute");
        assert_eq!(super::about(600.), "about 10 minutes");
        assert_eq!(super::about(7200.), "about 2 hours");
        assert_eq!(super::about(864000.), "about 10 days");
    }
}
