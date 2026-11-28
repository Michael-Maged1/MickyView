use crate::constants::{MAX_IMAGE_DIMENSION, MAX_PSD_BYTES, PSD_MAGIC};
use crate::error::{MickyError, Result};
use crate::image_ops::{scale_rgba_to_premul_bgra, validate_dimensions, BgraBitmap};
use std::panic::{catch_unwind, AssertUnwindSafe};

#[derive(Debug, Clone)]
pub struct PsdInfo {
    pub version: u16, // 1 = PSD, 2 = PSB
    pub channels: u16,
    pub height: u32,
    pub width: u32,
    pub depth: u16,
    pub color_mode: u16,
    pub has_icc_profile: bool,
}

impl PsdInfo {
    pub fn format_label(&self) -> &'static str {
        if self.version == 2 {
            "PSB"
        } else {
            "PSD"
        }
    }

    pub fn color_mode_label(&self) -> String {
        let mode = match self.color_mode {
            0 => "Bitmap",
            1 => "Grayscale",
            2 => "Indexed",
            3 => "RGB",
            4 => "CMYK",
            7 => "Multichannel",
            8 => "Duotone",
            9 => "Lab",
            _ => "Unknown",
        };
        format!("{mode} {}-bit", self.depth)
    }
}

pub struct PsdRenderOutput {
    pub bitmap: BgraBitmap,
    pub info: PsdInfo,
    pub used_embedded_thumb: bool,
}

pub fn parse_psd_header(bytes: &[u8]) -> Result<PsdInfo> {
    if bytes.len() < 26 {
        return Err(MickyError::PsdDecode("PSD header truncated".to_string()));
    }
    if &bytes[0..4] != PSD_MAGIC {
        return Err(MickyError::UnsupportedFormat);
    }
    let version = u16::from_be_bytes([bytes[4], bytes[5]]);
    if version != 1 && version != 2 {
        return Err(MickyError::UnsupportedPsdMode(format!(
            "unsupported PSD version {version}"
        )));
    }
    let channels = u16::from_be_bytes([bytes[12], bytes[13]]);
    let height = u32::from_be_bytes([bytes[14], bytes[15], bytes[16], bytes[17]]);
    let width = u32::from_be_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]);
    let depth = u16::from_be_bytes([bytes[22], bytes[23]]);
    let color_mode = u16::from_be_bytes([bytes[24], bytes[25]]);

    Ok(PsdInfo {
        version,
        channels,
        height,
        width,
        depth,
        color_mode,
        has_icc_profile: false,
    })
}

/// Fast header-only inspection for InfoTip / hover metadata (no pixel decoding).
pub fn inspect_psd_header(bytes: &[u8]) -> Result<PsdInfo> {
    let mut info = parse_psd_header(bytes)?;
    if let Ok((_thumb, has_icc)) = scan_image_resources(bytes) {
        info.has_icc_profile = has_icc;
    }
    Ok(info)
}

/// Scan the 8BIM Image Resources section for:
/// - Embedded JPEG thumbnail (Resource ID 1036 RGB or 1033 BGR)
/// - Presence of an ICC profile (Resource ID 1039)
fn scan_image_resources(bytes: &[u8]) -> Result<(Option<(u16, &[u8])>, bool)> {
    let mut offset: usize = 26;
    let color_data_len = read_u32_be(bytes, &mut offset)? as usize;
    offset = offset
        .checked_add(color_data_len)
        .ok_or_else(|| MickyError::PsdDecode("overflow in color mode section".to_string()))?;

    let resources_len = read_u32_be(bytes, &mut offset)? as usize;
    let resources_end = offset
        .checked_add(resources_len)
        .ok_or_else(|| MickyError::PsdDecode("overflow in image resources section".to_string()))?;
    if resources_end > bytes.len() {
        return Ok((None, false));
    }

    let mut thumb: Option<(u16, &[u8])> = None;
    let mut has_icc = false;

    while offset + 12 <= resources_end {
        if &bytes[offset..offset + 4] != b"8BIM" {
            break;
        }
        offset += 4;
        let res_id = u16::from_be_bytes([bytes[offset], bytes[offset + 1]]);
        offset += 2;

        // Pascal string (padded to even total length including length byte)
        let name_len = bytes[offset] as usize;
        let name_padded = (name_len + 1 + 1) & !1;
        offset = offset.saturating_add(name_padded);
        if offset + 4 > resources_end {
            break;
        }

        let data_len = u32::from_be_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ]) as usize;
        offset += 4;

        let data_end = match offset.checked_add(data_len) {
            Some(e) if e <= resources_end => e,
            _ => break,
        };

        if res_id == 1039 {
            has_icc = true;
        } else if (res_id == 1036 || res_id == 1033) && data_len > 28 {
            // Thumbnail resource header is 28 bytes; bytes[0..4] == 1 means kJpegRGB
            let fmt = u32::from_be_bytes([
                bytes[offset],
                bytes[offset + 1],
                bytes[offset + 2],
                bytes[offset + 3],
            ]);
            if fmt == 1 {
                let jpeg_slice = &bytes[offset + 28..data_end];
                // Prefer 1036 over 1033
                if thumb.is_none() || res_id == 1036 {
                    thumb = Some((res_id, jpeg_slice));
                }
            }
        }

        // Data is padded to even byte boundary
        let padded_len = (data_len + 1) & !1;
        offset = offset.saturating_add(padded_len);
    }

    Ok((thumb, has_icc))
}

/// Try decoding the embedded 8BIM JPEG thumbnail.
fn try_decode_embedded_thumb(
    res_id: u16,
    jpeg_bytes: &[u8],
    max_size: u32,
) -> Option<BgraBitmap> {
    let img = image::load_from_memory_with_format(jpeg_bytes, image::ImageFormat::Jpeg).ok()?;
    let w = img.width();
    let h = img.height();
    // Only use embedded thumbnail if it's reasonably sharp for the requested size
    // (for Explorer thumbnails <= 256px, Photoshop's 160px/256px embedded thumb is ideal;
    // for large Preview Pane requests > 320px, decode the full composite instead).
    if max_size > 320 && w.max(h) < max_size / 2 {
        return None;
    }
    let mut rgba = img.to_rgba8().into_raw();
    if res_id == 1033 {
        // Resource 1033 stores BGR channels instead of RGB
        for px in rgba.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
    }
    scale_rgba_to_premul_bgra(rgba, w, h, max_size).ok()
}

/// Decode a PSD or PSB file into a scaled 32-bit premultiplied BGRA bitmap plus metadata.
pub fn render_psd_with_info(bytes: &[u8], max_size: u32) -> Result<PsdRenderOutput> {
    if bytes.len() as u64 > MAX_PSD_BYTES {
        return Err(MickyError::FileTooLarge {
            actual: bytes.len() as u64,
            limit: MAX_PSD_BYTES,
        });
    }

    let mut info = parse_psd_header(bytes)?;
    validate_dimensions(info.width, info.height)?;

    // Fast path: check embedded 8BIM thumbnail first (sub-5ms for huge PSD/PSB files!)
    if let Ok((thumb, has_icc)) = scan_image_resources(bytes) {
        info.has_icc_profile = has_icc;
        if let Some((res_id, jpeg_bytes)) = thumb {
            if let Some(bmp) = try_decode_embedded_thumb(res_id, jpeg_bytes, max_size) {
                return Ok(PsdRenderOutput {
                    bitmap: bmp,
                    info,
                    used_embedded_thumb: true,
                });
            }
        }
    }

    if info.depth != 8 && info.depth != 16 && info.depth != 32 {
        return Err(MickyError::UnsupportedPsdMode(format!(
            "unsupported bit depth {} (supported: 8, 16, 32)",
            info.depth
        )));
    }

    // Standard 8-bit RGB PSD v1: try `psd` crate first (handles layered PSDs without composite too),
    // and fall back to our flattened composite decoder if needed.
    if info.version == 1 && info.depth == 8 && info.color_mode == 3 {
        let psd_crate_res = catch_unwind(AssertUnwindSafe(|| -> Result<(u32, u32, Vec<u8>)> {
            let doc = psd::Psd::from_bytes(bytes)
                .map_err(|e| MickyError::PsdDecode(format!("{e:?}")))?;
            let w = doc.width();
            let h = doc.height();
            validate_dimensions(w, h)?;
            let rgba = doc.rgba();
            Ok((w, h, rgba))
        }));

        if let Ok(Ok((w, h, rgba))) = psd_crate_res {
            let bitmap = scale_rgba_to_premul_bgra(rgba, w, h, max_size)?;
            return Ok(PsdRenderOutput {
                bitmap,
                info,
                used_embedded_thumb: false,
            });
        }
    }

    // Unified flattened composite decoder for:
    // - PSD v1 & PSB v2
    // - 8-bit, 16-bit, 32-bit float
    // - Grayscale (1), RGB (3), CMYK (4)
    match info.color_mode {
        1 | 3 | 4 => {
            let rgba = decode_flattened_composite(bytes, &info)?;
            let bitmap = scale_rgba_to_premul_bgra(rgba, info.width, info.height, max_size)?;
            Ok(PsdRenderOutput {
                bitmap,
                info,
                used_embedded_thumb: false,
            })
        }
        other => Err(MickyError::UnsupportedPsdMode(format!(
            "unsupported PSD/PSB color mode {other}"
        ))),
    }
}

/// Backward-compatible convenience wrapper.
pub fn render_psd(bytes: &[u8], max_size: u32) -> Result<BgraBitmap> {
    Ok(render_psd_with_info(bytes, max_size)?.bitmap)
}

/// Skip Color Mode Data, Image Resources, and Layer & Mask sections, then decode
/// the flattened Image Data section for PSD v1 & PSB v2 across 8/16/32-bit Grayscale/RGB/CMYK.
fn decode_flattened_composite(bytes: &[u8], info: &PsdInfo) -> Result<Vec<u8>> {
    let is_psb = info.version == 2;
    let mut offset: usize = 26;

    // 1. Color Mode Data section (u32 for both PSD and PSB)
    let color_data_len = read_u32_be(bytes, &mut offset)? as usize;
    offset = offset
        .checked_add(color_data_len)
        .ok_or_else(|| MickyError::PsdDecode("overflow in color mode section".to_string()))?;

    // 2. Image Resources section (u32 for both PSD and PSB)
    let resources_len = read_u32_be(bytes, &mut offset)? as usize;
    offset = offset
        .checked_add(resources_len)
        .ok_or_else(|| MickyError::PsdDecode("overflow in image resources section".to_string()))?;

    // 3. Layer and Mask Information section (u32 for PSD, u64 for PSB!)
    let layer_mask_len = if is_psb {
        usize::try_from(read_u64_be(bytes, &mut offset)?)
            .map_err(|_| MickyError::PsdDecode("PSB layer section too large".to_string()))?
    } else {
        read_u32_be(bytes, &mut offset)? as usize
    };
    offset = offset
        .checked_add(layer_mask_len)
        .ok_or_else(|| MickyError::PsdDecode("overflow in layer/mask section".to_string()))?;

    if offset + 2 > bytes.len() {
        return Err(MickyError::PsdDecode(
            "missing flattened composite image data section".to_string(),
        ));
    }

    let compression = u16::from_be_bytes([bytes[offset], bytes[offset + 1]]);
    offset += 2;

    let width = info.width as usize;
    let height = info.height as usize;
    let channels = info.channels as usize;
    let bytes_per_sample = (info.depth / 8) as usize;
    let row_bytes = width
        .checked_mul(bytes_per_sample)
        .ok_or(MickyError::DimensionsTooLarge {
            width: info.width,
            height: info.height,
            max: MAX_IMAGE_DIMENSION,
        })?;
    let pixel_count = width
        .checked_mul(height)
        .ok_or(MickyError::DimensionsTooLarge {
            width: info.width,
            height: info.height,
            max: MAX_IMAGE_DIMENSION,
        })?;
    let plane_bytes = row_bytes
        .checked_mul(height)
        .ok_or(MickyError::DimensionsTooLarge {
            width: info.width,
            height: info.height,
            max: MAX_IMAGE_DIMENSION,
        })?;

    let min_channels = match info.color_mode {
        1 => 1usize,
        3 => 3usize,
        4 => 4usize,
        _ => return Err(MickyError::UnsupportedPsdMode("unsupported mode".to_string())),
    };
    if channels < min_channels {
        return Err(MickyError::PsdDecode(format!(
            "insufficient channels ({channels}) for color mode {}",
            info.color_mode
        )));
    }

    let needed_channels = channels.min(min_channels + 1);
    let mut raw_planes: Vec<Vec<u8>> = Vec::with_capacity(needed_channels);

    match compression {
        0 => {
            for _ in 0..needed_channels {
                let end = offset
                    .checked_add(plane_bytes)
                    .ok_or_else(|| MickyError::PsdDecode("raw plane overflow".to_string()))?;
                if end > bytes.len() {
                    return Err(MickyError::PsdDecode("truncated raw image data".to_string()));
                }
                raw_planes.push(bytes[offset..end].to_vec());
                offset = end;
            }
        }
        1 => {
            // PackBits RLE: PSD uses u16 per row count, PSB uses u32 per row count!
            let total_rows = channels
                .checked_mul(height)
                .ok_or_else(|| MickyError::PsdDecode("RLE row count overflow".to_string()))?;
            let count_entry_size = if is_psb { 4usize } else { 2usize };
            let count_table_bytes = total_rows
                .checked_mul(count_entry_size)
                .ok_or_else(|| MickyError::PsdDecode("RLE table overflow".to_string()))?;
            if offset + count_table_bytes > bytes.len() {
                return Err(MickyError::PsdDecode("truncated RLE row count table".to_string()));
            }
            let counts_start = offset;
            offset += count_table_bytes;

            for ch in 0..needed_channels {
                let mut plane = Vec::with_capacity(plane_bytes);
                for row in 0..height {
                    let idx = (ch * height + row) * count_entry_size;
                    let row_len = if is_psb {
                        u32::from_be_bytes([
                            bytes[counts_start + idx],
                            bytes[counts_start + idx + 1],
                            bytes[counts_start + idx + 2],
                            bytes[counts_start + idx + 3],
                        ]) as usize
                    } else {
                        u16::from_be_bytes([
                            bytes[counts_start + idx],
                            bytes[counts_start + idx + 1],
                        ]) as usize
                    };
                    let end = offset
                        .checked_add(row_len)
                        .ok_or_else(|| MickyError::PsdDecode("RLE row overflow".to_string()))?;
                    if end > bytes.len() {
                        return Err(MickyError::PsdDecode("truncated RLE scanline".to_string()));
                    }
                    decode_packbits(&bytes[offset..end], row_bytes, &mut plane)?;
                    offset = end;
                }
                raw_planes.push(plane);
            }
        }
        other => {
            return Err(MickyError::UnsupportedPsdMode(format!(
                "unsupported PSD/PSB compression mode {other}"
            )));
        }
    }

    // Downconvert each plane to 8-bit u8 samples
    let planes_u8: Vec<Vec<u8>> = raw_planes
        .into_iter()
        .map(|plane| convert_plane_to_u8(&plane, info.depth, pixel_count))
        .collect();

    let mut rgba = vec![0u8; pixel_count * 4];
    match info.color_mode {
        1 => {
            let gray = &planes_u8[0];
            let alpha = planes_u8.get(1);
            for i in 0..pixel_count {
                let g = gray[i];
                let a = alpha.map_or(255, |p| p[i]);
                let base = i * 4;
                rgba[base] = g;
                rgba[base + 1] = g;
                rgba[base + 2] = g;
                rgba[base + 3] = a;
            }
        }
        3 => {
            let r_p = &planes_u8[0];
            let g_p = &planes_u8[1];
            let b_p = &planes_u8[2];
            let alpha = planes_u8.get(3);
            for i in 0..pixel_count {
                let base = i * 4;
                rgba[base] = r_p[i];
                rgba[base + 1] = g_p[i];
                rgba[base + 2] = b_p[i];
                rgba[base + 3] = alpha.map_or(255, |p| p[i]);
            }
        }
        4 => {
            // Photoshop stores CMYK inverted (0 = full ink, 255 = no ink).
            let c_p = &planes_u8[0];
            let m_p = &planes_u8[1];
            let y_p = &planes_u8[2];
            let k_p = &planes_u8[3];
            let alpha = planes_u8.get(4);
            for i in 0..pixel_count {
                let c = c_p[i] as u32;
                let m = m_p[i] as u32;
                let y = y_p[i] as u32;
                let k = k_p[i] as u32;
                let r = ((c * k + 127) / 255) as u8;
                let g = ((m * k + 127) / 255) as u8;
                let b = ((y * k + 127) / 255) as u8;
                let base = i * 4;
                rgba[base] = r;
                rgba[base + 1] = g;
                rgba[base + 2] = b;
                rgba[base + 3] = alpha.map_or(255, |p| p[i]);
            }
        }
        _ => unreachable!(),
    }

    Ok(rgba)
}

fn convert_plane_to_u8(plane: &[u8], depth: u16, pixel_count: usize) -> Vec<u8> {
    match depth {
        8 => plane.to_vec(),
        16 => {
            let mut out = Vec::with_capacity(pixel_count);
            for pair in plane.chunks_exact(2) {
                let v = u16::from_be_bytes([pair[0], pair[1]]);
                out.push(((v as u32 * 255 + 32767) / 65535) as u8);
            }
            out
        }
        32 => {
            let mut out = Vec::with_capacity(pixel_count);
            for quad in plane.chunks_exact(4) {
                let f = f32::from_be_bytes([quad[0], quad[1], quad[2], quad[3]]);
                let clamped = if f.is_finite() { f.clamp(0.0, 1.0) } else { 0.0 };
                // Linear 32-bit HDR to sRGB approximation
                let srgb = clamped.powf(1.0 / 2.2);
                out.push((srgb * 255.0).round() as u8);
            }
            out
        }
        _ => vec![0u8; pixel_count],
    }
}

fn read_u32_be(bytes: &[u8], offset: &mut usize) -> Result<u32> {
    if *offset + 4 > bytes.len() {
        return Err(MickyError::PsdDecode("unexpected EOF in PSD section".to_string()));
    }
    let val = u32::from_be_bytes([
        bytes[*offset],
        bytes[*offset + 1],
        bytes[*offset + 2],
        bytes[*offset + 3],
    ]);
    *offset += 4;
    Ok(val)
}

fn read_u64_be(bytes: &[u8], offset: &mut usize) -> Result<u64> {
    if *offset + 8 > bytes.len() {
        return Err(MickyError::PsdDecode("unexpected EOF in PSB section".to_string()));
    }
    let val = u64::from_be_bytes([
        bytes[*offset],
        bytes[*offset + 1],
        bytes[*offset + 2],
        bytes[*offset + 3],
        bytes[*offset + 4],
        bytes[*offset + 5],
        bytes[*offset + 6],
        bytes[*offset + 7],
    ]);
    *offset += 8;
    Ok(val)
}

fn decode_packbits(src: &[u8], expected_len: usize, dst: &mut Vec<u8>) -> Result<()> {
    let start_len = dst.len();
    let mut i = 0;
    while i < src.len() && (dst.len() - start_len) < expected_len {
        let n = src[i] as i8;
        i += 1;
        if n >= 0 {
            let count = (n as usize) + 1;
            if i + count > src.len() {
                return Err(MickyError::PsdDecode("truncated PackBits literal run".to_string()));
            }
            let take = count.min(expected_len - (dst.len() - start_len));
            dst.extend_from_slice(&src[i..i + take]);
            i += count;
        } else if n != -128 {
            let count = (1 - n as i32) as usize;
            if i >= src.len() {
                return Err(MickyError::PsdDecode("truncated PackBits repeat run".to_string()));
            }
            let val = src[i];
            i += 1;
            let take = count.min(expected_len - (dst.len() - start_len));
            dst.resize(dst.len() + take, val);
        }
    }
    if dst.len() - start_len != expected_len {
        return Err(MickyError::PsdDecode(format!(
            "PackBits scanline decoded {} bytes, expected {}",
            dst.len() - start_len,
            expected_len
        )));
    }
    Ok(())
}
