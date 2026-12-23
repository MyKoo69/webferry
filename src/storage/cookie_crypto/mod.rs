//! Cross-platform Chromium v24 cookie encryption (Windows DPAPI AES-GCM, macOS Keychain AES-CBC, Linux Secret Service / peanuts AES-CBC).

pub mod decrypt;
#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(test)]
mod tests;
#[cfg(windows)]
pub mod windows;

use std::path::Path;

use aes::Aes128;
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use anyhow::{Result, anyhow};
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockEncryptMut, KeyIvInit};
use hmac::Hmac;
use pbkdf2::pbkdf2;
use rand::RngCore;
use sha1::Sha1;
use sha2::{Digest, Sha256};

type Aes128CbcEnc = cbc::Encryptor<Aes128>;

#[allow(dead_code)]
const UNIX_SALT: &[u8] = b"saltysalt";
#[allow(dead_code)]
const UNIX_IV: [u8; 16] = [b' '; 16];

/// Active platform cipher for encrypting Chromium Cookies DB v24 values.
#[allow(dead_code)]
pub enum CookieCipher {
    /// Windows Chromium `v10`: AES-256-GCM with DPAPI-protected 32-byte key from `Local State`.
    WindowsAes256Gcm([u8; 32]),
    /// macOS / Linux Chromium `v10` or `v11`: AES-128-CBC (IV = 16 ASCII spaces, PKCS#7).
    UnixAes128Cbc { prefix: &'static [u8; 3], key: [u8; 16] },
}

impl CookieCipher {
    /// Initializes the appropriate platform cipher for the target Chromium browser & profile.
    pub fn for_target(browser: &str, user_data_dir: &Path) -> Result<Self> {
        #[cfg(windows)]
        {
            let _ = browser;
            let key = windows::get_or_create_chromium_aes_key(user_data_dir)?;
            Ok(Self::WindowsAes256Gcm(key))
        }
        #[cfg(target_os = "macos")]
        {
            let _ = user_data_dir;
            let key = macos::derive_macos_cookie_key(browser);
            Ok(Self::UnixAes128Cbc { prefix: b"v10", key })
        }
        #[cfg(target_os = "linux")]
        {
            let _ = user_data_dir;
            let (prefix, key) = linux::derive_linux_cookie_key(browser);
            Ok(Self::UnixAes128Cbc { prefix, key })
        }
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        {
            let _ = (browser, user_data_dir);
            let key = derive_pbkdf2_aes128_key(b"peanuts", 1);
            Ok(Self::UnixAes128Cbc { prefix: b"v10", key })
        }
    }

    /// Cipher for reading a browser. Unlike [`Self::for_target`], never writes to its folder.
    pub fn for_source(browser: &str, user_data_dir: &Path) -> Result<Self> {
        #[cfg(windows)]
        {
            let _ = browser;
            // Without a key, the browser has no encrypted cookie to decrypt.
            let key = windows::read_chromium_aes_key(user_data_dir)?.unwrap_or_default();
            Ok(Self::WindowsAes256Gcm(key))
        }
        #[cfg(not(windows))]
        Self::for_target(browser, user_data_dir)
    }

    /// Encrypts a cookie in Chromium DB v24 format (`SHA256(host_key) || value`).
    pub fn encrypt_v24(&self, host_key: &str, value: &str) -> Result<Vec<u8>> {
        let domain_hash = Sha256::digest(host_key.as_bytes());
        let mut plaintext = Vec::with_capacity(32 + value.len());
        plaintext.extend_from_slice(&domain_hash);
        plaintext.extend_from_slice(value.as_bytes());

        match self {
            Self::WindowsAes256Gcm(key) => {
                let cipher = Aes256Gcm::new_from_slice(key).expect("32-byte key");
                let mut nonce = [0u8; 12];
                rand::thread_rng().fill_bytes(&mut nonce);
                let ct = cipher
                    .encrypt(Nonce::from_slice(&nonce), plaintext.as_ref())
                    .map_err(|e| anyhow!("AES-256-GCM encrypt failed: {e}"))?;
                let mut out = Vec::with_capacity(3 + 12 + ct.len());
                out.extend_from_slice(b"v10");
                out.extend_from_slice(&nonce);
                out.extend_from_slice(&ct);
                Ok(out)
            }
            Self::UnixAes128Cbc { prefix, key } => {
                let enc = Aes128CbcEnc::new(key.into(), &UNIX_IV.into());
                let ct = enc.encrypt_padded_vec_mut::<Pkcs7>(&plaintext);
                let mut out = Vec::with_capacity(3 + ct.len());
                out.extend_from_slice(*prefix);
                out.extend_from_slice(&ct);
                Ok(out)
            }
        }
    }
}

/// Derives Chromium's 16-byte AES-128 key via PBKDF2-HMAC-SHA1 (`salt = "saltysalt"`).
/// macOS uses 1003 iterations; Linux uses 1 iteration.
#[allow(dead_code)]
pub fn derive_pbkdf2_aes128_key(password: &[u8], iterations: u32) -> [u8; 16] {
    let mut key = [0u8; 16];
    let _ = pbkdf2::<Hmac<Sha1>>(password, UNIX_SALT, iterations, &mut key);
    key
}
