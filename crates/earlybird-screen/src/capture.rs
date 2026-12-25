//! Pictures of a screen or window from Windows Graphics Capture, straight into graphics memory.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureAccess, GraphicsCaptureAccessKind,
    GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D11::{D3D11_TEXTURE2D_DESC, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::IsWindow;
use windows::core::{Interface, factory};

use crate::d3d::Gpu;
use crate::sources::Source;

const FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;

pub struct Capture {
    device: IDirect3DDevice,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    size: SizeInt32,
    arrived: Receiver<()>,
    closed: Arc<AtomicBool>,
    window: Option<isize>,
    /// The newest picture not yet used.
    newest: Option<Direct3D11CaptureFrame>,
}

/// A captured picture: the texture it is in, and how much of that texture it covers.
pub struct Captured<'a> {
    pub texture: &'a ID3D11Texture2D,
    pub size: (u32, u32),
}

/// Asks Windows to leave out the yellow border it draws around what is captured. Windows 10 always draws it, and
/// others may refuse; the pictures are the same either way.
fn hide_border(session: &GraphicsCaptureSession) {
    // Windows may ask the person first, so the answer is not waited for.
    let session = session.clone();
    let _ = GraphicsCaptureAccess::RequestAccessAsync(GraphicsCaptureAccessKind::Borderless).and_then(|answer| {
        answer.when(move |_| {
            let _ = session.SetIsBorderRequired(false);
        })
    });
}

impl Capture {
    /// With `quietly`, only if Windows can leave out the border it draws around what is captured.
    pub fn new(gpu: &Gpu, source: &Source, quietly: bool) -> Result<Self> {
        if !GraphicsCaptureSession::IsSupported().unwrap_or(false) {
            bail!("this version of Windows cannot capture the screen (it needs Windows 10, version 1903 or newer)");
        }
        let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        let mut window = None;
        let item: GraphicsCaptureItem = match *source {
            Source::Screen { handle, .. } => unsafe { interop.CreateForMonitor(HMONITOR(handle as *mut _)) }
                .context("that screen cannot be captured")?,
            Source::Window { handle, .. } => {
                window = Some(handle);
                unsafe { interop.CreateForWindow(HWND(handle as *mut _)) }
                    .context("that window cannot be captured (it may have closed, or belong to an administrator)")?
            }
            Source::Camera { .. } | Source::Pattern => bail!("Windows does not capture that"),
        };
        let dxgi: IDXGIDevice = gpu.device.cast()?;
        let device: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }?.cast()?;
        let size = item.Size()?;
        // Three buffers: one can be held as the newest while the next arrives.
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&device, FORMAT, 3, size)?;
        let session = pool.CreateCaptureSession(&item)?;
        let (arrive, arrived) = sync_channel(1);
        pool.FrameArrived(&TypedEventHandler::new(move |_, _| {
            let _ = arrive.try_send(());
            Ok(())
        }))?;
        let closed = Arc::new(AtomicBool::new(false));
        let flag = closed.clone();
        item.Closed(&TypedEventHandler::new(move |_, _| {
            flag.store(true, Ordering::Relaxed);
            Ok(())
        }))?;
        if quietly {
            session.IsBorderRequired().context("this version of Windows always draws a border")?;
        }
        hide_border(&session);
        session.StartCapture().context("Windows would not start capturing")?;
        Ok(Self { device, pool, session, size, arrived, closed, window, newest: None })
    }

    /// The size of what is captured, as last known.
    pub fn size(&self) -> (u32, u32) {
        (self.size.Width.max(1) as u32, self.size.Height.max(1) as u32)
    }

    /// True once the captured window has closed or the screen has gone.
    pub fn closed(&self) -> bool {
        self.closed.load(Ordering::Relaxed)
            || self.window.is_some_and(|window| !unsafe { IsWindow(Some(HWND(window as *mut _))) }.as_bool())
    }

    /// Waits up to `patience` for a new picture. Windows only makes one when something has changed.
    pub fn wait(&mut self, patience: Duration) {
        if self.arrived.recv_timeout(patience).is_ok() {
            // Only the newest matters; releasing the others gives their textures back.
            while let Ok(frame) = self.pool.TryGetNextFrame() {
                self.newest = Some(frame);
            }
        }
    }

    pub fn has_new(&self) -> bool {
        self.newest.is_some()
    }

    /// Hands the newest unused picture to `with`.
    pub fn take<T>(&mut self, with: impl FnOnce(Captured<'_>) -> Result<T>) -> Result<Option<T>> {
        let Some(frame) = self.newest.take() else { return Ok(None) };
        let content = frame.ContentSize()?;
        let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
        let texture: ID3D11Texture2D = unsafe { access.GetInterface()? };
        let mut description = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut description) };
        let size = (
            (content.Width.max(1) as u32).min(description.Width),
            (content.Height.max(1) as u32).min(description.Height),
        );
        let value = with(Captured { texture: &texture, size })?;
        drop(frame);
        if content != self.size && content.Width > 0 && content.Height > 0 {
            // The window was resized: ask for textures of the new size.
            self.size = content;
            self.pool.Recreate(&self.device, FORMAT, 3, content)?;
        }
        Ok(Some(value))
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}
