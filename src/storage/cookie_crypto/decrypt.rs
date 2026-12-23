//! Cross-platform decryption for Chromium `v10` / `v11` cookies (skips `v20` App-Bound Encryption).

use aes::Aes128;
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockDecryptMut, KeyIvInit};
use sha2::{Digest, Sha256};

use super::{CookieCipher, UNIX_IV, derive_pbkdf2_aes128_key};

type Aes128CbcDec = cbc::Decryptor<Aes128>;

#[derive(Debug, PartialEq, Eq)]
pub enum DecryptOutcome {
    Plain(String),
    /// App-Bound Encryption (`v20`) cannot be decrypted offline; use the companion WebExtension.
    SkippedAppBound,
    Failed,
}

impl CookieCipher {
    /// Decrypts a Chromium `encrypted_value` BLOB (handling both v24 SHA-256 host prefix and older DBs).
    pub fn decrypt_cookie(&self, host_key: &str, encrypted: &[u8], db_version: i64) -> DecryptOutcome {
        if encrypted.len() < 3 {
            return DecryptOutcome::Plain(String::from_utf8_lossy(encrypted).into_owned());
        }
        let prefix = &encrypted[..3];
        if prefix == b"v20" {
            return DecryptOutcome::SkippedAppBound;
        }
        if prefix != b"v10" && prefix != b"v11" {
            return DecryptOutcome::Plain(String::from_utf8_lossy(encrypted).into_owned());
        }

        let plain_bytes = match self {
            Self::WindowsAes256Gcm(key) => {
                if encrypted.len() < 3 + 12 + 16 {
                    return DecryptOutcome::Failed;
                }
                let cipher = Aes256Gcm::new_from_slice(key).expect("32-byte key");
                match cipher.decrypt(Nonce::from_slice(&encrypted[3..15]), &encrypted[15..]) {
                    Ok(p) => p,
                    Err(_) => return DecryptOutcome::Failed,
                }
            }
            Self::UnixAes128Cbc { key, .. } => {
                // On Linux, `v10` always uses the hardcoded "peanuts" key even if `v11` is active.
                let eff_key = if cfg!(target_os = "linux") && prefix == b"v10" {
                    derive_pbkdf2_aes128_key(b"peanuts", 1)
                } else {
                    *key
                };
                let dec = Aes128CbcDec::new(&eff_key.into(), &UNIX_IV.into());
                match dec.decrypt_padded_vec_mut::<Pkcs7>(&encrypted[3..]) {
                    Ok(p) => p,
                    Err(_) => return DecryptOutcome::Failed,
                }
            }
        };

        // Chromium Cookies DB >= 24 prepends SHA256(host_key) (32 bytes) to the plaintext value.
        let value_slice = if db_version >= 24 && plain_bytes.len() >= 32 {
            let expected = Sha256::digest(host_key.as_bytes());
            if plain_bytes[..32] == expected[..] {
                &plain_bytes[32..]
            } else {
                &plain_bytes[..]
            }
        } else {
            &plain_bytes[..]
        };

        DecryptOutcome::Plain(String::from_utf8_lossy(value_slice).into_owned())
    }
}
