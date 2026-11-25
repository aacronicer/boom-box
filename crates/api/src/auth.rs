// SPDX-License-Identifier: Apache-2.0
//! Tokens, one-time pairing codes and the desktop window's local token.
//!
//! Only SHA-256 hashes of secrets are kept: client tokens are stored hashed in
//! the database, pairing codes are kept hashed in memory.

use std::collections::VecDeque;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use boombox_core::Store;
use sha2::{Digest, Sha256};

/// How long a pairing code stays valid.
pub(crate) const PAIRING_TTL: Duration = Duration::from_secs(5 * 60);
/// Outstanding pairing codes kept at most; creating more evicts the oldest.
const MAX_PENDING_CODES: usize = 16;
/// Random bytes in a pairing code.
const CODE_BYTES: usize = 16;
/// Random bytes in a long-lived client token.
const TOKEN_BYTES: usize = 32;
/// Longest client name kept, in characters.
const MAX_NAME_CHARS: usize = 64;
/// File name of the desktop window's token inside the data directory.
pub(crate) const LOCAL_TOKEN_FILE: &str = "local-token";
/// Client name stored for the local token.
pub(crate) const LOCAL_CLIENT_NAME: &str = "This computer";

/// `n` random bytes, base64url without padding.
pub(crate) fn random_secret(n: usize) -> Result<String> {
    let mut buf = vec![0u8; n];
    getrandom::fill(&mut buf).map_err(|e| anyhow!("system random number generator failed: {e}"))?;
    Ok(URL_SAFE_NO_PAD.encode(&buf))
}

/// A fresh long-lived client token.
pub(crate) fn new_token() -> Result<String> {
    random_secret(TOKEN_BYTES)
}

/// Lowercase hex SHA-256 of a secret, the form stored in the database.
pub fn hash_secret(secret: &str) -> String {
    use std::fmt::Write as _;
    let digest = Sha256::digest(secret.as_bytes());
    let mut hex = String::with_capacity(64);
    for b in digest.iter() {
        let _ = write!(hex, "{b:02x}");
    }
    hex
}

/// Invisible formatting characters: zero-width marks, bidi embeddings,
/// overrides and isolates (which can make a name display as something else),
/// the word joiner family, the BOM and the soft hyphen.
fn is_invisible_format(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{061C}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

/// Trims, strips control and invisible formatting characters and clamps a
/// client-supplied device name.
pub(crate) fn sanitize_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|&c| !c.is_control() && !is_invisible_format(c))
        .collect();
    let mut out = String::new();
    for word in cleaned.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    let out: String = out.chars().take(MAX_NAME_CHARS).collect();
    let out = out.trim_end().to_owned();
    if out.is_empty() { "Phone".to_owned() } else { out }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(crate) enum RedeemError {
    #[error("unknown or already used pairing code")]
    Unknown,
    #[error("pairing code expired")]
    Expired,
}

struct PendingCode {
    hash: String,
    /// Hash of the 6-digit code typed instead of scanning; `None` once
    /// cancelled after too many wrong guesses.
    pin_hash: Option<String>,
    expires: Instant,
}

/// Wrong 6-digit codes before every outstanding one is cancelled: 10 guesses
/// at a 1-in-a-million code, and then nothing left to guess.
const MAX_PIN_FAILURES: u32 = 10;

/// A new pairing code: the long one in the QR link and the short one to type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NewCode {
    pub(crate) code: String,
    pub(crate) pin: String,
}

/// A random 6-digit code, e.g. `"048213"`.
pub(crate) fn random_pin() -> Result<String> {
    let mut bytes = [0u8; 4];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("random: {e}"))?;
    Ok(format!("{:06}", u32::from_le_bytes(bytes) % 1_000_000))
}

/// Outstanding one-time pairing codes, hashed, oldest first.
pub(crate) struct PairingCodes {
    ttl: Duration,
    pending: VecDeque<PendingCode>,
    pin_failures: u32,
}

impl PairingCodes {
    pub(crate) fn new(ttl: Duration) -> Self {
        Self { ttl, pending: VecDeque::new(), pin_failures: 0 }
    }

    pub(crate) fn ttl(&self) -> Duration {
        self.ttl
    }

    pub(crate) fn set_ttl(&mut self, ttl: Duration) {
        self.ttl = ttl;
    }

    fn prune(&mut self, now: Instant) {
        self.pending.retain(|p| p.expires > now);
    }

    /// Creates a code (and its 6-digit twin) and remembers their hashes.
    pub(crate) fn create(&mut self) -> Result<NewCode> {
        let now = Instant::now();
        self.prune(now);
        while self.pending.len() >= MAX_PENDING_CODES {
            self.pending.pop_front();
        }
        let code = random_secret(CODE_BYTES)?;
        // Unique among the outstanding ones, so a pin always means one code.
        let pin = loop {
            let pin = random_pin()?;
            let hash = hash_secret(&pin);
            if !self.pending.iter().any(|p| p.pin_hash.as_deref() == Some(hash.as_str())) {
                break pin;
            }
        };
        self.pending.push_back(PendingCode {
            hash: hash_secret(&code),
            pin_hash: Some(hash_secret(&pin)),
            expires: now + self.ttl,
        });
        Ok(NewCode { code, pin })
    }

    /// Consumes a code by its 6-digit twin. Too many wrong guesses cancel
    /// every outstanding 6-digit code (the QR links keep working).
    pub(crate) fn redeem_pin(&mut self, pin: &str) -> Result<(), RedeemError> {
        let now = Instant::now();
        let hash = hash_secret(pin.trim());
        let pos = self.pending.iter().position(|p| p.pin_hash.as_deref() == Some(hash.as_str()));
        let result = match pos.and_then(|i| self.pending.remove(i)) {
            Some(p) if p.expires > now => Ok(()),
            Some(_) => Err(RedeemError::Expired),
            None => {
                self.pin_failures += 1;
                if self.pin_failures >= MAX_PIN_FAILURES {
                    for p in &mut self.pending {
                        p.pin_hash = None;
                    }
                    self.pin_failures = 0;
                }
                Err(RedeemError::Unknown)
            }
        };
        self.prune(now);
        result
    }

    /// Consumes a code. Each code works once; expired codes are refused.
    pub(crate) fn redeem(&mut self, code: &str) -> Result<(), RedeemError> {
        let now = Instant::now();
        let hash = hash_secret(code);
        let pos = self.pending.iter().position(|p| p.hash == hash);
        let result = match pos.and_then(|i| self.pending.remove(i)) {
            Some(p) if p.expires > now => Ok(()),
            Some(_) => Err(RedeemError::Expired),
            None => Err(RedeemError::Unknown),
        };
        self.prune(now);
        result
    }
}

/// Returns the token in `data_dir/local-token` if it belongs to a known
/// client, otherwise creates and registers a new one and writes it there
/// (mode 0600 on Unix).
pub(crate) fn ensure_local_token(store: &Store, data_dir: &Path) -> Result<String> {
    let path = data_dir.join(LOCAL_TOKEN_FILE);
    match fs::read_to_string(&path) {
        Ok(existing) => {
            let token = existing.trim();
            if !token.is_empty()
                && store
                    .client_by_token_hash(&hash_secret(token))
                    .context("looking up the local token")?
                    .is_some()
            {
                restrict_permissions(&path)?;
                return Ok(token.to_owned());
            }
            tracing::info!(path = %path.display(), "local token is unknown; creating a new one");
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    }

    fs::create_dir_all(data_dir)
        .with_context(|| format!("creating data directory {}", data_dir.display()))?;
    let token = new_token()?;
    write_secret_file(&path, &token)?;
    store
        .add_client(&hash_secret(&token), LOCAL_CLIENT_NAME)
        .context("registering the local token")?;
    Ok(token)
}

/// Writes `contents` to `path` atomically, readable only by the owner.
fn write_secret_file(path: &Path, contents: &str) -> Result<()> {
    let tmp = path.with_extension("tmp");
    let _ = fs::remove_file(&tmp);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp).with_context(|| format!("creating {}", tmp.display()))?;
    file.write_all(contents.as_bytes())
        .and_then(|()| file.write_all(b"\n"))
        .and_then(|()| file.sync_all())
        .with_context(|| format!("writing {}", tmp.display()))?;
    drop(file);
    fs::rename(&tmp, path).with_context(|| format!("replacing {}", path.display()))?;
    restrict_permissions(path)
}

#[cfg(unix)]
fn restrict_permissions(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = fs::metadata(path)?.permissions().mode() & 0o777;
    if mode != 0o600 {
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .with_context(|| format!("restricting permissions of {}", path.display()))?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn restrict_permissions(_path: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_is_hex_sha256() {
        assert_eq!(
            hash_secret("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn secrets_are_base64url() {
        let code = random_secret(CODE_BYTES).unwrap();
        assert_eq!(code.len(), 22);
        assert!(code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
        assert_eq!(new_token().unwrap().len(), 43);
    }

    #[test]
    fn names_are_sanitized() {
        assert_eq!(sanitize_name("  Pixel\u{0}  8\n"), "Pixel 8");
        assert_eq!(sanitize_name("\u{7}\u{1b}"), "Phone");
        assert_eq!(sanitize_name("Evil\u{202E}enohP\u{200B}"), "EvilenohP");
        assert_eq!(sanitize_name("\u{2066}\u{FEFF}"), "Phone");
        assert_eq!(sanitize_name(&"x".repeat(500)).chars().count(), MAX_NAME_CHARS);
    }

    #[test]
    fn codes_are_single_use_and_capped() {
        let mut codes = PairingCodes::new(PAIRING_TTL);
        let first = codes.create().unwrap().code;
        let second = codes.create().unwrap().code;
        assert_eq!(codes.redeem(&second), Ok(()));
        assert_eq!(codes.redeem(&second), Err(RedeemError::Unknown));
        for _ in 0..MAX_PENDING_CODES {
            codes.create().unwrap();
        }
        assert_eq!(codes.pending.len(), MAX_PENDING_CODES);
        assert_eq!(codes.redeem(&first), Err(RedeemError::Unknown), "oldest is evicted");
    }

    #[test]
    fn expired_codes_fail() {
        let mut codes = PairingCodes::new(Duration::ZERO);
        let code = codes.create().unwrap();
        assert!(codes.redeem(&code.code).is_err());
        assert!(codes.redeem_pin(&code.pin).is_err());
    }

    #[test]
    fn pins_are_six_digits_single_use_and_tied_to_their_code() {
        let mut codes = PairingCodes::new(PAIRING_TTL);
        let a = codes.create().unwrap();
        assert!(a.pin.len() == 6 && a.pin.chars().all(|c| c.is_ascii_digit()), "{}", a.pin);
        assert_eq!(codes.redeem_pin(&format!(" {} ", a.pin)), Ok(()));
        assert_eq!(codes.redeem_pin(&a.pin), Err(RedeemError::Unknown));
        assert_eq!(codes.redeem(&a.code), Err(RedeemError::Unknown), "the QR link went with it");
    }

    #[test]
    fn guessing_pins_cancels_them_but_not_the_qr_links() {
        let mut codes = PairingCodes::new(PAIRING_TTL);
        let a = codes.create().unwrap();
        let wrong = if a.pin == "000000" { "000001" } else { "000000" };
        for _ in 0..MAX_PIN_FAILURES {
            assert_eq!(codes.redeem_pin(wrong), Err(RedeemError::Unknown));
        }
        assert_eq!(codes.redeem_pin(&a.pin), Err(RedeemError::Unknown), "pins are cancelled");
        assert_eq!(codes.redeem(&a.code), Ok(()), "the QR link still works");
    }
}
