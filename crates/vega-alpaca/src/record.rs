//! Recording real payloads (plan unit M1-10): a transport that keeps every
//! response it passes on, the redaction applied to the account, and a scan
//! for anything in a payload that looks like an API key or an account
//! number.
//!
//! The scan is a safety net, not the redaction itself. The recorder also
//! refuses to write a body containing the exact keys it was given.

use std::sync::{Arc, Mutex, PoisonError};

use serde_json::Value;
use url::Url;
use vega_domain::OccSymbol;

use crate::http::{HttpRequest, HttpResponse, Method, Transport, TransportError};

/// One response, as it came back, with the request it answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    /// The request's method, URL and body. Keys travel in headers, so none
    /// of these holds one.
    pub method: Method,
    pub url: Url,
    pub request_body: Option<String>,
    pub status: u16,
    pub body: String,
}

/// The responses a [`RecordingTransport`] has seen, in the order they came.
#[derive(Debug, Clone, Default)]
pub struct Recordings(Arc<Mutex<Vec<Recorded>>>);

impl Recordings {
    /// Every response so far.
    pub fn all(&self) -> Vec<Recorded> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn push(&self, recorded: Recorded) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(recorded);
    }
}

/// A [`Transport`] that passes every request on and keeps each response.
#[derive(Debug)]
pub struct RecordingTransport<T> {
    inner: T,
    recordings: Recordings,
}

impl<T: Transport> RecordingTransport<T> {
    /// The transport, and a handle on what it records.
    pub fn new(inner: T) -> (Self, Recordings) {
        let recordings = Recordings::default();
        let transport = Self {
            inner,
            recordings: recordings.clone(),
        };
        (transport, recordings)
    }
}

impl<T: Transport> Transport for RecordingTransport<T> {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, TransportError> {
        let (method, url, request_body) =
            (request.method, request.url.clone(), request.body.clone());
        let response = self.inner.send(request).await?;
        self.recordings.push(Recorded {
            method,
            url,
            request_body,
            status: response.status,
            body: response.body.clone(),
        });
        Ok(response)
    }
}

/// What a redacted account identifier is replaced with.
pub const REDACTED: &str = "REDACTED";
/// What a redacted account id (a UUID) is replaced with.
pub const ZERO_ID: &str = "00000000-0000-0000-0000-000000000000";

/// The account's members that identify it, and their replacements.
const ACCOUNT_IDENTIFIERS: &[(&str, &str)] = &[("id", ZERO_ID), ("account_number", REDACTED)];

/// Members whose values must be redacted wherever they appear.
const IDENTIFYING_MEMBERS: &[&str] = &["account_number", "account_id"];

/// `GET /v2/account`'s body with its identifiers replaced, pretty-printed.
/// Every other member is kept as sent.
pub fn redact_account(body: &str) -> Result<String, serde_json::Error> {
    let mut value: Value = serde_json::from_str(body)?;
    if let Value::Object(map) = &mut value {
        for (name, replacement) in ACCOUNT_IDENTIFIERS {
            if let Some(member) = map.get_mut(*name) {
                *member = Value::String((*replacement).to_string());
            }
        }
    }
    let mut text = serde_json::to_string_pretty(&value)?;
    text.push('\n');
    Ok(text)
}

/// What a finding looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Suspect {
    /// `PK…`, `AK…` or `CK…` followed by upper-case letters and digits.
    KeyId,
    /// A long run of mixed-case letters and digits, like a secret key.
    SecretKey,
    /// `PA…` followed by letters and digits, or a string of 8 to 12 digits.
    AccountNumber,
    /// An identifying member, such as `account_number`, left unredacted.
    Unredacted,
}

/// Something in a payload that looks like a secret. It names where, never
/// the value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// A JSON pointer to the member.
    pub pointer: String,
    pub suspect: Suspect,
}

/// Every member of the JSON `text` that looks like a key or an account
/// number. Page tokens are skipped: they are opaque and say nothing about
/// the account.
pub fn scan(text: &str) -> Result<Vec<Finding>, serde_json::Error> {
    let value: Value = serde_json::from_str(text)?;
    let mut findings = Vec::new();
    walk(&value, String::new(), &mut findings);
    Ok(findings)
}

fn walk(value: &Value, pointer: String, findings: &mut Vec<Finding>) {
    match value {
        Value::Object(map) => {
            for (name, member) in map {
                let at = format!("{pointer}/{}", escape(name));
                if name == "next_page_token" {
                    continue;
                }
                if let Some(suspect) = string_suspect(name) {
                    findings.push(Finding {
                        pointer: at.clone(),
                        suspect,
                    });
                }
                if IDENTIFYING_MEMBERS.contains(&name.as_str()) && !redacted(member) {
                    findings.push(Finding {
                        pointer: at.clone(),
                        suspect: Suspect::Unredacted,
                    });
                }
                walk(member, at, findings);
            }
        }
        Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                walk(item, format!("{pointer}/{i}"), findings);
            }
        }
        Value::String(text) => {
            if let Some(suspect) = string_suspect(text) {
                findings.push(Finding { pointer, suspect });
            }
        }
        _ => {}
    }
}

fn redacted(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty() || text == REDACTED || text == ZERO_ID,
        _ => false,
    }
}

/// JSON pointer escaping of one member name.
fn escape(name: &str) -> String {
    name.replace('~', "~0").replace('/', "~1")
}

/// What a string looks like, if it looks like a secret: the whole string,
/// or any run of letters and digits within it.
fn string_suspect(text: &str) -> Option<Suspect> {
    let all_digits = (8..=12).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit());
    if all_digits {
        return Some(Suspect::AccountNumber);
    }
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .find_map(token_suspect)
}

fn token_suspect(token: &str) -> Option<Suspect> {
    let bytes = token.as_bytes();
    let upper_or_digit = bytes
        .iter()
        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    let has_digit = bytes.iter().any(u8::is_ascii_digit);
    let has_lower = bytes.iter().any(u8::is_ascii_lowercase);
    let has_upper = bytes.iter().any(u8::is_ascii_uppercase);
    // An option symbol is upper case and digits too; it is market data.
    let option_symbol = || OccSymbol::parse(token).is_ok();

    let key_prefix = ["PK", "AK", "CK"].iter().any(|p| token.starts_with(p));
    if key_prefix
        && (16..=40).contains(&bytes.len())
        && upper_or_digit
        && has_digit
        && !option_symbol()
    {
        return Some(Suspect::KeyId);
    }
    if token.starts_with("PA")
        && (10..=14).contains(&bytes.len())
        && upper_or_digit
        && has_digit
        && !option_symbol()
    {
        return Some(Suspect::AccountNumber);
    }
    if bytes.len() >= 32 && has_lower && has_upper && has_digit {
        return Some(Suspect::SecretKey);
    }
    None
}
