pub mod constants;
pub mod detect;
pub mod error;
pub mod image_ops;
pub mod pdf_render;
pub mod psd_render;
pub mod registration;

use crate::constants::{DEFAULT_RENDER_TIMEOUT_MS, MAX_PDF_BYTES, MAX_PSD_BYTES};
use crate::detect::{detect_kind, FileKind};
use crate::error::{MickyError, Result};
use crate::image_ops::BgraBitmap;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Rich render output including bitmap and file metadata.
pub struct RenderOutput {
    pub bitmap: BgraBitmap,
    pub format: String,
    pub orig_width: u32,
    pub orig_height: u32,
    pub color_mode: String,
    pub page_count: Option<u32>,
    pub used_embedded_thumb: bool,
    pub elapsed_ms: u64,
}

/// Render a PSD, PSB, PDF, or PDF-compatible AI from bytes with rich metadata.
pub fn render_bytes_with_info(
    bytes: &[u8],
    max_size: u32,
    pdfium_dir: Option<&Path>,
) -> Result<RenderOutput> {
    let start = Instant::now();
    let kind = detect_kind(bytes).ok_or(MickyError::UnsupportedFormat)?;
    match kind {
        FileKind::Psd => {
            let out = psd_render::render_psd_with_info(bytes, max_size)?;
            Ok(RenderOutput {
                bitmap: out.bitmap,
                format: out.info.format_label().to_string(),
                orig_width: out.info.width,
                orig_height: out.info.height,
                color_mode: out.info.color_mode_label(),
                page_count: None,
                used_embedded_thumb: out.used_embedded_thumb,
                elapsed_ms: start.elapsed().as_millis() as u64,
            })
        }
        FileKind::Pdf => {
            let out = pdf_render::render_pdf_with_info(bytes, max_size, pdfium_dir)?;
            Ok(RenderOutput {
                bitmap: out.bitmap,
                format: "PDF".to_string(),
                orig_width: out.page_width_pt,
                orig_height: out.page_height_pt,
                color_mode: "Vector".to_string(),
                page_count: Some(out.page_count),
                used_embedded_thumb: false,
                elapsed_ms: start.elapsed().as_millis() as u64,
            })
        }
    }
}

/// Render a PSD/PSB/PDF/AI from an in-memory byte slice into a 32-bit premultiplied BGRA bitmap.
pub fn render_bytes(
    bytes: &[u8],
    max_size: u32,
    pdfium_dir: Option<&Path>,
) -> Result<BgraBitmap> {
    Ok(render_bytes_with_info(bytes, max_size, pdfium_dir)?.bitmap)
}

/// Render with a timeout guard (spawns a worker thread so a pathological file cannot hang Explorer).
pub fn render_bytes_with_timeout(
    bytes: Vec<u8>,
    max_size: u32,
    pdfium_dir: Option<std::path::PathBuf>,
    timeout_ms: u64,
) -> Result<BgraBitmap> {
    let (tx, rx) = mpsc::channel();
    let _handle = std::thread::Builder::new()
        .name("mickyview-render".to_string())
        .spawn(move || {
            let res = render_bytes(&bytes, max_size, pdfium_dir.as_deref());
            let _ = tx.send(res);
        })?;

    match rx.recv_timeout(Duration::from_millis(timeout_ms)) {
        Ok(res) => res,
        Err(mpsc::RecvTimeoutError::Timeout) => Err(MickyError::Timeout(timeout_ms)),
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            Err(MickyError::Panic("render worker thread terminated".to_string()))
        }
    }
}

/// Read a file from disk (enforcing size limits before reading) and render it with metadata.
pub fn render_file_with_info(
    path: &Path,
    max_size: u32,
    pdfium_dir: Option<&Path>,
) -> Result<RenderOutput> {
    let meta = std::fs::metadata(path)?;
    let len = meta.len();
    let max_any = MAX_PSD_BYTES.max(MAX_PDF_BYTES);
    if len > max_any {
        return Err(MickyError::FileTooLarge {
            actual: len,
            limit: max_any,
        });
    }
    let bytes = std::fs::read(path)?;
    let (tx, rx) = mpsc::channel();
    let dir_owned = pdfium_dir.map(Path::to_path_buf);
    let _handle = std::thread::Builder::new()
        .name("mickyview-render".to_string())
        .spawn(move || {
            let res = render_bytes_with_info(&bytes, max_size, dir_owned.as_deref());
            let _ = tx.send(res);
        })?;

    match rx.recv_timeout(Duration::from_millis(DEFAULT_RENDER_TIMEOUT_MS)) {
        Ok(res) => res,
        Err(mpsc::RecvTimeoutError::Timeout) => Err(MickyError::Timeout(DEFAULT_RENDER_TIMEOUT_MS)),
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            Err(MickyError::Panic("render worker thread terminated".to_string()))
        }
    }
}

/// Read a file from disk and return just the `BgraBitmap`.
pub fn render_file(
    path: &Path,
    max_size: u32,
    pdfium_dir: Option<&Path>,
) -> Result<BgraBitmap> {
    Ok(render_file_with_info(path, max_size, pdfium_dir)?.bitmap)
}

/// Produce a short one-line InfoTip string for Explorer hover tooltips (fast header read).
pub fn inspect_file_infotip(path: &Path, pdfium_dir: Option<&Path>) -> Result<String> {
    use std::io::Read;

    let meta = std::fs::metadata(path)?;
    let len = meta.len();
    let mut file = std::fs::File::open(path)?;

    // Read first 64 KB to detect format and parse PSD/PSB header + resources fast
    let head_len = (len as usize).min(65_536);
    let mut head = vec![0u8; head_len];
    file.read_exact(&mut head)?;

    match detect_kind(&head) {
        Some(FileKind::Psd) => {
            let info = psd_render::inspect_psd_header(&head)?;
            let icc = if info.has_icc_profile { " • ICC" } else { "" };
            Ok(format!(
                "MickyView • {} {}×{} ({}{})",
                info.format_label(),
                info.width,
                info.height,
                info.color_mode_label(),
                icc
            ))
        }
        Some(FileKind::Pdf) => {
            if len > MAX_PDF_BYTES {
                return Ok("MickyView • PDF".to_string());
            }
            let bytes = std::fs::read(path)?;
            let (pages, w, h) = pdf_render::inspect_pdf_info(&bytes, pdfium_dir)?;
            let ext_is_ai = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("ai"));
            let label = if ext_is_ai { "AI (PDF)" } else { "PDF" };
            Ok(format!("MickyView • {label} • {pages} page(s) • {w}×{h} pt"))
        }
        None => Err(MickyError::UnsupportedFormat),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::{MAX_IMAGE_DIMENSION, MAX_PDF_BYTES, MAX_PSD_BYTES};
    use crate::image_ops::{
        bgra_premul_to_rgba_straight, compute_target_dimensions, rgba_straight_to_bgra_premul,
        scale_rgba_to_premul_bgra,
    };

    #[test]
    fn test_detect_magic_bytes() {
        assert_eq!(detect_kind(b"8BPS\x00\x01rest"), Some(FileKind::Psd));
        assert_eq!(detect_kind(b"8BPS\x00\x02psb"), Some(FileKind::Psd));
        assert_eq!(detect_kind(b"%PDF-1.7\n"), Some(FileKind::Pdf));
        assert_eq!(detect_kind(b"junk%PDF-1.4"), Some(FileKind::Pdf));
        assert_eq!(detect_kind(b"PNG\x89\x50\x4E\x47"), None);
        assert_eq!(detect_kind(b""), None);
    }

    #[test]
    fn test_scaling_aspect_ratio() {
        assert_eq!(compute_target_dimensions(2000, 1000, 256).unwrap(), (256, 128));
        assert_eq!(compute_target_dimensions(1000, 2000, 256).unwrap(), (128, 256));
        assert_eq!(compute_target_dimensions(100, 50, 256).unwrap(), (100, 50));
        assert_eq!(compute_target_dimensions(10_000, 10, 256).unwrap(), (256, 1));
    }

    #[test]
    fn test_dimension_and_target_limits() {
        assert!(matches!(
            compute_target_dimensions(MAX_IMAGE_DIMENSION + 1, 100, 256),
            Err(MickyError::DimensionsTooLarge { .. })
        ));
        assert!(matches!(
            compute_target_dimensions(100, MAX_IMAGE_DIMENSION + 1, 256),
            Err(MickyError::DimensionsTooLarge { .. })
        ));
        assert!(matches!(
            compute_target_dimensions(100, 100, 0),
            Err(MickyError::InvalidTargetSize(0))
        ));
    }

    #[test]
    fn test_premultiplied_bgra_roundtrip() {
        let rgba = vec![232u8, 147, 90, 128];
        let bgra = rgba_straight_to_bgra_premul(&rgba, 1, 1);
        assert_eq!(bgra.data[3], 128);
        assert_eq!(bgra.data[2], ((232u16 * 128 + 127) / 255) as u8);
        assert_eq!(bgra.data[1], ((147u16 * 128 + 127) / 255) as u8);
        assert_eq!(bgra.data[0], ((90u16 * 128 + 127) / 255) as u8);

        let back = bgra_premul_to_rgba_straight(&bgra);
        assert!((back.data[0] as i16 - 232).abs() <= 1);
        assert!((back.data[1] as i16 - 147).abs() <= 1);
        assert!((back.data[2] as i16 - 90).abs() <= 1);
        assert_eq!(back.data[3], 128);
    }

    #[test]
    fn test_scale_rgba_buffer() {
        let rgba = vec![255u8; 4 * 2 * 4];
        let bgra = scale_rgba_to_premul_bgra(rgba, 4, 2, 2).unwrap();
        assert_eq!(bgra.width, 2);
        assert_eq!(bgra.height, 1);
        assert_eq!(bgra.data, vec![255u8; 2 * 1 * 4]);
    }

    #[test]
    fn test_psb_v2_and_16bit_decode() {
        // Minimal 4x2 16-bit RGB PSB (version 2, raw uncompressed)
        let mut buf = Vec::new();
        buf.extend_from_slice(b"8BPS");
        buf.extend_from_slice(&2u16.to_be_bytes()); // version 2 = PSB
        buf.extend_from_slice(&[0u8; 6]);
        buf.extend_from_slice(&3u16.to_be_bytes()); // 3 channels
        buf.extend_from_slice(&2u32.to_be_bytes()); // height = 2
        buf.extend_from_slice(&4u32.to_be_bytes()); // width = 4
        buf.extend_from_slice(&16u16.to_be_bytes()); // 16-bit!
        buf.extend_from_slice(&3u16.to_be_bytes()); // RGB
        buf.extend_from_slice(&0u32.to_be_bytes()); // Color Mode len
        buf.extend_from_slice(&0u32.to_be_bytes()); // Image Resources len
        buf.extend_from_slice(&0u64.to_be_bytes()); // PSB Layer & Mask len (u64!)
        buf.extend_from_slice(&0u16.to_be_bytes()); // Raw compression
        // 3 channels * 8 pixels * 2 bytes = 48 bytes (all 0xFFFF -> white)
        buf.extend_from_slice(&vec![0xFFu8; 48]);

        let out = render_bytes_with_info(&buf, 256, None).unwrap();
        assert_eq!(out.format, "PSB");
        assert_eq!(out.color_mode, "RGB 16-bit");
        assert_eq!(out.bitmap.width, 4);
        assert_eq!(out.bitmap.height, 2);
        assert_eq!(out.bitmap.data[0..4], [255, 255, 255, 255]);
    }

    #[test]
    fn test_psd_header_dimension_limit_rejected_before_alloc() {
        let mut hdr = vec![0u8; 26];
        hdr[0..4].copy_from_slice(b"8BPS");
        hdr[4..6].copy_from_slice(&1u16.to_be_bytes());
        hdr[12..14].copy_from_slice(&3u16.to_be_bytes());
        hdr[14..18].copy_from_slice(&40_000u32.to_be_bytes());
        hdr[18..22].copy_from_slice(&40_000u32.to_be_bytes());
        hdr[22..24].copy_from_slice(&8u16.to_be_bytes());
        hdr[24..26].copy_from_slice(&3u16.to_be_bytes());

        let err = psd_render::render_psd(&hdr, 256).unwrap_err();
        assert!(matches!(err, MickyError::DimensionsTooLarge { .. }));
    }

    #[test]
    fn test_corrupt_psd_and_pdf_return_error_never_crash() {
        let corrupt_psd = b"8BPS\x00\x01\x00\x00\x00\x00\x00\x00\x00\x03\x00\x00\x00\x10\x00\x00\x00\x10\x00\x08\x00\x03CORRUPT";
        assert!(render_bytes(corrupt_psd, 256, None).is_err());

        let corrupt_pdf = b"%PDF-1.7\nthis is definitely not a valid pdf";
        assert!(render_bytes(corrupt_pdf, 256, Some(Path::new("e:\\MickyView\\assets"))).is_err());

        let unknown = b"NOT_A_VALID_FILE";
        assert!(matches!(
            render_bytes(unknown, 256, None),
            Err(MickyError::UnsupportedFormat)
        ));
    }

    #[test]
    fn test_limits_constants() {
        assert_eq!(MAX_PSD_BYTES, 512 * 1024 * 1024);
        assert_eq!(MAX_PDF_BYTES, 200 * 1024 * 1024);
        assert_eq!(MAX_IMAGE_DIMENSION, 30_000);
    }
}
