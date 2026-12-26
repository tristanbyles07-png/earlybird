//! Pictures and videos among what is shared: seen in the conversation once they are on this PC, and pasted into it.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, ensure};
use chrono::Local;
use earlybird_core::{Key, Shared};
use earlybird_net::DownloadState;
#[cfg(feature = "driver")]
use earlybird_voice::keys;
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;
use image::{Delay, Frame, RgbaImage};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, GetObjectW, HBITMAP,
    ReleaseDC,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::{
    FOLDERID_Pictures, IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_THUMBNAILONLY,
};
use windows::core::HSTRING;

use crate::app::Earlybird;
use crate::design::corner;
use crate::ease::Reachable;
use crate::files::{self, card};
use crate::format::hex;
use crate::gallery::{Reel, draw};
use crate::install::known;
use crate::pictures::{from_clipboard, open_file};

/// The most room one takes in the conversation.
const WIDTH: f32 = 420.;
const HEIGHT: f32 = 320.;
/// What it leaves free of the window when it is shown large, for its card and the edge.
const AROUND: (f32, f32) = (96., 240.);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Picture,
    Video,
}

/// Going by the name. What is in it decides whether there is anything to see.
fn kind_of(name: &str) -> Option<Kind> {
    match Path::new(name).extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" => Some(Kind::Picture),
        "mp4" | "m4v" | "mov" | "mkv" | "webm" | "avi" | "wmv" => Some(Kind::Video),
        _ => None,
    }
}

pub fn is_picture_file(path: &Path) -> bool {
    path.file_name().and_then(|name| name.to_str()).and_then(kind_of) == Some(Kind::Picture)
}

/// How large it is on the screen.
pub fn laid_out(reel: &Reel, scale: f32) -> (Pixels, Pixels) {
    let (w, h) = reel.size();
    (px(w as f32 / scale), px(h as f32 / scale))
}

/// Where it is on this PC, if all of it is.
fn place_of(app: &Earlybird, what: &Shared, from: Key) -> Option<PathBuf> {
    let node = app.client.node();
    if from == node.me() {
        return Some(node.my_share(&what.id)?.join(&what.name));
    }
    drop(node);
    let now = app.client.download_of(&what.id)?;
    (now.download.state == DownloadState::Done).then_some(now.download.into)
}

fn look(
    app: &Earlybird,
    what: &Shared,
    from: Key,
    room: (u32, u32),
    cx: &mut Context<Earlybird>,
) -> Option<std::sync::Arc<Reel>> {
    let kind = kind_of(&what.name).filter(|_| !what.folder)?;
    let open = move |path: &Path| match kind {
        Kind::Picture => open_file(path, room),
        Kind::Video => still_of(path, room),
    };
    app.shared_picture(what.id, room.0, || place_of(app, what, from), open, cx)
}

/// What is shown of it in the conversation, if there is anything to see yet.
pub fn view(
    app: &Earlybird,
    what: &Shared,
    from: Key,
    pointed: bool,
    cx: &mut Context<Earlybird>,
) -> Option<AnyElement> {
    let room = (app.gallery.pixels(WIDTH), app.gallery.pixels(HEIGHT));
    let reel = look(app, what, from, room, cx)?;
    let video = kind_of(&what.name) == Some(Kind::Video);
    let (w, h) = laid_out(&reel, app.gallery.scale);
    let picture = draw(&reel, pointed || app.always_move, |image| image.rounded(corner(12., cx)), cx)?;
    let play = video.then(|| {
        let button = div()
            .size(px(56.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(black().opacity(0.6))
            .text_color(white())
            .child(Icon::new(IconName::Play).size(px(26.)));
        div().absolute().inset_0().flex().items_center().justify_center().child(button)
    });
    let label = if video { format!("Play {}", what.name) } else { format!("Picture {}", what.name) };
    let (one, id) = (what.clone(), SharedString::from(format!("shown-{}", hex(&what.id[..8]))));
    Some(
        div()
            .id(id)
            .aria_label(label)
            .test_support()
            .relative()
            .my_1()
            .w(w)
            .max_w_full()
            .aspect_ratio(w / h)
            .cursor_pointer()
            .reachable(cx)
            .child(picture)
            .children(play)
            .on_click(cx.listener(move |app, _, window, cx| {
                if video {
                    // By its name it is a video, so what plays videos opens it.
                    if let Some(at) = place_of(app, &one, from) {
                        cx.open_with_system(&at);
                    }
                } else {
                    show_large(app, one.clone(), from, window, cx);
                }
            }))
            .into_any_element(),
    )
}

/// The picture as large as the window allows, with its card below.
fn show_large(app: &Earlybird, what: Shared, from: Key, window: &mut Window, cx: &mut Context<Earlybird>) {
    let app_there = cx.entity();
    let free = window.viewport_size();
    let (wide, high) = ((free.width.as_f32() - AROUND.0).max(200.), (free.height.as_f32() - AROUND.1).max(160.));
    let room = (app.gallery.pixels(wide), app.gallery.pixels(high));
    window.open_dialog(cx, move |dialog, window, cx| {
        let scale = window.scale_factor();
        let (large, card, failed) = app_there.update(cx, |app, cx| {
            let large = look(app, &what, from, room, cx);
            (large, card(app, &what, from, cx), app.cannot_be_shown(what.id, room.0))
        });
        let (w, h) = large.as_ref().map_or((px(WIDTH), px(HEIGHT)), |reel| laid_out(reel, scale));
        let picture = large.and_then(|reel| draw(&reel, true, |image| image.rounded(corner(8., cx)), cx));
        let note = failed.then_some("It cannot be shown.");
        let place = div()
            .id("large-picture")
            .aria_label(format!("{} in full", what.name))
            .test_support()
            .w(w)
            .h(h)
            .children(picture)
            .children(note);
        // Wide enough for the card too.
        dialog
            .title(what.name.clone())
            .w((w + px(34.)).max(px(480.)))
            .child(div().flex().flex_col().gap_3().child(div().flex().justify_center().child(place)).child(card))
    });
}

/// A picture out of a video, the one that Windows shows for it in a folder.
fn still_of(path: &Path, room: (u32, u32)) -> Result<Vec<Frame>> {
    struct Com;
    impl Drop for Com {
        fn drop(&mut self) {
            // SAFETY: only made after `CoInitializeEx` went well on this thread.
            unsafe { CoUninitialize() };
        }
    }
    struct Bitmap(HBITMAP);
    impl Drop for Bitmap {
        fn drop(&mut self) {
            // SAFETY: it is ours, and nothing uses it any more.
            let _ = unsafe { DeleteObject(self.0.into()) };
        }
    }
    // SAFETY: ended by `Com`, on this same thread.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
    let _com = Com;
    let size = SIZE { cx: room.0 as i32, cy: room.1 as i32 };
    // SAFETY: `path` lives on through the call.
    let item: IShellItemImageFactory = unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }?;
    // SAFETY: what it hands over is ours, and `Bitmap` frees it.
    let bitmap = Bitmap(unsafe { item.GetImage(size, SIIGBF_THUMBNAILONLY) }.context("there is no picture of it")?);
    let mut about = BITMAP::default();
    // SAFETY: the size given is that of what is filled in.
    unsafe { GetObjectW(bitmap.0.into(), size_of::<BITMAP>() as i32, Some((&raw mut about).cast())) };
    let (w, h) = (about.bmWidth, about.bmHeight.abs());
    ensure!((1..=8192).contains(&w) && (1..=8192).contains(&h), "a picture of an unexpected size");
    let mut format = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            // From the top down.
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = vec![0u8; w as usize * h as usize * 4];
    // SAFETY: there is room for `h` rows of `w` pixels, four bytes each, which is what `format` asks for.
    let rows = unsafe {
        let screen = GetDC(None);
        let into = Some(pixels.as_mut_ptr().cast());
        let rows = GetDIBits(screen, bitmap.0, 0, h as u32, into, &mut format, DIB_RGB_COLORS);
        ReleaseDC(None, screen);
        rows
    };
    ensure!(rows == h, "the picture of it did not come through");
    // Blue comes first already, as it is drawn. A video has nothing one could see through.
    pixels.iter_mut().skip(3).step_by(4).for_each(|alpha| *alpha = 255);
    let picture = RgbaImage::from_raw(w as u32, h as u32, pixels).context("the picture has another size")?;
    Ok(vec![Frame::from_parts(picture, 0, 0, Delay::from_numer_denom_ms(0, 1))])
}

/// Where pictures go that were copied and not saved anywhere. Tests have a place of their own.
fn pasted_folder() -> Result<PathBuf> {
    let folder = match std::env::var_os("EARLYBIRD_TEST_DOWNLOADS").filter(|_| cfg!(feature = "driver")) {
        Some(_) => files::downloads()?,
        None => known(&FOLDERID_Pictures)?.join("Earlybird"),
    };
    std::fs::create_dir_all(&folder).with_context(|| format!("cannot use {}", folder.display()))?;
    Ok(folder)
}

/// What pasting into the message box does, besides words.
pub fn paste(cx: &Context<Earlybird>) -> impl Fn(&ClipboardItem, &mut Window, &mut App) -> bool + 'static {
    let app = cx.entity();
    move |copied, window, cx| app.update(cx, |app, cx| pasted(app, copied, window, cx))
}

/// Offers copied files or a copied picture to be shared. Returns whether that is what was copied. Words are not for us,
/// even if a picture of them comes along, as from a table.
pub fn pasted(app: &mut Earlybird, copied: &ClipboardItem, window: &mut Window, cx: &mut Context<Earlybird>) -> bool {
    let (mut paths, mut picture) = (Vec::new(), None);
    for entry in copied.entries() {
        match entry {
            ClipboardEntry::String(words) if !words.text().is_empty() => return false,
            ClipboardEntry::String(_) => {}
            ClipboardEntry::Image(image) => picture = Some(image.bytes().to_vec()),
            ClipboardEntry::ExternalPaths(files) => paths = files.paths().to_vec(),
        }
    }
    if !paths.is_empty() {
        files::offer(app, paths, window, cx);
        return true;
    }
    let Some(data) = picture else { return false };
    let name = Local::now().format("Picture %Y-%m-%d %H-%M-%S").to_string();
    let written = cx.background_executor().spawn(async move {
        let (data, end) = from_clipboard(data)?;
        let folder = pasted_folder()?;
        let path = folder.join(format!("{}.{end}", files::free_name(&folder, &name, &[end])?));
        std::fs::write(&path, data).with_context(|| format!("cannot write to {}", folder.display()))?;
        anyhow::Ok(path)
    });
    cx.spawn_in(window, async move |this, cx| {
        let written = written.await;
        let _ = this.update_in(cx, |app, window, cx| match written {
            Ok(path) => files::offer_made(app, vec![path.clone()], Some(path), window, cx),
            Err(error) => {
                app.report(Err(error), window, cx);
            }
        });
    })
    .detach();
    true
}

/// Tests leave what this PC has copied alone, and its keyboard. F8 pastes the picture they share instead, and F7 holds the
/// right Ctrl key or lets go of it.
#[cfg(feature = "driver")]
pub fn stand_in_for_hands(app: &mut Earlybird, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Earlybird>) {
    if event.keystroke.key == "f7" {
        let held = keys::pretended().is_none().then_some(keys::RIGHT_CTRL);
        keys::pretend(held);
    }
    let picture = std::env::var_os("EARLYBIRD_TEST_SHARE").filter(|_| event.keystroke.key == "f8");
    if let Some(data) = picture.and_then(|path| std::fs::read(path).ok()) {
        let copied = ClipboardItem::new_image(&Image::from_bytes(ImageFormat::Png, data));
        pasted(app, &copied, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{Kind, kind_of, still_of};

    #[test]
    fn only_what_is_named_like_one_is_shown() {
        assert_eq!(kind_of("Holiday.JPG"), Some(Kind::Picture));
        assert_eq!(kind_of("a.b.webm"), Some(Kind::Video));
        for name in ["notes.txt", "video.mp4.exe", "png", "", "archive.zip", "page.svg"] {
            assert_eq!(kind_of(name), None, "{name}");
        }
    }

    #[test]
    #[ignore = "needs a video of your own, in EARLYBIRD_TEST_VIDEO"]
    fn a_video_has_a_still() {
        let video = std::env::var_os("EARLYBIRD_TEST_VIDEO").expect("which video?");
        let still = still_of(Path::new(&video), (420, 320)).unwrap();
        let picture = still[0].buffer();
        let colours: std::collections::BTreeSet<_> = picture.pixels().map(|pixel| pixel.0).collect();
        println!("{:?}, {} colours", picture.dimensions(), colours.len());
        assert!(picture.width() <= 420 && picture.height() <= 320 && colours.len() > 100);
        assert!(still_of(Path::new(file!()), (420, 320)).is_err());
    }
}
