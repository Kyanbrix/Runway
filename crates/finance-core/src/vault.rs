//! Encryption for the copy of the data kept in the cloud for sync.
//!
//! The cloud only ever stores ciphertext. Each device turns the passphrase
//! into a key with Argon2id and the salt stored next to the data, and keeps
//! only that key, never the passphrase. Data is sealed with
//! XChaCha20-Poly1305: a sealed value is `nonce || ciphertext`, and any
//! change to it, or the wrong key, makes [`open`] fail.
//!
//! Random salts and nonces come from the caller, so this module needs no
//! random source and stays testable.

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};

pub const KEY_LEN: usize = 32;
pub const SALT_LEN: usize = 16;
pub const NONCE_LEN: usize = 24;
pub const MIN_PASSPHRASE: usize = 8;

pub type Key = [u8; KEY_LEN];

/// Ties every sealed value to this format, so data sealed for another
/// purpose can't be passed off as Runway data.
const ASSOCIATED: &[u8] = b"runway-sync-v1";

/// Sealed next to the data so a wrong passphrase is caught before anything
/// is read or written.
pub const VERIFIER: &[u8] = b"runway passphrase check";

/// The passphrase is too short to protect the data.
pub fn check_passphrase(passphrase: &str) -> Result<(), String> {
    if passphrase.chars().count() < MIN_PASSPHRASE {
        return Err(format!("Use a passphrase of at least {MIN_PASSPHRASE} characters."));
    }
    Ok(())
}

/// Turns a passphrase into a key. Deliberately slow (Argon2id, 19 MiB, 2
/// passes) so guessing passphrases against a stolen copy is expensive.
pub fn derive_key(passphrase: &str, salt: &[u8]) -> Result<Key, String> {
    let params = Params::new(19 * 1024, 2, 1, Some(KEY_LEN)).map_err(|e| e.to_string())?;
    let mut key = [0u8; KEY_LEN];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(passphrase.as_bytes(), salt, &mut key)
        .map_err(|e| e.to_string())?;
    Ok(key)
}

/// Encrypts `plaintext`. `nonce` must be fresh random bytes for every call.
pub fn seal(key: &Key, nonce: &[u8; NONCE_LEN], plaintext: &[u8]) -> Vec<u8> {
    let cipher = XChaCha20Poly1305::new(key.into());
    let ciphertext = cipher
        .encrypt(XNonce::from_slice(nonce), Payload { msg: plaintext, aad: ASSOCIATED })
        .expect("encrypting in memory doesn't fail");
    let mut out = Vec::with_capacity(NONCE_LEN + ciphertext.len());
    out.extend_from_slice(nonce);
    out.extend_from_slice(&ciphertext);
    out
}

/// Decrypts a value from [`seal`]. `None` for the wrong key or altered data.
pub fn open(key: &Key, sealed: &[u8]) -> Option<Vec<u8>> {
    if sealed.len() < NONCE_LEN {
        return None;
    }
    let (nonce, ciphertext) = sealed.split_at(NONCE_LEN);
    XChaCha20Poly1305::new(key.into())
        .decrypt(XNonce::from_slice(nonce), Payload { msg: ciphertext, aad: ASSOCIATED })
        .ok()
}

/// The passphrase that made `key` is the one that sealed `verifier`.
pub fn key_matches(key: &Key, verifier: &[u8]) -> bool {
    open(key, verifier).as_deref() == Some(VERIFIER)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SALT: [u8; SALT_LEN] = [7; SALT_LEN];

    #[test]
    fn round_trip_and_wrong_passphrase() {
        let key = derive_key("correct horse battery", &SALT).unwrap();
        assert_eq!(key, derive_key("correct horse battery", &SALT).unwrap(), "same passphrase, same key");
        let sealed = seal(&key, &[1; NONCE_LEN], br#"{"salary":1}"#);
        assert!(!sealed.windows(6).any(|w| w == b"salary"), "nothing readable is stored");
        assert_eq!(open(&key, &sealed).as_deref(), Some(&br#"{"salary":1}"#[..]));

        let wrong = derive_key("correct horse battery!", &SALT).unwrap();
        assert_eq!(open(&wrong, &sealed), None);
        let other_salt = derive_key("correct horse battery", &[8; SALT_LEN]).unwrap();
        assert_ne!(key, other_salt);

        let verifier = seal(&key, &[2; NONCE_LEN], VERIFIER);
        assert!(key_matches(&key, &verifier));
        assert!(!key_matches(&wrong, &verifier));
    }

    #[test]
    fn altered_or_short_data_is_rejected() {
        let key = derive_key("correct horse battery", &SALT).unwrap();
        let mut sealed = seal(&key, &[3; NONCE_LEN], b"hello");
        let last = sealed.len() - 1;
        sealed[last] ^= 1;
        assert_eq!(open(&key, &sealed), None);
        assert_eq!(open(&key, &[0; 10]), None);
    }

    #[test]
    fn short_passphrases_are_refused() {
        assert!(check_passphrase("1234567").is_err());
        assert!(check_passphrase("12345678").is_ok());
    }
}
