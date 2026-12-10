use std::io;

/// The screen could not be reached or did not behave; callers retry later.
#[derive(Debug, thiserror::Error)]
pub enum DeviceError {
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Permission(String),
    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: io::Error,
    },
    #[error("{0}")]
    Protocol(String),
    #[error("not connected")]
    NotConnected,
}

impl DeviceError {
    pub(crate) fn io(context: impl Into<String>, source: io::Error) -> Self {
        DeviceError::Io {
            context: context.into(),
            source,
        }
    }
}
