use serde::Serialize;
use std::fmt;

/// 统一错误类型。`code` 供前端做 i18n 映射，`message` 为给人看的细节（英文，可进日志）。
#[derive(Debug, Clone, Serialize)]
pub struct AppError {
    pub code: String,
    pub message: String,
}

pub type Result<T> = std::result::Result<T, AppError>;

impl AppError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self { code: code.to_string(), message: message.into() }
    }
    pub fn cancelled() -> Self {
        Self::new("cancelled", "operation cancelled")
    }
    pub fn is_cancelled(&self) -> bool {
        self.code == "cancelled"
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {}", self.code, self.message)
    }
}

impl std::error::Error for AppError {}

macro_rules! impl_from {
    ($t:ty, $code:expr) => {
        impl From<$t> for AppError {
            fn from(e: $t) -> Self {
                AppError::new($code, e.to_string())
            }
        }
    };
}

impl_from!(std::io::Error, "io");
impl_from!(reqwest::Error, "network");
impl_from!(serde_json::Error, "json");
impl_from!(zip::result::ZipError, "zip");
impl_from!(rusqlite::Error, "sqlite");
impl_from!(url::ParseError, "url");
