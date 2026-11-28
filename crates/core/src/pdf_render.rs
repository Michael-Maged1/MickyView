use crate::constants::{MAX_PDF_BYTES, PDFIUM_FILE_NAME};
use crate::error::{MickyError, Result};
use crate::image_ops::{
    compute_vector_target_dimensions, rgba_straight_to_bgra_premul, BgraBitmap,
};
use pdfium_render::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// Cached Pdfium instance kept loaded for the lifetime of the process so repeated
/// PDF/AI thumbnails don't reload `pdfium.dll` on every file.
struct CachedPdfium {
    dir: PathBuf,
    pdfium: Pdfium,
}

// SAFETY: Access to `CachedPdfium` is strictly serialized through `PDFIUM_STATE` Mutex.
unsafe impl Send for CachedPdfium {}

static PDFIUM_STATE: OnceLock<Mutex<Option<CachedPdfium>>> = OnceLock::new();

fn with_pdfium<T>(
    pdfium_dir: Option<&Path>,
    f: impl FnOnce(&Pdfium) -> Result<T>,
) -> Result<T> {
    let dir = match pdfium_dir {
        Some(d) => d.to_path_buf(),
        None => resolve_module_dir()?,
    };
    let dll_path = dir.join(PDFIUM_FILE_NAME);
    if !dll_path.is_file() {
        return Err(MickyError::PdfiumNotFound(dll_path.display().to_string()));
    }

    let mutex = PDFIUM_STATE.get_or_init(|| Mutex::new(None));
    let mut guard = mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    let needs_load = match guard.as_ref() {
        Some(cached) => cached.dir != dir,
        None => true,
    };

    if needs_load {
        let bindings = Pdfium::bind_to_library(&dll_path)
            .map_err(|e| MickyError::PdfRender(format!("failed to load pdfium.dll: {e}")))?;
        *guard = Some(CachedPdfium {
            dir,
            pdfium: Pdfium::new(bindings),
        });
    }

    let cached = guard
        .as_ref()
        .ok_or_else(|| MickyError::PdfRender("pdfium state unavailable".to_string()))?;
    f(&cached.pdfium)
}

pub struct PdfRenderOutput {
    pub bitmap: BgraBitmap,
    pub page_count: u32,
    pub page_width_pt: u32,
    pub page_height_pt: u32,
}

/// Resolve the directory containing the currently executing module (DLL or EXE)
/// using `GetModuleHandleExW` + `GetModuleFileNameW`, NEVER the current working directory.
#[cfg(windows)]
pub fn resolve_module_dir() -> Result<PathBuf> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::System::LibraryLoader::{
        GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
        GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    };

    unsafe {
        let mut hmodule = HMODULE::default();
        let fn_ptr = resolve_module_dir as *const () as *const u16;
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR::from_raw(fn_ptr),
            &mut hmodule,
        )
        .map_err(|e| MickyError::PdfRender(format!("GetModuleHandleExW failed: {e}")))?;

        let mut buf = vec![0u16; 32_768];
        let len = GetModuleFileNameW(hmodule, &mut buf) as usize;
        if len == 0 || len >= buf.len() {
            return Err(MickyError::PdfRender("GetModuleFileNameW failed".to_string()));
        }
        let full_path = PathBuf::from(String::from_utf16_lossy(&buf[..len]));
        full_path
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| MickyError::PdfRender("module path has no parent directory".to_string()))
    }
}

#[cfg(not(windows))]
pub fn resolve_module_dir() -> Result<PathBuf> {
    std::env::current_exe()?
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| MickyError::PdfRender("exe path has no parent directory".to_string()))
}

/// Fast PDF/AI metadata inspection (page count + page 1 dimensions) without rasterizing pixels.
pub fn inspect_pdf_info(bytes: &[u8], pdfium_dir: Option<&Path>) -> Result<(u32, u32, u32)> {
    if bytes.len() as u64 > MAX_PDF_BYTES {
        return Err(MickyError::FileTooLarge {
            actual: bytes.len() as u64,
            limit: MAX_PDF_BYTES,
        });
    }
    with_pdfium(pdfium_dir, |pdfium| {
        let doc = pdfium
            .load_pdf_from_byte_slice(bytes, None)
            .map_err(|e| MickyError::PdfRender(format!("failed to open PDF: {e}")))?;
        let count = doc.pages().len() as u32;
        let page = doc
            .pages()
            .get(0)
            .map_err(|e| MickyError::PdfRender(format!("PDF has no page 1: {e}")))?;
        Ok((
            count,
            page.width().value.round().max(1.0) as u32,
            page.height().value.round().max(1.0) as u32,
        ))
    })
}

/// Render page 1 of a PDF or PDF-compatible AI file into a 32-bit premultiplied BGRA bitmap
/// with a white background, returning metadata as well.
pub fn render_pdf_with_info(
    bytes: &[u8],
    max_size: u32,
    pdfium_dir: Option<&Path>,
) -> Result<PdfRenderOutput> {
    if bytes.len() as u64 > MAX_PDF_BYTES {
        return Err(MickyError::FileTooLarge {
            actual: bytes.len() as u64,
            limit: MAX_PDF_BYTES,
        });
    }

    with_pdfium(pdfium_dir, |pdfium| {
        let document = pdfium
            .load_pdf_from_byte_slice(bytes, None)
            .map_err(|e| MickyError::PdfRender(format!("failed to open PDF: {e}")))?;

        let page_count = document.pages().len() as u32;
        let page = document
            .pages()
            .get(0)
            .map_err(|e| MickyError::PdfRender(format!("PDF has no page 1: {e}")))?;

        let page_w = page.width().value as f64;
        let page_h = page.height().value as f64;
        let (dst_w, dst_h) = compute_vector_target_dimensions(page_w, page_h, max_size)?;

        let render_config = PdfRenderConfig::new()
            .set_target_width(dst_w as i32)
            .set_target_height(dst_h as i32)
            .clear_before_rendering(true)
            .set_clear_color(PdfColor::WHITE)
            .render_form_data(true)
            .render_annotations(true);

        let bitmap = page
            .render_with_config(&render_config)
            .map_err(|e| MickyError::PdfRender(format!("failed to render PDF page 1: {e}")))?;

        let actual_w = bitmap.width() as u32;
        let actual_h = bitmap.height() as u32;

        // Composite over opaque white to guarantee white background regardless of PDF transparency.
        let mut rgba = bitmap.as_rgba_bytes();
        for px in rgba.chunks_exact_mut(4) {
            let a = px[3] as u16;
            if a < 255 {
                let inv = 255 - a;
                px[0] = ((px[0] as u16 * a + 255 * inv + 127) / 255) as u8;
                px[1] = ((px[1] as u16 * a + 255 * inv + 127) / 255) as u8;
                px[2] = ((px[2] as u16 * a + 255 * inv + 127) / 255) as u8;
                px[3] = 255;
            }
        }

        Ok(PdfRenderOutput {
            bitmap: rgba_straight_to_bgra_premul(&rgba, actual_w, actual_h),
            page_count,
            page_width_pt: page_w.round().max(1.0) as u32,
            page_height_pt: page_h.round().max(1.0) as u32,
        })
    })
}

/// Backward-compatible convenience wrapper.
pub fn render_pdf(bytes: &[u8], max_size: u32, pdfium_dir: Option<&Path>) -> Result<BgraBitmap> {
    Ok(render_pdf_with_info(bytes, max_size, pdfium_dir)?.bitmap)
}
