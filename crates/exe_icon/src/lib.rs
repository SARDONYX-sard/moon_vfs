//! The icon of a program file, as RGBA pixels ready for a GPU texture.
//!
//! On Windows the shell extracts the icon resource of an `.exe` (or the icon associated
//! with any other file). Other platforms have no icon inside executables, so [`load`]
//! returns `None` there and callers show a generic glyph.

/// Straight (not premultiplied) RGBA pixels, row by row from the top.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Icon {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The icon of `path` at about `size` pixels square, or `None` when there is none.
pub fn load(path: &std::path::Path, size: u32) -> Option<Icon> {
    #[cfg(windows)]
    {
        windows::load(path, size)
    }
    #[cfg(not(windows))]
    {
        let _ = (path, size);
        None
    }
}

#[cfg(windows)]
mod windows {
    use std::{os::windows::ffi::OsStrExt as _, path::Path};

    use windows_sys::Win32::{
        Graphics::Gdi::{
            BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, GetObjectW,
            HBITMAP, ReleaseDC,
        },
        UI::{
            Shell::SHDefExtractIconW,
            WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO},
        },
    };

    use super::Icon;

    pub(super) fn load(path: &Path, size: u32) -> Option<Icon> {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut icon: HICON = std::ptr::null_mut();
        // The low word of the size argument is the large icon's size.
        // SAFETY: `wide` is NUL-terminated; `icon` receives an owned icon handle.
        let hr = unsafe { SHDefExtractIconW(wide.as_ptr(), 0, 0, &raw mut icon, std::ptr::null_mut(), size & 0xFFFF) };
        if hr != 0 || icon.is_null() {
            return None;
        }
        let pixels = pixels(icon);
        // SAFETY: the icon was created for us by the shell.
        unsafe { DestroyIcon(icon) };
        pixels
    }

    /// The color bitmap of an icon as RGBA.
    fn pixels(icon: HICON) -> Option<Icon> {
        // SAFETY: ICONINFO is plain data; all zeros is a valid value.
        let mut info: ICONINFO = unsafe { std::mem::zeroed() };
        // SAFETY: `icon` is valid; on success the two bitmaps are ours to delete.
        if unsafe { GetIconInfo(icon, &raw mut info) } == 0 {
            return None;
        }
        let result = read_bitmap(info.hbmColor);
        // SAFETY: both bitmaps came from GetIconInfo (null ones are ignored).
        unsafe {
            DeleteObject(info.hbmColor);
            DeleteObject(info.hbmMask);
        }
        result
    }

    fn read_bitmap(bitmap: HBITMAP) -> Option<Icon> {
        if bitmap.is_null() {
            return None; // monochrome icon: rare for programs, not worth supporting
        }
        // SAFETY: BITMAP is plain data; all zeros is a valid value.
        let mut bm: BITMAP = unsafe { std::mem::zeroed() };
        // SAFETY: `bm` is a BITMAP-sized buffer.
        if unsafe { GetObjectW(bitmap, size_of::<BITMAP>() as i32, (&raw mut bm).cast()) } == 0 {
            return None;
        }
        let (width, height) = (u32::try_from(bm.bmWidth).ok()?, u32::try_from(bm.bmHeight).ok()?);
        // SAFETY: BITMAPINFO is plain data; all zeros is a valid value.
        let mut header: BITMAPINFO = unsafe { std::mem::zeroed() };
        header.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: bm.bmWidth,
            biHeight: bm.bmHeight.checked_neg()?, // negative: rows from the top
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            // SAFETY: BITMAPINFOHEADER is plain data; all zeros is a valid value.
            ..unsafe { std::mem::zeroed() }
        };
        let mut bgra = vec![0u8; width.checked_mul(height)?.checked_mul(4)? as usize];
        // SAFETY: the screen DC is released below; `bgra` holds width*height 32-bit pixels.
        let lines = unsafe {
            let dc = GetDC(std::ptr::null_mut());
            let lines = GetDIBits(dc, bitmap, 0, height, bgra.as_mut_ptr().cast(), &raw mut header, DIB_RGB_COLORS);
            ReleaseDC(std::ptr::null_mut(), dc);
            lines
        };
        if lines == 0 {
            return None;
        }
        // Old icons have no alpha channel (all zero): treat them as opaque.
        let has_alpha = bgra.as_chunks::<4>().0.iter().any(|p| p[3] != 0);
        for p in bgra.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
            if !has_alpha {
                p[3] = 255;
            }
        }
        Some(Icon { width, height, rgba: bgra })
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn reads_the_icon_of_notepad() {
            let windir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
            let icon = super::load(&std::path::Path::new(&windir).join("notepad.exe"), 32);
            let icon = icon.unwrap_or_else(|| panic!("no icon"));
            assert_eq!(icon.rgba.len(), (icon.width * icon.height * 4) as usize);
            assert!(icon.rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 0));
        }
    }
}
