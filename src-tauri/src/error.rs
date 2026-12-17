use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("aborted")]
    Aborted,

    #[error("Sign-in window closed by user")]
    AuthWindowClosed,

    #[error("{0}")]
    AccessDenied(String),

    #[error("Invalid URL: {0}")]
    InvalidUrl(#[from] url::ParseError),

    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),

    #[error("XML parse error: {0}")]
    Xml(#[from] quick_xml::Error),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("{0}")]
    Process(String),

    #[error("{0}")]
    Extraction(String),

    #[error("Tauri error: {0}")]
    Tauri(String),
}

impl From<AppError> for String {
    fn from(err: AppError) -> Self {
        err.to_string()
    }
}
