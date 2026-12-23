//! Windows DPAPI wrapper for reading or creating Chromium's `Local State` AES-256 cookie key.

use std::fs;
use std::io;
use std::path::Path;
use std::ptr;

use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use rand::RngCore;
use serde_json::{Value, json};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CryptProtectData, CryptUnprotectData,
};

/// Reads and DPAPI-unwraps `os_crypt.encrypted_key` from `Local State`.
/// `None` when the browser has no key yet; an error when there may be one that cannot be read.
pub fn read_chromium_aes_key(user_data_dir: &Path) -> Result<Option<[u8; 32]>> {
    let text = match fs::read_to_string(user_data_dir.join("Local State")) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).context("Local State illisible"),
    };
    let state: Value = serde_json::from_str(&text).context("Local State illisible")?;
    let Some(b64) = state.pointer("/os_crypt/encrypted_key").and_then(Value::as_str) else {
        return Ok(None);
    };
    let raw = B64.decode(b64)?;
    let wrapped = raw.strip_prefix(b"DPAPI").context("format de clé inconnu dans Local State")?;
    let key = dpapi_unprotect(wrapped)?;
    let key = <[u8; 32]>::try_from(key.as_slice()).context("clé de taille inattendue dans Local State")?;
    Ok(Some(key))
}

/// Same as [`read_chromium_aes_key`], but gives the browser a fresh key when it has none.
/// Never replaces an existing key: everything the browser encrypted with it would be lost.
pub fn get_or_create_chromium_aes_key(user_data_dir: &Path) -> Result<[u8; 32]> {
    if let Some(key) = read_chromium_aes_key(user_data_dir)? {
        return Ok(key);
    }
    let local_state = user_data_dir.join("Local State");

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
