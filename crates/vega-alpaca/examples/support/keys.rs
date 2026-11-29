//! Shared by the probe examples: where the repository is, and the paper
//! keys. Nothing read here is ever printed.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

use vega_alpaca::Credentials;

const KEY_ID: &str = "APCA_API_KEY_ID";
const SECRET_KEY: &str = "APCA_API_SECRET_KEY";

pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The paper keys: from the environment, or else from `.env`. Only the two
/// key lines of `.env` are looked at, and neither is ever printed.
pub fn credentials() -> Result<Credentials, String> {
    if let (Ok(key_id), Ok(secret)) = (std::env::var(KEY_ID), std::env::var(SECRET_KEY)) {
        return Ok(Credentials::new(key_id, secret));
    }
    let path = repo_root().join(".env");
    let text = std::fs::read_to_string(&path)
        .map_err(|_| format!("set {KEY_ID} and {SECRET_KEY}, or put them in .env"))?;
    let (mut key_id, mut secret) = (None, None);
    for line in text.lines() {
        let line = line.trim();
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let slot = match name.trim() {
            KEY_ID => &mut key_id,
            SECRET_KEY => &mut secret,
            _ => continue,
        };
        let value = value.trim();
        let value = ['"', '\'']
            .iter()
            .find_map(|q| value.strip_prefix(*q)?.strip_suffix(*q))
            .unwrap_or(value);
        *slot = Some(value.to_string());
    }
    match (key_id, secret) {
        (Some(key_id), Some(secret)) => Ok(Credentials::new(key_id, secret)),
        _ => Err(format!(".env does not set both {KEY_ID} and {SECRET_KEY}")),
    }
}
