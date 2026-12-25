//! Takes the corners off a picture, so that it fits in a round part of the app's window.

use anyhow::{Context as _, Result};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_SIZE_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
    D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGISurface};
use windows::core::Interface;
use windows_numerics::Vector2;

use crate::d3d::Gpu;

/// How round the corners are, in real pixels: a radius for those on the left, and one for those on the right.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Corners {
    pub left: u32,
    pub right: u32,
}

impl Corners {
    fn is_square(self) -> bool {
        self == Self::default()
    }
}

/// What cuts them off, made for one size and one roundness.
pub struct Cutter {
    context: ID2D1DeviceContext,
    nothing: ID2D1SolidColorBrush,
    fits: (Corners, (u32, u32)),
    pieces: Vec<ID2D1PathGeometry1>,
}

impl Cutter {
    /// None if there is nothing to cut.
    pub fn new(gpu: &Gpu, corners: Corners, size: (u32, u32)) -> Result<Option<Self>> {
        if corners.is_square() {
            return Ok(None);
        }
        // SAFETY: plain calls, and everything is used on the thread that made it.
        unsafe {
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let device = factory.CreateDevice(&gpu.device.cast::<IDXGIDevice>()?)?;
            let context = device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            // What is drawn takes the place of what was there, instead of lying over it.
            context.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_COPY);
            let nothing = context.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
            let pieces = pieces(&factory, corners, size)?;
            Ok(Some(Self { context, nothing, fits: (corners, size), pieces }))
        }
    }

    pub fn fits(&self, corners: Corners, size: (u32, u32)) -> bool {
        self.fits == (corners, size)
    }

    pub fn cut(&self, picture: &ID3D11Texture2D) -> Result<()> {
        let how = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.,
            dpiY: 96.,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            ..Default::default()
        };
        // SAFETY: as above. The picture is let go of at the end, as it could not change its size otherwise.
        unsafe {
            let target = self.context.CreateBitmapFromDxgiSurface(&picture.cast::<IDXGISurface>()?, Some(&how))?;
            self.context.SetTarget(&target);
            self.context.BeginDraw();
            for piece in &self.pieces {
                self.context.FillGeometry(piece, &self.nothing, None);
            }
            let drawn = self.context.EndDraw(None, None);
            self.context.SetTarget(None);
            drawn.context("Windows could not round the picture")
        }
    }
}

/// What lies between each corner and the round edge.
fn pieces(factory: &ID2D1Factory1, corners: Corners, size: (u32, u32)) -> Result<Vec<ID2D1PathGeometry1>> {
    let (width, height) = (size.0 as f32, size.1 as f32);
    // Where it is, and which ways lead into the picture from there.
    let all = [
        (corners.left, (0., 0.), (1., 1.)),
        (corners.right, (width, 0.), (-1., 1.)),
        (corners.left, (0., height), (1., -1.)),
        (corners.right, (width, height), (-1., -1.)),
    ];
    all.into_iter()
        .filter(|(radius, ..)| *radius > 0)
        .map(|(radius, (x, y), (across, down))| {
            let radius = (radius as f32).min(width / 2.).min(height / 2.);
            // SAFETY: plain calls.
            unsafe {
                let piece = factory.CreatePathGeometry()?;
                let line = piece.Open()?;
                line.BeginFigure(Vector2 { X: x, Y: y }, D2D1_FIGURE_BEGIN_FILLED);
                line.AddLine(Vector2 { X: x + across * radius, Y: y });
                line.AddArc(&D2D1_ARC_SEGMENT {
                    point: Vector2 { X: x, Y: y + down * radius },
                    size: D2D_SIZE_F { width: radius, height: radius },
                    rotationAngle: 0.,
                    sweepDirection: if across * down > 0. {
                        D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
                    } else {
                        D2D1_SWEEP_DIRECTION_CLOCKWISE
                    },
                    arcSize: D2D1_ARC_SIZE_SMALL,
                });
                line.EndFigure(D2D1_FIGURE_END_CLOSED);
                line.Close()?;
                Ok(piece)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs a graphics card"]
    fn only_the_corners_are_cut_off() {
        let gpu = Gpu::new().unwrap();
        let size = (200, 100);
        let picture = gpu.texture(size.0, size.1, DXGI_FORMAT_B8G8R8A8_UNORM).unwrap();
        let mut view = None;
        // SAFETY: plain calls.
        unsafe {
            gpu.device.CreateRenderTargetView(&picture, None, Some(&mut view)).unwrap();
            gpu.context.ClearRenderTargetView(&view.unwrap(), &[1., 1., 1., 1.]);
        }
        let corners = Corners { left: 40, right: 0 };
        Cutter::new(&gpu, corners, size).unwrap().unwrap().cut(&picture).unwrap();
        let rows = gpu
            .read(&picture, |pixels, pitch| {
                // SAFETY: that many rows of that length are there while this runs.
                let all = unsafe { std::slice::from_raw_parts(pixels, pitch * size.1 as usize) };
                all.chunks(pitch).map(<[u8]>::to_vec).collect::<Vec<_>>()
            })
            .unwrap();
        let at = |x: usize, y: usize| <[u8; 4]>::try_from(&rows[y][x * 4..x * 4 + 4]).unwrap();
        for (x, y) in [(0, 0), (8, 8), (0, 99), (8, 91)] {
            assert_eq!(at(x, y), [0; 4], "{x} {y} is still there");
        }
        for (x, y) in [(199, 0), (199, 99), (100, 0), (0, 50), (16, 16), (100, 50)] {
            assert_eq!(at(x, y), [255; 4], "{x} {y} is gone");
        }
        // The edge is smooth: what is partly cut off is partly there.
        let edge = (0..40).map(|x| at(x, 12)).find(|pixel| pixel[3] > 0 && pixel[3] < 255);
        let [blue, green, red, solid] = edge.expect("the edge is jagged");
        assert!([blue, green, red].iter().all(|part| part.abs_diff(solid) <= 1), "it has a dark or a light rim");
        assert!(Cutter::new(&gpu, Corners::default(), size).unwrap().is_none());
    }
}
