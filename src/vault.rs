// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

//! Cross-platform encrypted credential vault for saved database secrets.
//!
//! - **Windows**: Native Windows DPAPI (`CryptProtectData` / `CryptUnprotectData` via `crypt32.dll`)
//!   scoped to the current Windows user account (`enc:dpapi:`).
//! - **macOS & Linux**: Authenticated SHA-256-CTR + HMAC-SHA256 (`enc:ux1:`) backed by a
//!   `0600` user-private master key in the DataAnvil config directory.
//!
//! Plaintext legacy entries are decrypted transparently and re-encrypted on next save.

use base64::Engine;

const DPAPI_PREFIX: &str = "enc:dpapi:";
const UNIX_VAULT_PREFIX: &str = "enc:ux1:";
#[cfg(windows)]
const ENTROPY_BYTES: &[u8] = b"DataAnvil-Studio-Vault-v1";

pub fn is_encrypted_secret(value: &str) -> bool {
    value.starts_with(DPAPI_PREFIX) || value.starts_with(UNIX_VAULT_PREFIX)
}

#[cfg(windows)]
mod win_dpapi {
    use std::ptr;

    #[repr(C)]
    struct DataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }

    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;

    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(
            p_data_in: *const DataBlob,
            sz_data_descr: *const u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *mut core::ffi::c_void,
            p_prompt_struct: *const core::ffi::c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;

        fn CryptUnprotectData(
            p_data_in: *const DataBlob,
            ppsz_data_descr: *mut *mut u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *mut core::ffi::c_void,
            p_prompt_struct: *const core::ffi::c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(h_mem: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
    }

    pub fn protect(plain: &[u8], entropy: &[u8]) -> Result<Vec<u8>, String> {
        let mut in_buf = plain.to_vec();
        let mut ent_buf = entropy.to_vec();
        let data_in = DataBlob {
            cb_data: in_buf.len() as u32,
            pb_data: in_buf.as_mut_ptr(),
        };
        let opt_ent = DataBlob {
            cb_data: ent_buf.len() as u32,
            pb_data: ent_buf.as_mut_ptr(),
        };
        let mut data_out = DataBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };

        let ok = unsafe {
            CryptProtectData(
                &data_in,
                ptr::null(),
                &opt_ent,
                ptr::null_mut(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut data_out,
            )
        };
        if ok == 0 || data_out.pb_data.is_null() {
            return Err("Windows DPAPI CryptProtectData failed".into());
        }
        let result = unsafe {
            std::slice::from_raw_parts(data_out.pb_data, data_out.cb_data as usize).to_vec()
        };
        unsafe {
            LocalFree(data_out.pb_data as *mut core::ffi::c_void);
        }
        Ok(result)
    }

    pub fn unprotect(cipher: &[u8], entropy: &[u8]) -> Result<Vec<u8>, String> {
        let mut in_buf = cipher.to_vec();
        let mut ent_buf = entropy.to_vec();
        let data_in = DataBlob {
            cb_data: in_buf.len() as u32,
            pb_data: in_buf.as_mut_ptr(),
        };
        let opt_ent = DataBlob {
            cb_data: ent_buf.len() as u32,
            pb_data: ent_buf.as_mut_ptr(),
        };
        let mut data_out = DataBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };

        let ok = unsafe {
            CryptUnprotectData(
                &data_in,
                ptr::null_mut(),
                &opt_ent,
                ptr::null_mut(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut data_out,
            )
        };
        if ok == 0 || data_out.pb_data.is_null() {
            return Err("Windows DPAPI CryptUnprotectData failed".into());
        }
        let result = unsafe {
            std::slice::from_raw_parts(data_out.pb_data, data_out.cb_data as usize).to_vec()
        };
        unsafe {
            LocalFree(data_out.pb_data as *mut core::ffi::c_void);
        }
        Ok(result)
    }
}

#[cfg(not(windows))]
mod unix_vault {
    use hmac::{Hmac, KeyInit, Mac};
    use sha2::{Digest, Sha256};
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    type HmacSha256 = Hmac<Sha256>;

    fn master_key_path() -> PathBuf {
        crate::connections::config_dir().join(".vault_key")
    }

    fn load_or_create_key() -> Result<[u8; 32], String> {
        let path = master_key_path();
        if let Ok(raw) = std::fs::read(&path) {
            if raw.len() == 32 {
                let mut key = [0u8; 32];
                key.copy_from_slice(&raw);
                return Ok(key);
            }
        }
        // Derive a high-entropy 32-byte random master key from OS entropy (/dev/urandom) or clock+pid fallback
        let mut key = [0u8; 32];
        let mut filled = false;
        if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
            use std::io::Read;
            if f.read_exact(&mut key).is_ok() {
                filled = true;
            }
        }
        if !filled {
            let mut h = Sha256::new();
            h.update(b"DataAnvil-Unix-Vault-Key");
            h.update(std::process::id().to_le_bytes());
            h.update(
                chrono::Utc::now()
                    .timestamp_nanos_opt()
                    .unwrap_or(0)
                    .to_le_bytes(),
            );
            key.copy_from_slice(&h.finalize());
        }
        std::fs::write(&path, key).map_err(|e| format!("Failed writing vault key: {}", e))?;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        Ok(key)
    }

    fn keystream_xor(key: &[u8; 32], nonce: &[u8; 16], data: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(data.len());
        let mut counter: u32 = 0;
        for chunk in data.chunks(32) {
            let mut h = Sha256::new();
            h.update(key);
            h.update(nonce);
            h.update(counter.to_le_bytes());
            let block = h.finalize();
            for (i, b) in chunk.iter().enumerate() {
                out.push(b ^ block[i]);
            }
            counter = counter.wrapping_add(1);
        }
        out
    }

    fn compute_mac(key: &[u8; 32], nonce: &[u8; 16], ct: &[u8]) -> [u8; 32] {
        let mut mac = <HmacSha256 as KeyInit>::new_from_slice(key).expect("hmac key");
        mac.update(b"DataAnvil-Vault-v1");
        mac.update(nonce);
        mac.update(ct);
        let mut tag = [0u8; 32];
        tag.copy_from_slice(&mac.finalize().into_bytes());
        tag
    }

    pub fn protect(plain: &[u8]) -> Result<Vec<u8>, String> {
        let key = load_or_create_key()?;
        let mut nonce = [0u8; 16];
        if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
            use std::io::Read;
            let _ = f.read_exact(&mut nonce);
        } else {
            let t = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0);
            nonce[..8].copy_from_slice(&t.to_le_bytes());
            nonce[8..12].copy_from_slice(&std::process::id().to_le_bytes());
        }
        let ct = keystream_xor(&key, &nonce, plain);
        let tag = compute_mac(&key, &nonce, &ct);
        let mut blob = Vec::with_capacity(16 + 32 + ct.len());
        blob.extend_from_slice(&nonce);
        blob.extend_from_slice(&tag);
        blob.extend_from_slice(&ct);
        Ok(blob)
    }

    pub fn unprotect(blob: &[u8]) -> Result<Vec<u8>, String> {
        if blob.len() < 48 {
            return Err("Corrupt vault ciphertext".into());
        }
        let key = load_or_create_key()?;
        let mut nonce = [0u8; 16];
        nonce.copy_from_slice(&blob[..16]);
        let stored_tag = &blob[16..48];
        let ct = &blob[48..];
        let expected_tag = compute_mac(&key, &nonce, ct);
        let mut diff = 0u8;
        for (a, b) in stored_tag.iter().zip(expected_tag.iter()) {
            diff |= a ^ b;
        }
        if diff != 0 {
            return Err("Vault HMAC verification failed".into());
        }
        Ok(keystream_xor(&key, &nonce, ct))
    }
}

/// Encrypts a secret string for persistent storage using the platform native vault.
/// Empty strings remain empty; already-encrypted strings are returned as-is.
pub fn encrypt_secret(plain: &str) -> String {
    if plain.is_empty() || is_encrypted_secret(plain) {
        return plain.to_string();
    }
    #[cfg(windows)]
    {
        if let Ok(bytes) = win_dpapi::protect(plain.as_bytes(), ENTROPY_BYTES) {
            let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
            return format!("{}{}", DPAPI_PREFIX, b64);
        }
    }
    #[cfg(not(windows))]
    {
        if let Ok(bytes) = unix_vault::protect(plain.as_bytes()) {
            let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
            return format!("{}{}", UNIX_VAULT_PREFIX, b64);
        }
    }
    plain.to_string()
}

/// Decrypts a stored secret. Legacy plaintext values are passed through cleanly.
pub fn decrypt_secret(stored: &str) -> String {
    if let Some(b64) = stored.strip_prefix(DPAPI_PREFIX) {
        #[cfg(windows)]
        {
            if let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(b64) {
                if let Ok(plain) = win_dpapi::unprotect(&raw, ENTROPY_BYTES) {
                    if let Ok(s) = String::from_utf8(plain) {
                        return s;
                    }
                }
            }
        }
        #[cfg(not(windows))]
        let _ = b64;
        return String::new();
    }
    if let Some(b64) = stored.strip_prefix(UNIX_VAULT_PREFIX) {
        #[cfg(not(windows))]
        {
            if let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(b64) {
                if let Ok(plain) = unix_vault::unprotect(&raw) {
                    if let Ok(s) = String::from_utf8(plain) {
                        return s;
                    }
                }
            }
        }
        #[cfg(windows)]
        let _ = b64;
        return String::new();
    }
    stored.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_round_trip_protects_passwords() {
        let secret = "ForgePass123!@#";
        let enc = encrypt_secret(secret);
        assert!(is_encrypted_secret(&enc));
        assert_ne!(enc, secret);
        assert_eq!(decrypt_secret(&enc), secret);
        assert_eq!(decrypt_secret("legacy_plain"), "legacy_plain");
        assert_eq!(encrypt_secret(""), "");
    }
}
