// SPDX-License-Identifier: 0BSD
//! The replay toolbar uses native fonts. Only its strip needs a GDI bitmap.
use super::*;
use ow_render::Renderer;
use ow_themes::{Canvas, Viewport};
use raw_window_handle::{
    RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle,
};

pub(super) struct Display {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    renderer: Renderer,
    canvas: Canvas,
    toolbar: Option<Toolbar>,
}

impl Display {
    pub(super) fn new(hwnd: HWND, module: HINSTANCE) -> Option<Self> {
        if std::env::var_os("OPENWORMS_SOFTWARE").is_some() {
            return None;
        }
        let instance = wgpu::Instance::default();
        let mut handle = Win32WindowHandle::new(std::num::NonZeroIsize::new(hwnd as isize)?);
        handle.hinstance = std::num::NonZeroIsize::new(module as isize);
        // SAFETY: Window owns this surface and drops it before DestroyWindow.
        let surface = unsafe {
            instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: RawDisplayHandle::Windows(WindowsDisplayHandle::new()),
                raw_window_handle: RawWindowHandle::Win32(handle),
            })
        }
        .ok()?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .ok()?;
        let mut config = surface.get_default_config(&adapter, 1, 1)?;
        // Palette colours are already display encoded.
        config.format = surface
            .get_capabilities(&adapter)
            .formats
            .into_iter()
            .find(|f| {
                matches!(
                    f,
                    wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
                )
            })?;
        config.usage |= surface.get_capabilities(&adapter).usages & wgpu::TextureUsages::COPY_SRC;
        config.present_mode = wgpu::PresentMode::AutoNoVsync;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&Default::default())).ok()?;
        let renderer = Renderer::new(device, queue, config.format);
        Some(Self {
            surface,
            config,
            renderer,
            canvas: Canvas::default(),
            toolbar: None,
        })
    }

    fn draw(
        &mut self,
        size: (i32, i32),
        top: i32,
        overlay: bool,
        font: HFONT,
        record: impl FnOnce(&mut Canvas) -> Option<Viewport>,
        paint: impl FnOnce(HDC),
    ) -> Result<(), &'static str> {
        let (w, h) = size;
        if w <= 0 || top <= 0 || h < top {
            return Ok(());
        }
        let limit = self.renderer.device.limits().max_texture_dimension_2d;
        if w as u32 > limit || h as u32 > limit {
            return Err("window exceeds surface limits");
        }
        if (self.config.width, self.config.height) != (w as u32, h as u32) {
            self.config.width = w as u32;
            self.config.height = h as u32;
            self.surface.configure(&self.renderer.device, &self.config);
        }
        let frame = match self.surface.get_current_texture() {
            Ok(frame) => frame,
            Err(wgpu::SurfaceError::Timeout) => return Ok(()),
            Err(wgpu::SurfaceError::Outdated | wgpu::SurfaceError::Lost) => {
                self.surface.configure(&self.renderer.device, &self.config);
                self.surface
                    .get_current_texture()
                    .map_err(|_| "surface recovery failed")?
            }
            Err(_) => return Err("surface unavailable"),
        };
        let offset = if overlay { 0 } else { top };
        if self.toolbar.as_ref().map(|t| t.size) != Some((w, h - offset)) {
            self.toolbar = Toolbar::new(w, h - offset);
        }
        let toolbar = self.toolbar.as_mut().ok_or("toolbar allocation failed")?;
        let strip = toolbar.draw(offset, font, paint);
        let view = record(&mut self.canvas).ok_or("frame unavailable")?;
        self.renderer.draw(
            &self.canvas,
            view,
            &frame.texture.create_view(&Default::default()),
            [w as u32, h as u32, top as u32],
            strip,
        )?;
        frame.present();
        Ok(())
    }
}

impl Window {
    pub fn present_gpu(
        &mut self,
        top: i32,
        overlay: bool,
        record: impl FnOnce(&mut Canvas) -> Option<Viewport>,
        paint: impl FnOnce(HDC),
    ) -> bool {
        let size = self.size();
        let Some(gpu) = &mut self.gpu else {
            return false;
        };
        if gpu
            .draw(size, top, overlay, self.font, record, paint)
            .is_err()
        {
            self.gpu = None;
            return false;
        }
        true
    }
}

impl Window {
    pub fn render_frontend(&self, (w, h): (i32, i32), paint: impl FnOnce(HDC)) -> Option<Vec<u32>> {
        if w <= 0 || h <= 0 {
            return None;
        }
        let mut bitmap = Toolbar::new(w, h)?;
        Some(
            bitmap
                .draw(0, self.font, |dc| {
                    unsafe {
                        PatBlt(dc, 0, 0, w, h, BLACKNESS);
                    }
                    paint(dc);
                })
                .to_vec(),
        )
    }
}

struct Toolbar {
    size: (i32, i32),
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
}
impl Toolbar {
    fn new(w: i32, h: i32) -> Option<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: GDI allocates a top-down DIB with exactly w * h tightly packed pixels.
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() {
                DeleteDC(dc);
                return None;
            }
            let old = SelectObject(dc, bitmap);
            SetBkMode(dc, TRANSPARENT as i32);
            Some(Self {
                size: (w, h),
                dc,
                bitmap,
                old,
                bits: bits.cast(),
            })
        }
    }

    fn draw(&mut self, offset: i32, font: HFONT, paint: impl FnOnce(HDC)) -> &[u32] {
        let len = self.size.0 as usize * self.size.1 as usize;
        // SAFETY: no slice lives across a GDI write. Flush before reading the DIB.
        unsafe {
            std::slice::from_raw_parts_mut(self.bits, len).fill(0xff00ff);
            let old = SelectObject(self.dc, font);
            SetViewportOrgEx(self.dc, 0, -offset, null_mut());
            paint(self.dc);
            SelectObject(self.dc, old);
            GdiFlush();
            std::slice::from_raw_parts(self.bits, len)
        }
    }
}
impl Drop for Toolbar {
    fn drop(&mut self) {
        // SAFETY: deselect the owned bitmap before freeing it and its DC.
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}
