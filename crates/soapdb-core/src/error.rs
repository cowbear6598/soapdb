use std::path::PathBuf;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A server-side error, such as a syntax error or a missing object.
    /// `line` is relative to the batch that was sent.
    #[error("[{code}] {message}")]
    Server { code: u32, message: String, line: u32 },

    /// The connection itself failed (network, TLS, login); the session is no longer usable.
    #[error("{0}")]
    Connection(String),

    #[error("cancelled")]
    Cancelled,

    /// The UI matches this exact text to ask for the password.
    #[error("PASSWORD_REQUIRED")]
    PasswordRequired,

    #[error("{0}")]
    Invalid(String),

    #[error("secret store: {0}")]
    Secret(String),

    #[error("{path}: {message}")]
    File { path: PathBuf, message: String },

    #[error("{0}")]
    Conflict(String),
}

impl Error {
    pub fn server_code(&self) -> Option<u32> {
        match self {
            Error::Server { code, .. } => Some(*code),
            _ => None,
        }
    }

    /// The session that produced this error can't be used again.
    pub fn is_fatal(&self) -> bool {
        matches!(self, Error::Connection(_))
    }
}

impl From<tiberius::error::Error> for Error {
    fn from(e: tiberius::error::Error) -> Self {
        use tiberius::error::Error as E;
        match e {
            E::Server(t) => Error::Server { code: t.code(), message: t.message().to_string(), line: t.line() },
            E::Io { .. } | E::Tls(_) | E::Routing { .. } | E::Protocol(_) => Error::Connection(describe(&e)),
            other => Error::Invalid(other.to_string()),
        }
    }
}

fn describe(e: &tiberius::error::Error) -> String {
    let text = e.to_string();
    let lower = text.to_lowercase();
    if lower.contains("certificate") {
        return format!("{text}\n(Turn on \"Trust server certificate\" if the server uses a self-signed certificate.)");
    }
    text
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Connection(e.to_string())
    }
}
