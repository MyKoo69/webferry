//! Windows DPAPI wrapper for reading or creating Chromium's `Local State` AES-256 cookie key.

use std::fs;
use std::path::Path;
use std::ptr;

use anyhow::{Result, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use rand::RngCore;
use serde_json::{Value, json};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CryptProtectData, CryptUnprotectData,
};

/// Reads and DPAPI-unwraps `os_crypt.encrypted_key` from `Local State`, or creates a fresh key.
pub fn get_or_create_chromium_aes_key(user_data_dir: &Path) -> Result<[u8; 32]> {
    let local_state = user_data_dir.join("Local State");
    if local_state.is_file() {
        if let Ok(text) = fs::read_to_string(&local_state) {
            if let Ok(val) = serde_json::from_str::<Value>(&text) {
                if let Some(b64) = val.pointer("/os_crypt/encrypted_key").and_then(|v| v.as_str()) {
                    let raw = B64.decode(b64)?;
                    if raw.starts_with(b"DPAPI") {
                        let key = dpapi_unprotect(&raw[5..])?;
                        if key.len() == 32 {
                            let mut arr = [0u8; 32];
                            arr.copy_from_slice(&key);
                            return Ok(arr);
                        }
                    }
                }
            }
        }
    }

    let mut key = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut key);
    let wrapped = dpapi_protect(&key)?;
    let mut prefixed = Vec::with_capacity(5 + wrapped.len());
    prefixed.extend_from_slice(b"DPAPI");
    prefixed.extend_from_slice(&wrapped);
    let b64 = B64.encode(prefixed);

    fs::create_dir_all(user_data_dir)?;
    let mut root = fs::read_to_string(&local_state)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or_else(|| json!({}));
    if let Some(obj) = root.as_object_mut() {
        let osc = obj.entry("os_crypt").or_insert_with(|| json!({}));
        if let Some(osc_obj) = osc.as_object_mut() {
            osc_obj.insert("encrypted_key".to_string(), Value::String(b64));
        }
    }
    fs::write(&local_state, serde_json::to_string(&root)?)?;
    Ok(key)
}

fn dpapi_unprotect(encrypted: &[u8]) -> Result<Vec<u8>> {
    let mut in_blob = CRYPT_INTEGER_BLOB {
        cbData: encrypted.len() as u32,
        pbData: encrypted.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB { cbData: 0, pbData: ptr::null_mut() };
    let ok = unsafe {
        CryptUnprotectData(
            &mut in_blob,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            0,
            &mut out_blob,
        )
    };
    if ok == 0 {
        bail!("Windows CryptUnprotectData failed");
    }
    let slice = unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) };
    let res = slice.to_vec();
    unsafe { LocalFree(out_blob.pbData as _); }
    Ok(res)
}

fn dpapi_protect(plain: &[u8]) -> Result<Vec<u8>> {
    let mut in_blob = CRYPT_INTEGER_BLOB {
        cbData: plain.len() as u32,
        pbData: plain.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB { cbData: 0, pbData: ptr::null_mut() };
    let ok = unsafe {
        CryptProtectData(
            &mut in_blob,
            ptr::null(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            0,
            &mut out_blob,
        )
    };
    if ok == 0 {
        bail!("Windows CryptProtectData failed");
    }
    let slice = unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) };
    let res = slice.to_vec();
    unsafe { LocalFree(out_blob.pbData as _); }
    Ok(res)
}
