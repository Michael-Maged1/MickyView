//! Single source of truth for all MickyView constants (CLSIDs, names, paths, limits).

pub const APP_NAME: &str = "MickyView";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// GitHub repository & Releases API for automatic updates.
pub const GITHUB_REPO: &str = "Michael-Maged1/MickyView";
pub const GITHUB_RELEASES_API: &str =
    "https://api.github.com/repos/Michael-Maged1/MickyView/releases/latest";
pub const GITHUB_RELEASES_URL: &str =
    "https://github.com/Michael-Maged1/MickyView/releases/latest";

/// Unique CLSID for MickyView Thumbnail Provider (`IThumbnailProvider`).
pub const CLSID_STR: &str = "{D9FB20E3-7632-4FAF-A3E8-E945CAD9E929}";
pub const CLSID_DATA1: u32 = 0xD9FB_20E3;
pub const CLSID_DATA2: u16 = 0x7632;
pub const CLSID_DATA3: u16 = 0x4FAF;
pub const CLSID_DATA4: [u8; 8] = [0xA3, 0xE8, 0xE9, 0x45, 0xCA, 0xD9, 0xE9, 0x29];

/// Unique CLSID for MickyView Preview Pane Handler (`IPreviewHandler`).
pub const PREVIEW_CLSID_STR: &str = "{4A8C7E21-5B93-4D62-9F14-8C3A1E7B2D50}";
pub const PREVIEW_CLSID_DATA1: u32 = 0x4A8C_7E21;
pub const PREVIEW_CLSID_DATA2: u16 = 0x5B93;
pub const PREVIEW_CLSID_DATA3: u16 = 0x4D62;
pub const PREVIEW_CLSID_DATA4: [u8; 8] = [0x9F, 0x14, 0x8C, 0x3A, 0x1E, 0x7B, 0x2D, 0x50];

/// Unique CLSID for MickyView Hover InfoTip Handler (`IQueryInfo`).
pub const INFOTIP_CLSID_STR: &str = "{7E1B4C92-3A68-4E15-B2D9-6F4A8C1E3B74}";
pub const INFOTIP_CLSID_DATA1: u32 = 0x7E1B_4C92;
pub const INFOTIP_CLSID_DATA2: u16 = 0x3A68;
pub const INFOTIP_CLSID_DATA3: u16 = 0x4E15;
pub const INFOTIP_CLSID_DATA4: [u8; 8] = [0xB2, 0xD9, 0x6F, 0x4A, 0x8C, 0x1E, 0x3B, 0x74];

/// Standard Windows ShellEx handler IIDs.
pub const THUMBNAIL_PROVIDER_IID_STR: &str = "{e357fccd-a995-4576-b01f-234630154e96}";
pub const PREVIEW_HANDLER_IID_STR: &str = "{8895b1c6-b41f-4c1c-a562-0d564250836f}";
pub const QUERY_INFO_IID_STR: &str = "{00021500-0000-0000-C000-000000000046}";

/// Supported file extensions.
pub const EXT_PSD: &str = ".psd";
pub const EXT_PSB: &str = ".psb";
pub const EXT_PDF: &str = ".pdf";
pub const EXT_AI: &str = ".ai";
pub const ALL_EXTENSIONS: &[&str] = &[EXT_PSD, EXT_PSB, EXT_PDF, EXT_AI];

/// Magic headers.
pub const PSD_MAGIC: &[u8; 4] = b"8BPS";
pub const PDF_MAGIC: &[u8; 4] = b"%PDF";

/// Directory & file names.
pub const INSTALL_DIR_NAME: &str = "MickyView";
pub const APPDATA_DIR_NAME: &str = "MickyView";
pub const BACKUP_FILE_NAME: &str = "backup.json";
pub const DLL_FILE_NAME: &str = "MickyView.dll";
#[cfg(target_os = "macos")]
pub const PDFIUM_FILE_NAME: &str = "libpdfium.dylib";
#[cfg(not(target_os = "macos"))]
pub const PDFIUM_FILE_NAME: &str = "pdfium.dll";
pub const THREADING_MODEL: &str = "Apartment";

/// Hard safety limits.
pub const MAX_PSD_BYTES: u64 = 512 * 1024 * 1024; // 512 MB (PSD / PSB)
pub const MAX_PDF_BYTES: u64 = 200 * 1024 * 1024; // 200 MB (PDF / AI)
pub const MAX_IMAGE_DIMENSION: u32 = 30_000; // 30000 x 30000 px
pub const DEFAULT_RENDER_TIMEOUT_MS: u64 = 15_000; // 15 seconds
