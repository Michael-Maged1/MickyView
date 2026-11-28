use crate::constants::MAX_IMAGE_DIMENSION;
use crate::error::{MickyError, Result};
use image::{imageops::FilterType, ImageBuffer, ImageFormat, Rgba};
use std::io::Cursor;

/// 32-bit BGRA bitmap with premultiplied alpha (ready for Win32 GDI / WTSAT_ARGB).
#[derive(Debug, Clone)]
pub struct BgraBitmap {
    pub width: u32,
    pub height: u32,
    /// Row-major top-down BGRA bytes, length == width * height * 4.
    pub data: Vec<u8>,
}

/// 32-bit RGBA bitmap with straight (non-premultiplied) alpha.
#[derive(Debug, Clone)]
pub struct RgbaBitmap {
    pub width: u32,
    pub height: u32,
    /// Row-major top-down RGBA bytes, length == width * height * 4.
    pub data: Vec<u8>,
}

/// Validate that source dimensions are non-zero and within `MAX_IMAGE_DIMENSION`.
pub fn validate_dimensions(width: u32, height: u32) -> Result<()> {
    if width == 0 || height == 0 {
        return Err(MickyError::DimensionsTooLarge {
            width,
            height,
            max: MAX_IMAGE_DIMENSION,
        });
    }
    if width > MAX_IMAGE_DIMENSION || height > MAX_IMAGE_DIMENSION {
        return Err(MickyError::DimensionsTooLarge {
            width,
            height,
            max: MAX_IMAGE_DIMENSION,
        });
    }
    Ok(())
}

/// Compute aspect-ratio-preserving target dimensions fitting inside `max_size x max_size`.
/// Never upscales if the source already fits within `max_size x max_size`.
pub fn compute_target_dimensions(src_w: u32, src_h: u32, max_size: u32) -> Result<(u32, u32)> {
    if max_size == 0 || max_size > MAX_IMAGE_DIMENSION {
        return Err(MickyError::InvalidTargetSize(max_size));
    }
    validate_dimensions(src_w, src_h)?;

    if src_w <= max_size && src_h <= max_size {
        return Ok((src_w, src_h));
    }

    let scale_w = max_size as f64 / src_w as f64;
    let scale_h = max_size as f64 / src_h as f64;
    let scale = scale_w.min(scale_h);

    let dst_w = ((src_w as f64 * scale).round() as u32).clamp(1, max_size);
    let dst_h = ((src_h as f64 * scale).round() as u32).clamp(1, max_size);
    Ok((dst_w, dst_h))
}

/// Compute target dimensions for vector sources (e.g. PDF) where we always scale
/// so the longest side matches `max_size` while keeping aspect ratio.
pub fn compute_vector_target_dimensions(src_w: f64, src_h: f64, max_size: u32) -> Result<(u32, u32)> {
    if max_size == 0 || max_size > MAX_IMAGE_DIMENSION {
        return Err(MickyError::InvalidTargetSize(max_size));
    }
    if !src_w.is_finite() || !src_h.is_finite() || src_w <= 0.0 || src_h <= 0.0 {
        return Err(MickyError::PdfRender(format!(
            "invalid PDF page dimensions: {src_w}x{src_h}"
        )));
    }
    let scale = (max_size as f64 / src_w).min(max_size as f64 / src_h);
    let dst_w = ((src_w * scale).round() as u32).clamp(1, max_size);
    let dst_h = ((src_h * scale).round() as u32).clamp(1, max_size);
    Ok((dst_w, dst_h))
}

/// Scale a straight-alpha RGBA image to fit `max_size` using Lanczos3 and convert
/// to 32-bit premultiplied BGRA.
pub fn scale_rgba_to_premul_bgra(
    rgba: Vec<u8>,
    src_w: u32,
    src_h: u32,
    max_size: u32,
) -> Result<BgraBitmap> {
    let (dst_w, dst_h) = compute_target_dimensions(src_w, src_h, max_size)?;
    let expected = (src_w as usize)
        .checked_mul(src_h as usize)
        .and_then(|v| v.checked_mul(4))
        .ok_or(MickyError::DimensionsTooLarge {
            width: src_w,
            height: src_h,
            max: MAX_IMAGE_DIMENSION,
        })?;
    if rgba.len() != expected {
        return Err(MickyError::PsdDecode(format!(
            "RGBA buffer size mismatch: got {}, expected {}",
            rgba.len(),
            expected
        )));
    }

    let resized_rgba: Vec<u8> = if dst_w == src_w && dst_h == src_h {
        rgba
    } else {
        let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
            ImageBuffer::from_raw(src_w, src_h, rgba).ok_or_else(|| {
                MickyError::PsdDecode("failed to construct RGBA image buffer".to_string())
            })?;
        let resized = image::imageops::resize(&img, dst_w, dst_h, FilterType::Lanczos3);
        resized.into_raw()
    };

    Ok(rgba_straight_to_bgra_premul(&resized_rgba, dst_w, dst_h))
}

/// Convert straight-alpha RGBA pixels to premultiplied-alpha BGRA pixels.
pub fn rgba_straight_to_bgra_premul(rgba: &[u8], width: u32, height: u32) -> BgraBitmap {
    let mut out = vec![0u8; rgba.len()];
    for (src, dst) in rgba.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        let r = src[0] as u16;
        let g = src[1] as u16;
        let b = src[2] as u16;
        let a = src[3] as u16;

        if a == 255 {
            dst[0] = b as u8;
            dst[1] = g as u8;
            dst[2] = r as u8;
            dst[3] = 255;
        } else if a == 0 {
            dst[0] = 0;
            dst[1] = 0;
            dst[2] = 0;
            dst[3] = 0;
        } else {
            dst[0] = ((b * a + 127) / 255) as u8;
            dst[1] = ((g * a + 127) / 255) as u8;
            dst[2] = ((r * a + 127) / 255) as u8;
            dst[3] = a as u8;
        }
    }
    BgraBitmap {
        width,
        height,
        data: out,
    }
}

/// Convert premultiplied BGRA back to straight RGBA (for PNG export and UI preview).
pub fn bgra_premul_to_rgba_straight(bgra: &BgraBitmap) -> RgbaBitmap {
    let mut out = vec![0u8; bgra.data.len()];
    for (src, dst) in bgra.data.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        let b = src[0] as u16;
        let g = src[1] as u16;
        let r = src[2] as u16;
        let a = src[3] as u16;

        if a == 255 {
            dst[0] = r as u8;
            dst[1] = g as u8;
            dst[2] = b as u8;
            dst[3] = 255;
        } else if a == 0 {
            dst[0] = 0;
            dst[1] = 0;
            dst[2] = 0;
            dst[3] = 0;
        } else {
            dst[0] = ((r * 255 + a / 2) / a).min(255) as u8;
            dst[1] = ((g * 255 + a / 2) / a).min(255) as u8;
            dst[2] = ((b * 255 + a / 2) / a).min(255) as u8;
            dst[3] = a as u8;
        }
    }
    RgbaBitmap {
        width: bgra.width,
        height: bgra.height,
        data: out,
    }
}

/// Encode a `BgraBitmap` to PNG bytes (converting premultiplied BGRA to straight RGBA).
pub fn encode_bgra_as_png(bgra: &BgraBitmap) -> Result<Vec<u8>> {
    let rgba = bgra_premul_to_rgba_straight(bgra);
    let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
        ImageBuffer::from_raw(rgba.width, rgba.height, rgba.data)
            .ok_or_else(|| MickyError::ImageEncode("invalid RGBA buffer".to_string()))?;
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, ImageFormat::Png)
        .map_err(|e| MickyError::ImageEncode(e.to_string()))?;
    Ok(buf.into_inner())
}
