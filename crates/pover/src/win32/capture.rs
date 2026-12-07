//! A copy of part of the screen, for the Remnant reader the player turns on. The pixels live only until they are
//! read: the caller hands them to the text recognition, which drops them; nothing is kept or saved.

use std::ffi::c_void;

use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDC, HGDIOBJ, ReleaseDC, SRCCOPY, SelectObject,
};

/// Pixels in BGRA order, top row first.
pub struct Picture {
    pub w: i32,
    pub h: i32,
    pub bgra: Vec<u8>,
}

impl Picture {
    /// Part of it, clamped to its size (debug builds: the Remnant demo reads a part of a screenshot).
    #[cfg(debug_assertions)]
    pub fn crop(&self, x: i32, y: i32, w: i32, h: i32) -> Picture {
        let x = x.clamp(0, self.w);
        let y = y.clamp(0, self.h);
        let w = w.clamp(0, self.w - x);
        let h = h.clamp(0, self.h - y);
        let mut bgra = Vec::with_capacity((w * h * 4) as usize);
        for row in y..y + h {
            let from = ((row * self.w + x) * 4) as usize;
            bgra.extend_from_slice(&self.bgra[from..from + (w * 4) as usize]);
        }
        Picture { w, h, bgra }
    }
}

/// What the screen shows in a rectangle (physical pixels), or None if Windows refuses.
pub fn screen(x: i32, y: i32, w: i32, h: i32) -> Option<Picture> {
    if w <= 0 || h <= 0 {
        return None;
    }
    unsafe {
        let screen = GetDC(None);
        if screen.is_invalid() {
            return None;
        }
        let mem = CreateCompatibleDC(Some(screen));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                // Negative: the top row first.
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let mut out = None;
        if let Ok(bitmap) = CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
            let old = SelectObject(mem, HGDIOBJ(bitmap.0));
            if BitBlt(mem, 0, 0, w, h, Some(screen), x, y, SRCCOPY).is_ok() && !bits.is_null() {
                let bytes = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize);
                out = Some(Picture { w, h, bgra: bytes.to_vec() });
            }
            SelectObject(mem, old);
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
        }
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        out
    }
}
