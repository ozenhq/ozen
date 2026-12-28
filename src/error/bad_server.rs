//! The speech server URL errors, and the redaction of the URL they show.
use std::fmt;

/// Marks the user info as `***@` and the `?` or `#` part as `***`. The user info ends at the last `@`. A `?` or `#`
/// before that `@` can be part of a password or start the query, so then only the scheme is shown.
pub(crate) fn redact(url: &str) -> String {
    let scheme = match url.find("://") {
        Some(i) if !url[..i].contains([':', '@', '?', '#']) => &url[..i + 3],
        _ => "",
    };
    let (user, rest) = match url.rfind('@') {
        Some(at) if url[..at].contains(['?', '#']) => return format!("{scheme}***"),
        Some(at) => ("***@", &url[at + 1..]),
        None => ("", &url[scheme.len()..]),
    };
    match rest.find(['?', '#']) {
        Some(i) => format!("{scheme}{user}{}***", &rest[..=i]),
        None => format!("{scheme}{user}{rest}"),
    }
}

/// Why a speech server the user set can't be used.
#[derive(Debug, PartialEq)]
pub enum BadServer {
    Space(String),
    NotUrl(String, url::ParseError),
    Scheme(String),
    UserInfo,
    Query,
    ModelName,
    NameWithoutUrl,
    NoneSaved,
    SavedShape,
    KeyOverHttp,
}

impl fmt::Display for BadServer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Space(url) => write!(f, "the server URL {url} has a space in it"),
            Self::NotUrl(url, e) => write!(f, "{url} is not a URL: {e}"),
            Self::Scheme(url) => write!(f, "{url} must start with http:// or https://"),
            Self::UserInfo => f.write_str(
                "the server URL must not hold a user name or password; the key goes in OZEN_STT_KEY",
            ),
            Self::Query => f.write_str("the server URL must not hold a `?` or `#` part"),
            Self::ModelName => f.write_str("the model name must be one word"),
            Self::NameWithoutUrl => f.write_str("a model name goes with a server URL"),
            Self::NoneSaved => f.write_str("no server saved: run ozen model <url> [name] first"),
            Self::SavedShape => f.write_str("the saved server must be `<url> [name]`"),
            Self::KeyOverHttp => f.write_str(
                "OZEN_STT_KEY is not sent over plain http:// to another machine; use https://",
            ),
        }
    }
}

impl std::error::Error for BadServer {}

impl From<BadServer> for String {
    fn from(e: BadServer) -> String {
        e.to_string()
    }
}
