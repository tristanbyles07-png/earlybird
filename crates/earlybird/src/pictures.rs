//! Turning whatever picture someone picks into a small one to send, and those that arrive into something to draw.

use std::io::Cursor;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail, ensure};
use earlybird_core::MAX_PICTURE_BYTES;
use image::codecs::gif::{GifDecoder, GifEncoder, Repeat};
use image::codecs::webp::WebPDecoder;
use image::imageops::{FilterType, resize};
use image::{
    AnimationDecoder, Delay, DynamicImage, Frame, GenericImageView, ImageBuffer, ImageDecoder, ImageFormat,
    ImageReader, Limits, Rgba, RgbaImage,
};

const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// Memory a picture may take while it is opened. A large photo takes about 200 MB.
const MAX_OPEN_BYTES: u64 = 512 * 1024 * 1024;
/// What the frames of one that is shown in the conversation may take, all together.
const MAX_SHOWN_BYTES: usize = 96 * 1024 * 1024;
/// Pixels that are gone through for one picture that moves. A minute of full HD takes less. A small file can claim to be
/// huge and change thousands of times, which would keep the PC busy for minutes.
const MAX_WORK: u64 = 2_000_000_000;
/// The same, on a slow PC. It then shows what it got through.
const MAX_TIME: Duration = Duration::from_secs(15);
/// Largest side of a picture that arrives. Ours are smaller.
pub const MAX_SIDE: u32 = 1024;

const NOT_ONE: &str = "that is not a PNG, JPEG, GIF or WebP picture";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Photo,
    Banner,
    Emoji,
    Sticker,
}

impl Kind {
    /// How large it is kept: twice as large as it is drawn, for sharp screens, or thereabouts.
    pub fn size(self) -> (u32, u32) {
        match self {
            Self::Photo => (192, 192),
            Self::Banner => (680, 240),
            Self::Emoji => (128, 128),
            Self::Sticker => (320, 320),
        }
    }

    /// Most frames kept of a GIF. A longer one keeps its length and loses smoothness.
    fn max_frames(self) -> usize {
        match self {
            Self::Photo => 240,
            Self::Banner => 150,
            Self::Emoji | Self::Sticker => 120,
        }
    }

    /// Whether all of a picture is kept, with room around it, rather than what fills the shape.
    fn whole(self) -> bool {
        matches!(self, Self::Emoji | Self::Sticker)
    }

    /// Cuts a picture to shape, or fits it in.
    fn shape(self, picture: &RgbaImage) -> RgbaImage {
        let (w, h) = picture.dimensions();
        if !self.whole() || w == h {
            return fill(picture, self.size());
        }
        let side = w.max(h);
        let mut square = RgbaImage::new(side, side);
        image::imageops::replace(&mut square, picture, i64::from((side - w) / 2), i64::from((side - h) / 2));
        fill(&square, self.size())
    }
}

/// The part of `picture` that fills `size`, cut from the middle.
fn fill(picture: &RgbaImage, size: (u32, u32)) -> RgbaImage {
    if picture.dimensions() == size {
        return picture.clone();
    }
    let (w, h) = picture.dimensions();
    let scale = (f64::from(size.0) / f64::from(w)).max(f64::from(size.1) / f64::from(h));
    let cut = |side: u32, want: u32| ((f64::from(want) / scale).round() as u32).clamp(1, side);
    let (cut_w, cut_h) = (cut(w, size.0), cut(h, size.1));
    let part = image::imageops::crop_imm(picture, (w - cut_w) / 2, (h - cut_h) / 2, cut_w, cut_h);
    // Shrinking needs every pixel weighed in; this one does.
    let filter = FilterType::CatmullRom;
    if picture.pixels().all(|pixel| pixel.0[3] == 255) {
        return resize(&*part, size.0, size.1, filter);
    }
    // See-through pixels have a colour too, often black, that would darken the edges. Each counts as much as it shows.
    let weighed: ImageBuffer<Rgba<u16>, Vec<u16>> = ImageBuffer::from_fn(cut_w, cut_h, |x, y| {
        let [r, g, b, a] = part.get_pixel(x, y).0.map(u16::from);
        Rgba([r * a, g * a, b * a, a * 255])
    });
    let small = resize(&weighed, size.0, size.1, filter);
    RgbaImage::from_fn(size.0, size.1, |x, y| {
        let [r, g, b, a] = small.get_pixel(x, y).0.map(u32::from);
        let colour = |c: u32| ((c * 255 + a / 2) / a.max(1)).min(255) as u8;
        // Sharpening can take an edge past fully shown.
        Rgba([colour(r), colour(g), colour(b), ((a + 127) / 255).min(255) as u8])
    })
}

/// Browsers play frames that claim to last next to nothing at ten a second, and GIFs are made with that in mind.
fn lasting(delay: Delay) -> u32 {
    let (over, under) = delay.numer_denom_ms();
    match over / under.max(1) {
        0..=10 => 100,
        ms => ms.min(10_000),
    }
}

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_OPEN_BYTES);
    limits
}

/// Every frame of an animation at `size`, and how many milliseconds each lasts.
fn frames<'a>(
    decoder: impl AnimationDecoder<'a> + ImageDecoder,
    shape: impl Fn(&RgbaImage) -> RgbaImage,
    most: usize,
) -> Result<Vec<(RgbaImage, u32)>> {
    let mut kept: Vec<(RgbaImage, u32)> = Vec::new();
    let mut every = 1;
    let start = Instant::now();
    let (width, height) = decoder.dimensions();
    let enough = MAX_WORK / (u64::from(width) * u64::from(height)).max(1);
    for (n, frame) in decoder.into_frames().take(enough.max(1) as usize).enumerate() {
        let frame = match frame {
            Ok(frame) => frame,
            // Some GIFs end in the middle. What came before is fine.
            Err(_) if !kept.is_empty() => break,
            Err(error) => return Err(error).context("that picture is damaged"),
        };
        let ms = lasting(frame.delay());
        if n % every == 0 {
            kept.push((shape(frame.buffer()), ms));
        } else if let Some(last) = kept.last_mut() {
            last.1 += ms;
        }
        if kept.len() > most {
            halve(&mut kept);
            every *= 2;
        }
        if start.elapsed() > MAX_TIME {
            break;
        }
    }
    ensure!(!kept.is_empty(), "that picture is empty");
    Ok(kept)
}

/// Drops every second frame. The one before lasts longer instead.
fn halve(frames: &mut Vec<(RgbaImage, u32)>) {
    let mut n = 0;
    let lasts: Vec<u32> = frames.chunks(2).map(|pair| pair.iter().map(|(_, ms)| ms).sum()).collect();
    frames.retain(|_| {
        n += 1;
        n % 2 == 1
    });
    for (frame, ms) in frames.iter_mut().zip(lasts) {
        frame.1 = ms;
    }
}

fn to_gif(frames: &[(RgbaImage, u32)]) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    {
        // 1 is slowest and best, 30 fastest.
        let mut encoder = GifEncoder::new_with_speed(&mut data, 10);
        encoder.set_repeat(Repeat::Infinite)?;
        for (picture, ms) in frames {
            let mut picture = picture.clone();
            // A GIF pixel shows or it does not; one that barely shows would leave a dirty edge.
            picture.pixels_mut().for_each(|pixel| pixel.0[3] = if pixel.0[3] < 128 { 0 } else { 255 });
            let frame = Frame::from_parts(picture, 0, 0, Delay::from_numer_denom_ms(*ms, 1));
            encoder.encode_frame(frame)?;
        }
    }
    Ok(data)
}

fn to_png(picture: RgbaImage) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    DynamicImage::from(picture).write_to(&mut Cursor::new(&mut data), ImageFormat::Png)?;
    Ok(data)
}

/// A picture made for the screen, which has blue first, as a file.
pub fn from_screen(pixels: &[u8], (width, height): (u32, u32)) -> Result<Vec<u8>> {
    let mut picture = RgbaImage::from_raw(width, height, pixels.to_vec()).context("the picture has another size")?;
    picture.pixels_mut().for_each(|pixel| pixel.0.swap(0, 2));
    to_png(picture)
}

/// Makes a file someone picked into what is sent to friends: cut to shape, no larger than it is shown, and without
/// anything else the file held, such as where a photo was taken. Takes a while for a long GIF.
pub fn prepare(path: &Path, kind: Kind) -> Result<Vec<u8>> {
    let size = std::fs::metadata(path).context("cannot open that file")?.len();
    ensure!(size <= MAX_FILE_BYTES, "that file is too large. Pick one under 64 MB");
    prepare_bytes(&std::fs::read(path).context("cannot open that file")?, kind)
}

/// Every frame of the picture in a file, the right way up, as `shape` makes them. One frame, if it does not move.
fn unpack(file: &[u8], shape: impl Fn(&RgbaImage) -> RgbaImage, most: usize) -> Result<Vec<(RgbaImage, u32)>> {
    let format = image::guess_format(file).ok().context(NOT_ONE)?;
    match format {
        ImageFormat::Gif => {
            let mut decoder = GifDecoder::new(Cursor::new(file)).context("that picture is damaged")?;
            decoder.set_limits(limits()).context("that picture is too large")?;
            return frames(decoder, shape, most);
        }
        ImageFormat::WebP => {
            let mut decoder = WebPDecoder::new(Cursor::new(file)).context("that picture is damaged")?;
            decoder.set_limits(limits()).context("that picture is too large")?;
            if decoder.has_animation() {
                return frames(decoder, shape, most);
            }
        }
        ImageFormat::Png | ImageFormat::Jpeg => {}
        _ => bail!(NOT_ONE),
    }
    let mut reader = ImageReader::with_format(Cursor::new(file), format);
    reader.limits(limits());
    let mut decoder = reader.into_decoder().context("that picture is damaged")?;
    let orientation = decoder.orientation()?;
    let mut picture = DynamicImage::from_decoder(decoder).context("that picture is damaged or too large")?;
    // Phones store photos sideways and say which way is up.
    picture.apply_orientation(orientation);
    Ok(vec![(shape(&picture.into_rgba8()), 0)])
}

fn prepare_bytes(file: &[u8], kind: Kind) -> Result<Vec<u8>> {
    let mut frames = unpack(file, |picture| kind.shape(picture), kind.max_frames())?;
    let data = if frames.len() > 1 {
        let mut data = to_gif(&frames)?;
        // Only long, busy GIFs come out this large.
        while data.len() > MAX_PICTURE_BYTES && frames.len() > 8 {
            halve(&mut frames);
            data = to_gif(&frames)?;
        }
        data
    } else {
        to_png(frames.remove(0).0)?
    };
    ensure!(data.len() <= MAX_PICTURE_BYTES, "that GIF is too long. Pick a shorter one");
    Ok(data)
}

/// What a picture that arrived may take.
fn arrived() -> Limits {
    let mut limits = limits();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits
}

/// Opens a picture that arrived, no wider or higher than `largest`. The frames have blue first, as they are drawn.
pub fn open(data: &[u8], largest: u32) -> Result<Vec<Frame>> {
    let within = |(w, h): (u32, u32)| {
        ensure!(w > 0 && h > 0 && w <= MAX_SIDE && h <= MAX_SIDE, "a picture of an unexpected size");
        Ok(fitted((w, h), (largest, largest)))
    };
    let pictures = match image::guess_format(data)? {
        ImageFormat::Gif => {
            let mut decoder = GifDecoder::new(Cursor::new(data))?;
            let size = within(decoder.dimensions())?;
            decoder.set_limits(arrived())?;
            let most = most_frames(size).min(Kind::Photo.max_frames());
            frames(decoder, |picture| fill(picture, size), most)?
        }
        ImageFormat::Png => {
            let mut reader = ImageReader::with_format(Cursor::new(data), ImageFormat::Png);
            reader.limits(arrived());
            let picture = reader.decode()?.into_rgba8();
            vec![(fill(&picture, within(picture.dimensions())?), 0)]
        }
        _ => bail!("a picture of an unexpected kind"),
    };
    Ok(pictures.into_iter().map(to_draw).collect())
}

/// How many frames of this size are kept at once.
fn most_frames(size: (u32, u32)) -> usize {
    (MAX_SHOWN_BYTES / (size.0 as usize * size.1 as usize * 4).max(1)).max(2)
}

/// The first frame of a picture that arrived, as large as it is.
pub fn first(data: &[u8]) -> Result<DynamicImage> {
    let mut reader = ImageReader::new(Cursor::new(data)).with_guessed_format()?;
    reader.limits(arrived());
    Ok(reader.decode()?)
}

fn to_draw((mut picture, ms): (RgbaImage, u32)) -> Frame {
    // The graphics card wants blue first.
    picture.pixels_mut().for_each(|pixel| pixel.0.swap(0, 2));
    Frame::from_parts(picture, 0, 0, Delay::from_numer_denom_ms(ms, 1))
}

/// The size of something in a box, in its own proportions and never larger than it is.
fn fitted((w, h): (u32, u32), room: (u32, u32)) -> (u32, u32) {
    let shrink = (f64::from(room.0) / f64::from(w)).min(f64::from(room.1) / f64::from(h)).min(1.);
    (((f64::from(w) * shrink) as u32).max(1), ((f64::from(h) * shrink) as u32).max(1))
}

/// Opens a picture file that someone shared, to fit into `room`. Someone else may have made it, so it only gets so much
/// memory.
pub fn open_file(path: &Path, room: (u32, u32)) -> Result<Vec<Frame>> {
    let size = std::fs::metadata(path).context("cannot open that file")?.len();
    ensure!(size <= MAX_FILE_BYTES, "that file is too large to show");
    let file = std::fs::read(path).context("cannot open that file")?;
    let most = most_frames(room).min(600);
    let shape = |picture: &RgbaImage| {
        let (w, h) = picture.dimensions();
        if w == 0 || h == 0 { picture.clone() } else { fill(picture, fitted((w, h), room)) }
    };
    let frames = unpack(&file, shape, most)?;
    ensure!(frames.iter().all(|(picture, _)| picture.width() > 0 && picture.height() > 0), "that picture is empty");
    Ok(frames.into_iter().map(to_draw).collect())
}

/// Makes what was copied somewhere into a picture file, and says how its name ends.
pub fn from_clipboard(data: Vec<u8>) -> Result<(Vec<u8>, &'static str)> {
    Ok(match image::guess_format(&data).ok().context(NOT_ONE)? {
        ImageFormat::Png => (data, "png"),
        ImageFormat::Jpeg => (data, "jpg"),
        ImageFormat::Gif => (data, "gif"),
        ImageFormat::WebP => (data, "webp"),
        ImageFormat::Bmp => {
            let mut reader = ImageReader::with_format(Cursor::new(&data), ImageFormat::Bmp);
            reader.limits(limits());
            (to_png(reader.decode().context("that picture is damaged")?.into_rgba8())?, "png")
        }
        _ => bail!(NOT_ONE),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: u32 = 96;
    const RED: Rgba<u8> = Rgba([220, 30, 30, 255]);
    const BLUE: Rgba<u8> = Rgba([30, 30, 220, 255]);

    fn near(a: &Rgba<u8>, b: &Rgba<u8>) -> bool {
        a.0.iter().zip(b.0).all(|(a, b)| a.abs_diff(b) < 12)
    }

    /// Red, with a blue middle that a cut to a square should keep and nothing else.
    fn wide() -> RgbaImage {
        RgbaImage::from_fn(900, 300, |x, _| if (300..600).contains(&x) { BLUE } else { RED })
    }

    fn gif(count: u32, ms: u32, size: (u32, u32)) -> Vec<u8> {
        let frames: Vec<_> = (0..count)
            .map(|n| (RgbaImage::from_pixel(size.0, size.1, if n % 2 == 0 { RED } else { BLUE }), ms))
            .collect();
        to_gif(&frames).unwrap()
    }

    fn length(frames: &[Frame]) -> u32 {
        frames.iter().map(|frame| lasting(frame.delay())).sum()
    }

    #[test]
    fn a_photo_is_cut_from_the_middle() {
        let data = prepare_bytes(&to_png(wide()).unwrap(), Kind::Photo).unwrap();
        let picture = image::load_from_memory(&data).unwrap().into_rgba8();
        assert_eq!(picture.dimensions(), Kind::Photo.size());
        for (x, y) in [(3, 3), (188, 3), (96, 96), (3, 188), (188, 188)] {
            assert!(near(picture.get_pixel(x, y), &BLUE), "{:?} at {x},{y}", picture.get_pixel(x, y));
        }
        // Drawn small, and with blue first.
        let small = open(&data, SMALL).unwrap();
        assert_eq!((small.len(), small[0].buffer().dimensions()), (1, (96, 96)));
        assert!(near(small[0].buffer().get_pixel(50, 50), &Rgba([220, 30, 30, 255])));
    }

    #[test]
    fn a_gif_keeps_moving_at_its_own_speed() {
        let data = prepare_bytes(&gif(10, 70, (400, 300)), Kind::Banner).unwrap();
        assert_eq!(image::guess_format(&data).unwrap(), ImageFormat::Gif);
        let frames = open(&data, MAX_SIDE).unwrap();
        assert_eq!((frames.len(), frames[0].buffer().dimensions(), length(&frames)), (10, (680, 240), 700));
        assert!(!near(frames[0].buffer().get_pixel(9, 9), frames[1].buffer().get_pixel(9, 9)), "nothing moves");
    }

    #[test]
    fn a_long_gif_keeps_its_length_with_fewer_frames() {
        let data = prepare_bytes(&gif(700, 40, (32, 32)), Kind::Photo).unwrap();
        let frames = open(&data, SMALL).unwrap();
        assert_eq!((frames.len(), length(&frames)), (175, 700 * 40));
        // With no speed given, it plays as a browser would.
        assert_eq!(length(&open(&gif(4, 0, (32, 32)), 96).unwrap()), 400);
    }

    #[test]
    fn a_busy_gif_is_made_to_fit() {
        // Noise, the hardest thing there is to pack.
        let mut dice = 1u32;
        let mut noise = || {
            dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let [a, b, c, _] = dice.to_be_bytes();
            Rgba([a, b, c, 255])
        };
        let frames: Vec<_> = (0..64).map(|_| (RgbaImage::from_fn(680, 240, |_, _| noise()), 50)).collect();
        let file = to_gif(&frames).unwrap();
        assert!(file.len() > MAX_PICTURE_BYTES);
        let data = prepare_bytes(&file, Kind::Banner).unwrap();
        assert!(data.len() <= MAX_PICTURE_BYTES);
        let frames = open(&data, MAX_SIDE).unwrap();
        assert!(frames.len() >= 8, "{} frames", frames.len());
        assert_eq!(length(&frames), 64 * 50);
    }

    #[test]
    fn see_through_parts_stay_so() {
        let clear = Rgba([0, 0, 0, 0]);
        let half = |flip: bool| RgbaImage::from_fn(192, 192, move |x, _| if (x < 96) == flip { RED } else { clear });
        let data = to_gif(&[(half(true), 100), (half(false), 100)]).unwrap();
        for frames in [open(&data, 192).unwrap(), open(&prepare_bytes(&data, Kind::Photo).unwrap(), 192).unwrap()] {
            let seen: Vec<_> =
                frames.iter().map(|f| [f.buffer().get_pixel(20, 9).0[3], f.buffer().get_pixel(170, 9).0[3]]).collect();
            assert_eq!(seen, [[255, 0], [0, 255]]);
        }
    }

    #[test]
    fn edges_next_to_nothing_keep_their_colour() {
        // A red disc on see-through black, as a logo or an emoji would be.
        let disc = RgbaImage::from_fn(600, 600, |x, y| {
            let (dx, dy) = (x as f32 - 300., y as f32 - 300.);
            if dx * dx + dy * dy < 280. * 280. { RED } else { Rgba([0, 0, 0, 0]) }
        });
        let data = prepare_bytes(&to_png(disc.clone()).unwrap(), Kind::Photo).unwrap();
        let picture = image::load_from_memory(&data).unwrap().into_rgba8();
        assert_eq!(picture.get_pixel(1, 1).0[3], 0);
        // The disc now reaches 89.6 pixels from the middle.
        let inside = |x: u32, y: u32| (x as f32 - 95.5).hypot(y as f32 - 95.5) < 88.6;
        let solid = picture.enumerate_pixels().filter(|(x, y, _)| inside(*x, *y)).all(|(_, _, p)| p.0[3] > 200);
        assert!(solid, "nothing shows through up to the edge");
        let edge: Vec<_> = picture.pixels().filter(|p| (40..216).contains(&p.0[3])).collect();
        assert!(edge.len() > 100, "the edge is smooth");
        assert!(edge.iter().all(|p| p.0[0] > 200 && p.0[1] < 60), "and red all the way");
        // In a GIF, which has no half-shown pixels, there is no dark rim either.
        let data = prepare_bytes(&to_gif(&[(disc.clone(), 100), (disc, 100)]).unwrap(), Kind::Photo).unwrap();
        for frame in open(&data, MAX_SIDE).unwrap() {
            assert!(frame.buffer().pixels().all(|p| p.0[3] == 0 || (p.0[2] > 200 && p.0[1] < 60)));
        }
    }

    #[test]
    fn a_photo_carries_no_notes_about_where_it_was_taken() {
        let mut jpeg = Vec::new();
        DynamicImage::from(wide()).into_rgb8().write_to(&mut Cursor::new(&mut jpeg), ImageFormat::Jpeg).unwrap();
        // An EXIF block, straight after the start of the file: "turn a quarter right", and a note.
        let mut exif = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0".to_vec();
        exif.extend(b"taken at home");
        let mut file = jpeg[..2].to_vec();
        file.extend([0xFF, 0xE1]);
        file.extend(((exif.len() + 2) as u16).to_be_bytes());
        file.extend(&exif);
        file.extend(&jpeg[2..]);
        let data = prepare_bytes(&file, Kind::Banner).unwrap();
        assert!(!data.windows(5).any(|w| w == b"taken"));
        // Turned upright, blue is a band across the middle, and a banner is cut from there.
        let picture = image::load_from_memory(&data).unwrap().into_rgba8();
        assert!(near(picture.get_pixel(5, 120), &BLUE) && near(picture.get_pixel(670, 120), &BLUE));
    }

    #[test]
    fn an_emoji_keeps_all_of_its_picture() {
        let data = prepare_bytes(&to_png(wide()).unwrap(), Kind::Emoji).unwrap();
        let picture = image::load_from_memory(&data).unwrap().into_rgba8();
        assert_eq!(picture.dimensions(), Kind::Emoji.size());
        // All of its width shows, with nothing above and below.
        assert!(near(picture.get_pixel(5, 64), &RED) && near(picture.get_pixel(64, 64), &BLUE));
        assert_eq!([picture.get_pixel(64, 10).0[3], picture.get_pixel(64, 117).0[3]], [0, 0]);
    }

    #[test]
    fn a_shared_picture_fits_its_room_and_stays_upright() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wide.png");
        std::fs::write(&path, to_png(wide()).unwrap()).unwrap();
        let size = |room| open_file(&path, room).unwrap()[0].buffer().dimensions();
        assert_eq!(size((450, 450)), (450, 150));
        assert_eq!(size((2000, 100)), (300, 100));
        assert_eq!(size((4000, 4000)), (900, 300), "never larger than it is");
        let moving = dir.path().join("moving.gif");
        std::fs::write(&moving, gif(12, 50, (64, 32))).unwrap();
        let frames = open_file(&moving, (32, 32)).unwrap();
        assert_eq!((frames.len(), frames[0].buffer().dimensions(), length(&frames)), (12, (32, 16), 600));
        std::fs::write(&path, b"MZ, really a program").unwrap();
        assert!(open_file(&path, (450, 450)).is_err());
    }

    #[test]
    fn a_copied_picture_becomes_a_file() {
        let mut bmp = Vec::new();
        DynamicImage::from(wide()).into_rgb8().write_to(&mut Cursor::new(&mut bmp), ImageFormat::Bmp).unwrap();
        let (data, end) = from_clipboard(bmp).unwrap();
        assert_eq!((image::guess_format(&data).unwrap(), end), (ImageFormat::Png, "png"));
        assert_eq!(image::load_from_memory(&data).unwrap().into_rgba8(), wide());
        let png = to_png(wide()).unwrap();
        assert_eq!(from_clipboard(png.clone()).unwrap(), (png, "png"), "what is a file already stays as it is");
        assert!(from_clipboard(b"words".to_vec()).is_err());
    }

    #[test]
    fn what_is_not_a_picture_is_refused() {
        for file in [&b"hello"[..], b"GIF89a", b"\x89PNG\r\n\x1a\n", b""] {
            assert!(prepare_bytes(file, Kind::Photo).is_err());
            assert!(open(file, 96).is_err());
        }
        // Someone else's copy could send anything. A huge one is not even opened.
        let huge = to_png(RgbaImage::from_pixel(MAX_SIDE + 1, 4, RED)).unwrap();
        assert!(open(&huge, 96).is_err());
        assert!(open(&gif(2, 50, (MAX_SIDE + 1, 4)), 96).is_err());
    }

    /// A picture that is made to keep a PC busy: a huge one that hardly changes, thousands of times.
    fn bomb(side: u16, count: usize) -> Vec<u8> {
        let mut file = b"GIF89a".to_vec();
        file.extend([side.to_le_bytes(), side.to_le_bytes()].concat());
        file.extend([0x80, 0, 0, 0, 0, 0, 255, 255, 255]);
        for _ in 0..count {
            // One pixel at the top left.
            file.extend([0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x44, 1, 0]);
        }
        file.push(0x3B);
        file
    }

    #[test]
    fn a_picture_cannot_keep_a_pc_busy_or_fill_its_memory() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bomb.gif");
        std::fs::write(&path, bomb(4000, 3000)).unwrap();
        let size = std::fs::metadata(&path).unwrap().len();
        assert!(size < 50_000, "a small file");
        let start = Instant::now();
        let frames = open_file(&path, (420, 320)).unwrap();
        // Without a limit it takes many minutes.
        assert!(start.elapsed() < MAX_TIME * 2, "it took {:?}", start.elapsed());
        assert!((100..=125 * 100).contains(&length(&frames)), "{} ms of it are kept", length(&frames));
        let frames = open(&bomb(1024, 60), 1024).unwrap();
        let bytes: usize = frames.iter().map(|frame| frame.buffer().len()).sum();
        assert!(bytes <= MAX_SHOWN_BYTES + 4 * 1024 * 1024, "{} frames take {bytes} bytes", frames.len());
        // One that claims to be larger than there is memory for is not opened.
        std::fs::write(&path, bomb(u16::MAX, 2)).unwrap();
        assert!(open_file(&path, (420, 320)).is_err());
    }

    /// Set `EARLYBIRD_ATTACK_SECONDS` to go on for longer.
    #[test]
    fn damaged_pictures_do_no_harm() {
        let time = std::env::var("EARLYBIRD_ATTACK_SECONDS").ok().and_then(|text| text.parse().ok()).unwrap_or(3);
        let small = DynamicImage::from(wide()).thumbnail(90, 60);
        let packed = |picture: DynamicImage, format| {
            let mut data = Vec::new();
            picture.write_to(&mut Cursor::new(&mut data), format).unwrap();
            data
        };
        let good = [
            packed(small.to_rgb8().into(), ImageFormat::Jpeg),
            packed(small.clone(), ImageFormat::WebP),
            packed(small, ImageFormat::Png),
            gif(4, 50, (60, 40)),
        ];
        let good = &good;
        let attack = move |thread: u64| {
            let mut dice = 0x9E37_79B9_7F4A_7C15 ^ (thread + 1).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            let mut roll = move |below: usize| {
                dice ^= dice << 13;
                dice ^= dice >> 7;
                dice ^= dice << 17;
                (dice % below as u64) as usize
            };
            let (mut tried, mut opened) = (0, 0);
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(time) {
                let mut file = good[roll(good.len())].clone();
                for _ in 0..=roll(6) {
                    let at = roll(file.len());
                    match roll(5) {
                        0 => file[at] = roll(256) as u8,
                        1 => file[at] ^= 1 << roll(8),
                        2 => file[at] = [0, 0xFF, 0x7F, 0x80][roll(4)],
                        3 => file.truncate(at.max(12)),
                        _ => {
                            let part = file[at..(at + roll(32)).min(file.len())].to_vec();
                            let to = roll(file.len());
                            file.splice(to..to, part);
                        }
                    }
                }
                tried += 1;
                // A thread that panics fails the test.
                let shared = unpack(&file, Clone::clone, 20).is_ok();
                opened += u32::from(open(&file, 96).is_ok() || shared);
            }
            (tried, opened)
        };
        let done: Vec<(u32, u32)> = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..4).map(|thread| scope.spawn(move || attack(thread))).collect();
            threads.into_iter().map(|thread| thread.join().unwrap()).collect()
        });
        let (tried, opened) = done.iter().fold((0, 0), |sum, one| (sum.0 + one.0, sum.1 + one.1));
        println!("{tried} damaged pictures, {opened} of them opened");
        assert!(tried > 100 && opened > 0 && opened < tried);
    }
}
