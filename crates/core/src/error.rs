use thiserror::Error;

#[derive(Debug, Error)]
pub enum MickyError {
    #[error("unsupported or unrecognized file format")]
    UnsupportedFormat,

    #[error("file too large: {actual} bytes exceeds limit of {limit} bytes")]
    FileTooLarge { actual: u64, limit: u64 },

    #[error("image dimensions {width}x{height} exceed maximum allowed {max}x{max}")]
    DimensionsTooLarge { width: u32, height: u32, max: u32 },

    #[error("invalid target thumbnail size: {0}")]
    InvalidTargetSize(u32),

    #[error("unsupported PSD format: {0}")]
    UnsupportedPsdMode(String),

    #[error("PSD decode error: {0}")]
    PsdDecode(String),

    #[error("PDF decode/render error: {0}")]
    PdfRender(String),

    #[error("pdfium.dll not found in {0}")]
    PdfiumNotFound(String),

    #[error("render timed out after {0} ms")]
    Timeout(u64),

    #[error("internal panic captured: {0}")]
    Panic(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("image encoding error: {0}")]
    ImageEncode(String),

    #[error("registry error: {0}")]
    Registry(String),
}

pub type Result<T> = std::result::Result<T, MickyError>;
