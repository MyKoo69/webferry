//! Cross-platform unit tests for Windows, macOS, and Linux Chromium cookie encryption and URI escaping.

use std::path::Path;

use aes::Aes128;
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockDecryptMut, KeyIvInit};
use sha2::{Digest, Sha256};

use super::{CookieCipher, UNIX_IV, derive_pbkdf2_aes128_key};
use crate::storage::cookies::to_sqlite_immutable_uri;

type Aes128CbcDec = cbc::Decryptor<Aes128>;

#[test]
fn linux_peanuts_key_matches_chromium_vector() {
    // Official Chromium Linux v10 basic store key: PBKDF2-HMAC-SHA1("peanuts", "saltysalt", 1, 16)
    let key = derive_pbkdf2_aes128_key(b"peanuts", 1);
    let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, "fd621fe5a2b402539dfa147ca9272778");
}

#[test]
fn unix_aes128_cbc_v24_roundtrip_for_linux_and_macos() {
    for (prefix, iters) in [(b"v10", 1u32), (b"v11", 1u32), (b"v10", 1003u32)] {
        let key = derive_pbkdf2_aes128_key(b"test-keychain-secret", iters);
        let cipher = CookieCipher::UnixAes128Cbc { prefix, key };
        let enc = cipher.encrypt_v24(".example.com", "session_abc_123").unwrap();
        assert_eq!(&enc[..3], prefix);

        let dec = Aes128CbcDec::new(&key.into(), &UNIX_IV.into());
        let plain = dec.decrypt_padded_vec_mut::<Pkcs7>(&enc[3..]).unwrap();
        let expected_hash = Sha256::digest(b".example.com");
        assert_eq!(&plain[..32], expected_hash.as_slice());
        assert_eq!(&plain[32..], b"session_abc_123");
    }
}

#[test]
fn windows_aes256_gcm_v24_roundtrip() {
    let key = [0x42u8; 32];
    let cipher = CookieCipher::WindowsAes256Gcm(key);
    let enc = cipher.encrypt_v24("chatgpt.com", "tok_xyz").unwrap();
    assert_eq!(&enc[..3], b"v10");

    let dec = Aes256Gcm::new_from_slice(&key).unwrap();
    let plain = dec
        .decrypt(Nonce::from_slice(&enc[3..15]), &enc[15..])
        .unwrap();
    let expected_hash = Sha256::digest(b"chatgpt.com");
    assert_eq!(&plain[..32], expected_hash.as_slice());
    assert_eq!(&plain[32..], b"tok_xyz");
}

#[test]
fn sqlite_uri_escapes_macos_spaces_and_special_chars() {
    let p = Path::new("/Users/alice/Library/Application Support/Firefox/Profiles/test#1/cookies.sqlite");
    assert_eq!(
        to_sqlite_immutable_uri(p),
        "file:/Users/alice/Library/Application%20Support/Firefox/Profiles/test%231/cookies.sqlite?immutable=1"
    );
}

#[cfg(windows)]
#[test]
fn an_unreadable_local_state_is_never_replaced() {
    let dir = std::env::temp_dir().join(format!("webferry-key-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let local_state = dir.join("Local State");

    assert!(CookieCipher::for_source("Chrome", &dir).is_ok());
    assert!(!local_state.exists(), "reading a browser must not write to it");

    std::fs::write(&local_state, "{ half written").unwrap();
    assert!(CookieCipher::for_target("Chrome", &dir).is_err());
    assert_eq!(std::fs::read_to_string(&local_state).unwrap(), "{ half written");

    std::fs::write(&local_state, r#"{"browser":{"kept":true}}"#).unwrap();
    let CookieCipher::WindowsAes256Gcm(created) = CookieCipher::for_target("Chrome", &dir).unwrap() else {
        unreachable!()
    };
    assert!(std::fs::read_to_string(&local_state).unwrap().contains("kept"));
    let CookieCipher::WindowsAes256Gcm(read) = CookieCipher::for_source("Chrome", &dir).unwrap() else {
        unreachable!()
    };
    assert_eq!(created, read);
    std::fs::remove_dir_all(dir).unwrap();
}
