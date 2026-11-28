use crate::constants::{PDF_MAGIC, PSD_MAGIC};

/// Detected file type based on magic bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Psd,
    Pdf,
}

/// Detect file kind strictly from stream magic bytes.
///
/// - PSD starts with `"8BPS"` at byte 0.
/// - PDF contains `"%PDF"` within the first 1024 bytes (per PDF spec).
pub fn detect_kind(bytes: &[u8]) -> Option<FileKind> {
    if bytes.len() >= 4 && &bytes[..4] == PSD_MAGIC {
        return Some(FileKind::Psd);
    }

    let search_len = bytes.len().min(1024);
    if search_len >= 4 {
        let head = &bytes[..search_len];
        if head.windows(4).any(|w| w == PDF_MAGIC) {
            return Some(FileKind::Pdf);
        }
    }

    None
}
