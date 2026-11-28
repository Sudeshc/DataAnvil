// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

//! Native Windows DPAPI encrypted credential protection for saved database passwords.
//!
//! Uses Windows `CryptProtectData` / `CryptUnprotectData` (`crypt32.dll`) scoped to the
//! current Windows user account (`CRYPTPROTECT_UI_FORBIDDEN`), storing ciphertext in
//! `connections.json` with an `enc:dpapi:` prefix. Plaintext legacy entries are decrypted
//! transparently and re-encrypted on next save.

use base64::Engine;

const DPAPI_PREFIX: &str = "enc:dpapi:";
const ENTROPY_BYTES: &[u8] = b"DataForge-Studio-Vault-v1";

pub fn is_encrypted_secret(value: &str) -> bool {
    value.starts_with(DPAPI_PREFIX)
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

/// Encrypts a secret string for persistent storage using Windows DPAPI.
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
    plain.to_string()
}

/// Decrypts a stored secret. Legacy plaintext values are passed through cleanly.
pub fn decrypt_secret(stored: &str) -> String {
    let Some(b64) = stored.strip_prefix(DPAPI_PREFIX) else {
        return stored.to_string();
    };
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
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_round_trip_protects_passwords() {
        let secret = "ForgePass123!@#";
        let enc = encrypt_secret(secret);
        #[cfg(windows)]
        {
            assert!(is_encrypted_secret(&enc));
            assert_ne!(enc, secret);
        }
        assert_eq!(decrypt_secret(&enc), secret);
        assert_eq!(decrypt_secret("legacy_plain"), "legacy_plain");
        assert_eq!(encrypt_secret(""), "");
    }
}
