//! Words as a picture, drawn by Windows itself: every script, and emoji in their colours.

use anyhow::{Context, Result, ensure};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory, ID2D1Factory,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_TEXT_METRICS, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWriteCreateFactory, IDWriteFactory,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, WICBitmapCacheOnLoad,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::core::{Interface, PCWSTR, w};
use windows_numerics::Vector2;

/// Nothing people read is larger, and the picture has to fit in memory.
const MAX_SIDE: f32 = 8192.;

/// One line, in one font.
pub struct Words<'a> {
    pub text: &'a str,
    pub font: &'a str,
    /// How high it is, in pixels.
    pub size: f32,
    pub bold: bool,
    pub colour: [u8; 3],
    /// What is wider ends in dots.
    pub most: u32,
}

/// Straight, not premultiplied: red, green, blue and how solid, for each pixel.
pub struct Drawn {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Lets this thread use what Windows offers as objects.
struct Objects(bool);

impl Objects {
    fn start() -> Self {
        // If the thread has them already, in another way, those do as well.
        // SAFETY: undone when this is dropped, on the same thread.
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Objects {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: only what `start` did is undone.
            unsafe { CoUninitialize() };
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub fn draw_words(words: &Words) -> Result<Drawn> {
    ensure!(words.size > 0. && words.size <= 512. && words.most > 0, "no such size");
    let most = (words.most as f32).min(MAX_SIDE);
    let text: Vec<u16> = words.text.encode_utf16().take(1000).collect();
    let font = wide(words.font);
    let _objects = Objects::start();
    // SAFETY: plain calls. Every string outlives the call it is given to, and `pixels` is as long as is said.
    unsafe {
        let writer: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let format = writer.CreateTextFormat(
            PCWSTR(font.as_ptr()),
            None,
            DWRITE_FONT_WEIGHT(if words.bold { 700 } else { 400 }),
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            words.size,
            w!(""),
        )?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        let dots = writer.CreateEllipsisTrimmingSign(&format)?;
        let trim =
            DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
        format.SetTrimming(&trim, &dots)?;
        let layout = writer.CreateTextLayout(&text, &format, most, MAX_SIDE)?;
        let mut size = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut size)?;
        let width = size.widthIncludingTrailingWhitespace.min(most).ceil().max(1.) as u32;
        let height = size.height.min(MAX_SIDE).ceil().max(1.) as u32;

        let imaging: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let picture = imaging.CreateBitmap(width, height, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
        let drawing: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let how = D2D1_RENDER_TARGET_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.,
            dpiY: 96.,
            ..Default::default()
        };
        let target = drawing.CreateWicBitmapRenderTarget(&picture, &how)?;
        let [r, g, b] = words.colour.map(|part| f32::from(part) / 255.);
        let brush = target.CreateSolidColorBrush(&D2D1_COLOR_F { r, g, b, a: 1. }, None)?;
        target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        target.BeginDraw();
        target.Clear(None);
        let start = Vector2 { X: 0., Y: 0. };
        target.DrawTextLayout(start, &layout, &brush, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
        target.EndDraw(None, None).context("Windows could not draw the words")?;

        let mut pixels = vec![0u8; width as usize * height as usize * 4];
        let picture: windows::Win32::Graphics::Imaging::IWICBitmapSource = picture.cast()?;
        picture.CopyPixels(std::ptr::null(), width * 4, &mut pixels)?;
        for pixel in pixels.as_chunks_mut::<4>().0 {
            let [b, g, r, a] = *pixel;
            let part = |part: u8| if a == 0 { 0 } else { (u32::from(part) * 255 / u32::from(a)).min(255) as u8 };
            *pixel = [part(r), part(g), part(b), a];
        }
        Ok(Drawn { width, height, pixels })
    }
}

#[cfg(test)]
mod tests {
    use super::{Drawn, Words, draw_words};

    fn draw(text: &str, most: u32) -> Drawn {
        draw_words(&Words { text, font: "Segoe UI", size: 40., bold: true, colour: [200, 100, 50], most }).unwrap()
    }

    #[test]
    fn words_are_drawn_in_their_colour_and_fit() {
        let ada = draw("Ada", 600);
        assert!((50..120).contains(&ada.width) && (40..80).contains(&ada.height), "{} by {}", ada.width, ada.height);
        let solid: Vec<_> = ada.pixels.as_chunks::<4>().0.iter().filter(|pixel| pixel[3] == 255).collect();
        assert!(solid.len() > 200 && solid.iter().all(|pixel| pixel[..3] == [200, 100, 50]));
        assert!(draw("Ada Ada", 600).width > ada.width);
        let long = draw(&"Ada ".repeat(50), 300);
        assert!(long.width <= 300 && long.height == ada.height, "it ends in dots, on one line");
        // Emoji have colours of their own.
        let crow = draw("🐦", 600);
        assert!(crow.pixels.as_chunks::<4>().0.iter().any(|p| p[3] == 255 && p[..3] != [200, 100, 50]));
        assert_eq!(draw("", 600).width, 1);
    }
}
