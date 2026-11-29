/// Why a storage call failed. Messages never contain signed URLs or secrets.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StorageError {
    /// The object does not exist.
    #[error("object not found")]
    NotFound,
    /// The multipart upload does not exist (never created, completed or aborted).
    #[error("multipart upload not found")]
    NoSuchUpload,
    /// The store could not be reached, timed out or failed on its side: worth retrying.
    #[error("storage unavailable: {0}")]
    Unavailable(String),
    /// The store refused the request (for example a missing or too small part): not retryable.
    #[error("storage rejected the request: {0}")]
    Rejected(String),
}

impl StorageError {
    /// True for failures that may succeed when tried again later.
    pub fn is_transient(&self) -> bool {
        matches!(self, StorageError::Unavailable(_))
    }
}
