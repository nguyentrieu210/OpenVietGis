//! Error classes mirroring the Python worker's retry policy.
//!
//! The Python loop retried `(OSError, ValueError, RuntimeError, KeyError, TypeError)` and
//! let everything else (notably `sqlite3.Error`) end the process for the supervisor to
//! restart. `Fatal` is that second group. Messages are for tests only; the loops log the
//! class name alone so URLs, tokens, response bodies and payloads never reach the log.

#[derive(Debug)]
pub enum Fault {
    Os(String),
    Value(String),
    Runtime(String),
    Key(String),
    Type(String),
    Fatal(String),
}

pub type R<T> = Result<T, Fault>;

impl Fault {
    pub fn retryable(&self) -> bool {
        !matches!(self, Fault::Fatal(_))
    }

    pub fn class(&self) -> &'static str {
        match self {
            Fault::Os(_) => "OSError",
            Fault::Value(_) => "ValueError",
            Fault::Runtime(_) => "RuntimeError",
            Fault::Key(_) => "KeyError",
            Fault::Type(_) => "TypeError",
            Fault::Fatal(_) => "Fatal",
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Fault::Os(m)
            | Fault::Value(m)
            | Fault::Runtime(m)
            | Fault::Key(m)
            | Fault::Type(m)
            | Fault::Fatal(m) => m,
        }
    }
}

pub fn value(message: &str) -> Fault {
    Fault::Value(message.to_owned())
}

pub fn runtime(message: &str) -> Fault {
    Fault::Runtime(message.to_owned())
}

pub fn os(message: &str) -> Fault {
    Fault::Os(message.to_owned())
}

impl From<rusqlite::Error> for Fault {
    fn from(error: rusqlite::Error) -> Fault {
        Fault::Fatal(format!("sqlite: {error}"))
    }
}
