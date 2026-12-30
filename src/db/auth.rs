// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

//! Enterprise & Cloud Authentication Engine for DataAnvil.
//!
//! Covers:
//! - Custom Root CA bundles (PEM/DER, e.g. AWS `rds-ca-bundle.pem`) & mTLS Client Certificates (PKCS#12 & PEM/PKCS#8)
//! - AWS Named Profiles (`~/.aws/credentials`, `~/.aws/config`), STS Session Tokens, and pure-Rust SigV4 AWS RDS/Aurora IAM Tokens
//! - Microsoft Entra ID (Azure AD) OAuth token resolution (`az` CLI or pasted token)
//! - MongoDB Atlas `mongodb+srv://` DNS SRV & TXT record resolution
//! - GCP Service Account JSON -> OAuth2 Access Token (RS256 JWT exchange for BigQuery)
//! - Snowflake Key-Pair `.p8` RS256 JWT generation

use crate::db::elasticsearch::parse_http_json_response;
use crate::models::{ConnectionProfile, EngineKind, SslMode};
use base64::Engine as _;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

type HmacSha256 = Hmac<Sha256>;

/// Builds a `native_tls::TlsConnector` honoring `SslMode`, `trust_server_cert`,
/// optional Custom Root CA bundle (`.pem`/`.crt`), and optional mTLS Client Certificate
/// (`.pfx`/`.p12` or PEM cert + PEM key).
pub fn build_tls_connector(profile: &ConnectionProfile) -> Result<native_tls::TlsConnector, String> {
    let mut builder = native_tls::TlsConnector::builder();

    if profile.trust_server_cert && profile.ssl_mode != SslMode::VerifyCa {
        builder.danger_accept_invalid_certs(true);
        if !profile.auth.verify_hostname {
            builder.danger_accept_invalid_hostnames(true);
        }
    } else if profile.ssl_mode == SslMode::VerifyCa && !profile.auth.verify_hostname {
        // Distinguish verify-ca (chain only) vs verify-full (chain + hostname)
        builder.danger_accept_invalid_hostnames(true);
    }

    // 1. Custom Root CA certificate(s) — supports multi-cert PEM bundles (e.g. AWS RDS bundle) or DER
    let ca_path = profile.auth.ca_cert_path.trim();
    if !ca_path.is_empty() {
        let raw = std::fs::read(ca_path)
            .map_err(|e| format!("Failed to read CA certificate '{}': {}", ca_path, e))?;
        if let Ok(text) = std::str::from_utf8(&raw) {
            let mut added = 0usize;
            for block in split_pem_blocks(text, "CERTIFICATE") {
                let cert = native_tls::Certificate::from_pem(block.as_bytes())
                    .map_err(|e| format!("Invalid PEM CA certificate in '{}': {}", ca_path, e))?;
                builder.add_root_certificate(cert);
                added += 1;
            }
            if added == 0 {
                let cert = native_tls::Certificate::from_der(&raw)
                    .map_err(|e| format!("Invalid CA certificate '{}': {}", ca_path, e))?;
                builder.add_root_certificate(cert);
            }
        } else {
            let cert = native_tls::Certificate::from_der(&raw)
                .map_err(|e| format!("Invalid DER CA certificate '{}': {}", ca_path, e))?;
            builder.add_root_certificate(cert);
        }
    }

    // 2. Optional mTLS Client Certificate Identity (`.pfx`/`.p12` or PEM cert + PEM key)
    let cert_path = profile.auth.client_cert_path.trim();
    if !cert_path.is_empty() {
        let cert_bytes = std::fs::read(cert_path)
            .map_err(|e| format!("Failed to read client certificate '{}': {}", cert_path, e))?;
        let lower = cert_path.to_lowercase();
        let identity = if lower.ends_with(".pfx") || lower.ends_with(".p12") {
            let pfx_pass = profile.auth.client_key_path.trim();
            native_tls::Identity::from_pkcs12(&cert_bytes, pfx_pass)
                .map_err(|e| format!("Invalid PKCS#12 client identity '{}': {}", cert_path, e))?
        } else {
            let key_path = profile.auth.client_key_path.trim();
            if key_path.is_empty() {
                return Err(
                    "mTLS PEM client certificate requires a Client Private Key (.pem/.key) path."
                        .into(),
                );
            }
            let key_bytes = std::fs::read(key_path)
                .map_err(|e| format!("Failed to read client private key '{}': {}", key_path, e))?;
            native_tls::Identity::from_pkcs8(&cert_bytes, &key_bytes)
                .map_err(|e| format!("Invalid PEM/PKCS#8 client identity: {}", e))?
        };
        builder.identity(identity);
    }

    builder
        .build()
        .map_err(|e| format!("TLS connector initialization failed: {}", e))
}

fn split_pem_blocks(pem: &str, label: &str) -> Vec<String> {
    let begin_marker = format!("-----BEGIN {}-----", label);
    let end_marker = format!("-----END {}-----", label);
    let mut blocks = Vec::new();
    let mut rest = pem;
    while let Some(start) = rest.find(&begin_marker) {
        let after_start = &rest[start..];
        if let Some(end) = after_start.find(&end_marker) {
            let full_end = end + end_marker.len();
            blocks.push(after_start[..full_end].to_string());
            rest = &after_start[full_end..];
        } else {
            break;
        }
    }
    blocks
}

// ==================== AWS CREDENTIALS, PROFILES & RDS IAM SIGV4 ====================

#[derive(Debug, Clone)]
pub struct ResolvedAwsCreds {
    pub access_key_id: String,
    pub secret_access_key: String,
    pub session_token: Option<String>,
    pub region: String,
}

fn aws_home_dir() -> Option<PathBuf> {
    std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .ok()
        .map(|h| PathBuf::from(h).join(".aws"))
}

fn parse_ini_section(content: &str, target_section: &str) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    let mut in_section = false;
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let sec = line[1..line.len() - 1].trim();
            in_section = sec.eq_ignore_ascii_case(target_section);
            continue;
        }
        if in_section {
            if let Some((k, v)) = line.split_once('=') {
                map.insert(k.trim().to_lowercase(), v.trim().to_string());
            }
        }
    }
    map
}

/// Resolves AWS credentials from:
/// 1) Explicit profile fields (when `access_key` & `secret_key` provided)
/// 2) `~/.aws/credentials` + `~/.aws/config` for `profile.auth.aws_profile` (default: `"default"`)
/// 3) Environment variables (`AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, `AWS_SESSION_TOKEN`, `AWS_REGION`)
pub fn resolve_aws_credentials(
    profile: &ConnectionProfile,
    explicit_access_key: Option<&str>,
    explicit_secret_key: Option<&str>,
) -> Result<ResolvedAwsCreds, String> {
    let profile_name = if profile.auth.aws_profile.trim().is_empty() {
        std::env::var("AWS_PROFILE").unwrap_or_else(|_| "default".into())
    } else {
        profile.auth.aws_profile.trim().to_string()
    };

    let mut region = profile.auth.aws_region.trim().to_string();
    if region.is_empty() && profile.engine == EngineKind::DynamoDb && !profile.database.trim().is_empty() {
        region = profile.database.trim().to_string();
    }

    // Read `~/.aws/config` for default region if still empty
    if let Some(aws_dir) = aws_home_dir() {
        if region.is_empty() {
            if let Ok(cfg) = std::fs::read_to_string(aws_dir.join("config")) {
                let sec = if profile_name == "default" {
                    "default".to_string()
                } else {
                    format!("profile {}", profile_name)
                };
                let map = parse_ini_section(&cfg, &sec);
                if let Some(r) = map.get("region") {
                    region = r.clone();
                }
            }
        }
    }
    if region.is_empty() {
        region = std::env::var("AWS_REGION")
            .or_else(|_| std::env::var("AWS_DEFAULT_REGION"))
            .unwrap_or_else(|_| "us-east-1".into());
    }

    let explicit_tok = if profile.auth.aws_session_token.trim().is_empty() {
        None
    } else {
        Some(profile.auth.aws_session_token.trim().to_string())
    };

    // 1. Explicit Access Key + Secret Key
    if let (Some(ak), Some(sk)) = (explicit_access_key, explicit_secret_key) {
        if !ak.trim().is_empty() && !sk.trim().is_empty() {
            return Ok(ResolvedAwsCreds {
                access_key_id: ak.trim().to_string(),
                secret_access_key: sk.trim().to_string(),
                session_token: explicit_tok,
                region,
            });
        }
    }

    // 2. `~/.aws/credentials` named profile
    if let Some(aws_dir) = aws_home_dir() {
        if let Ok(creds_txt) = std::fs::read_to_string(aws_dir.join("credentials")) {
            let map = parse_ini_section(&creds_txt, &profile_name);
            if let (Some(ak), Some(sk)) = (
                map.get("aws_access_key_id"),
                map.get("aws_secret_access_key"),
            ) {
                return Ok(ResolvedAwsCreds {
                    access_key_id: ak.clone(),
                    secret_access_key: sk.clone(),
                    session_token: explicit_tok.or_else(|| map.get("aws_session_token").cloned()),
                    region,
                });
            }
        }
    }

    // 3. Environment variables
    if let (Ok(ak), Ok(sk)) = (
        std::env::var("AWS_ACCESS_KEY_ID"),
        std::env::var("AWS_SECRET_ACCESS_KEY"),
    ) {
        if !ak.trim().is_empty() && !sk.trim().is_empty() {
            return Ok(ResolvedAwsCreds {
                access_key_id: ak,
                secret_access_key: sk,
                session_token: explicit_tok
                    .or_else(|| std::env::var("AWS_SESSION_TOKEN").ok().filter(|s| !s.is_empty())),
                region,
            });
        }
    }

    Err(format!(
        "AWS credentials not found for profile '{}'. Configure `~/.aws/credentials`, set AWS_ACCESS_KEY_ID/AWS_SECRET_ACCESS_KEY, or enter keys in Authentication settings.",
        profile_name
    ))
}

fn aws_percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = <HmacSha256 as KeyInit>::new_from_slice(key).expect("hmac key");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

/// Generates a genuine AWS RDS / Aurora IAM Database Auth Token (valid 15 minutes)
/// using pure-Rust AWS Signature Version 4 (`rds-db`).
pub fn generate_aws_rds_iam_token(
    host: &str,
    port: u16,
    db_user: &str,
    creds: &ResolvedAwsCreds,
    now: chrono::DateTime<chrono::Utc>,
) -> String {
    let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
    let date_stamp = now.format("%Y%m%d").to_string();
    let credential_scope = format!("{}/{}/rds-db/aws4_request", date_stamp, creds.region);
    let credential = format!("{}/{}", creds.access_key_id, credential_scope);
    let host_port = format!("{}:{}", host.trim(), port);

    let mut params: Vec<(&str, String)> = vec![
        ("Action", "connect".into()),
        ("DBUser", aws_percent_encode(db_user.trim())),
        ("X-Amz-Algorithm", "AWS4-HMAC-SHA256".into()),
        ("X-Amz-Credential", aws_percent_encode(&credential)),
        ("X-Amz-Date", amz_date.clone()),
        ("X-Amz-Expires", "900".into()),
        ("X-Amz-SignedHeaders", "host".into()),
    ];
    if let Some(tok) = &creds.session_token {
        params.push(("X-Amz-Security-Token", aws_percent_encode(tok)));
    }
    params.sort_by(|a, b| a.0.cmp(b.0));

    let canonical_qs = params
        .iter()
        .map(|(k, v)| format!("{}={}", k, v))
        .collect::<Vec<_>>()
        .join("&");

    let empty_payload_hash = hex_lower(&Sha256::digest(b""));
    let canonical_request = format!(
        "GET\n/\n{}\nhost:{}\n\nhost\n{}",
        canonical_qs, host_port, empty_payload_hash
    );
    let cr_hash = hex_lower(&Sha256::digest(canonical_request.as_bytes()));
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{}\n{}\n{}",
        amz_date, credential_scope, cr_hash
    );

    let k_date = hmac_sha256(
        format!("AWS4{}", creds.secret_access_key).as_bytes(),
        date_stamp.as_bytes(),
    );
    let k_region = hmac_sha256(&k_date, creds.region.as_bytes());
    let k_service = hmac_sha256(&k_region, b"rds-db");
    let k_signing = hmac_sha256(&k_service, b"aws4_request");
    let signature = hex_lower(&hmac_sha256(&k_signing, string_to_sign.as_bytes()));

    format!(
        "{}/?{}&X-Amz-Signature={}",
        host_port, canonical_qs, signature
    )
}

fn hex_lower(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

// ==================== MICROSOFT ENTRA ID / AZURE AD TOKEN ====================

/// Resolves a Microsoft Entra ID (Azure AD) OAuth access token:
/// uses the pasted token in `auth.api_key_or_token` / `password` if non-empty,
/// otherwise invokes `az account get-access-token --resource <resource> --query accessToken -o tsv`.
pub fn resolve_azure_entra_token(profile: &ConnectionProfile) -> Result<String, String> {
    if !profile.auth.api_key_or_token.trim().is_empty() {
        return Ok(profile.auth.api_key_or_token.trim().to_string());
    }
    if !profile.password.trim().is_empty() {
        return Ok(profile.password.trim().to_string());
    }

    let resource = if profile.engine.is_tds_wire() {
        "https://database.windows.net/"
    } else {
        "https://ossrdbms-aad.database.windows.net"
    };

    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args([
            "/C",
            "az",
            "account",
            "get-access-token",
            "--resource",
            resource,
            "--query",
            "accessToken",
            "-o",
            "tsv",
        ]);
        c
    } else {
        let mut c = Command::new("az");
        c.args([
            "account",
            "get-access-token",
            "--resource",
            resource,
            "--query",
            "accessToken",
            "-o",
            "tsv",
        ]);
        c
    };
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let out = cmd.output().map_err(|e| {
        format!(
            "Failed to run Azure CLI (`az`) to acquire Entra ID token ({}). Paste an access token manually or install & sign in with `az login`.",
            e
        )
    })?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!(
            "Azure CLI token request failed: {}. Run `az login` or paste an access token in Authentication.",
            err
        ));
    }
    let tok = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if tok.is_empty() {
        return Err("Azure CLI returned an empty Entra ID access token.".into());
    }
    Ok(tok)
}

// ==================== MONGODB ATLAS `mongodb+srv://` DNS SRV RESOLUTION ====================

#[derive(Debug, Clone)]
pub struct ResolvedMongoSrv {
    pub host: String,
    pub port: u16,
    pub auth_source: Option<String>,
}

/// Resolves `_mongodb._tcp.<srv_host>` SRV (and optional TXT) DNS records for MongoDB Atlas.
pub fn resolve_mongodb_srv(srv_host: &str) -> Result<ResolvedMongoSrv, String> {
    let query = format!("_mongodb._tcp.{}", srv_host.trim());
    #[cfg(windows)]
    {
        let ps = format!(
            "$r = Resolve-DnsName -Name '{}' -Type SRV -ErrorAction Stop | Sort-Object Priority, Weight | Select-Object -First 1; \
             $txt = (Resolve-DnsName -Name '{}' -Type TXT -ErrorAction SilentlyContinue | Select-Object -First 1).Strings -join '&'; \
             Write-Output \"$($r.NameTarget)|$($r.Port)|$txt\"",
            query.replace('\'', ""),
            srv_host.trim().replace('\'', "")
        );
        let mut cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-NonInteractive", "-Command", &ps]);
        cmd.creation_flags(CREATE_NO_WINDOW);
        let out = cmd
            .output()
            .map_err(|e| format!("Failed to resolve MongoDB SRV record '{}': {}", query, e))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(format!("MongoDB SRV lookup failed for '{}': {}", query, err));
        }
        let line = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let parts: Vec<&str> = line.split('|').collect();
        if parts.len() < 2 || parts[0].trim().is_empty() {
            return Err(format!("No MongoDB SRV records found for '{}'", query));
        }
        let host = parts[0].trim().trim_end_matches('.').to_string();
        let port = parts[1].trim().parse::<u16>().unwrap_or(27017);
        let mut auth_source = None;
        if let Some(txt) = parts.get(2) {
            for pair in txt.split('&') {
                if let Some((k, v)) = pair.split_once('=') {
                    if k.eq_ignore_ascii_case("authSource") && !v.trim().is_empty() {
                        auth_source = Some(v.trim().to_string());
                    }
                }
            }
        }
        Ok(ResolvedMongoSrv {
            host,
            port,
            auth_source,
        })
    }
    #[cfg(not(windows))]
    {
        let out = Command::new("dig")
            .args(["+short", "SRV", &query])
            .output()
            .map_err(|e| format!("Failed to run `dig` for MongoDB SRV '{}': {}", query, e))?;
        if !out.status.success() {
            return Err(format!(
                "MongoDB SRV lookup failed for '{}': {}",
                query,
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        let first = stdout
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .ok_or_else(|| format!("No MongoDB SRV records found for '{}'", query))?;
        // dig +short SRV format: "priority weight port target."
        let toks: Vec<&str> = first.split_whitespace().collect();
        if toks.len() < 4 {
            return Err(format!("Unexpected SRV record format for '{}': {}", query, first));
        }
        let port = toks[2].parse::<u16>().unwrap_or(27017);
        let host = toks[3].trim_end_matches('.').to_string();
        let mut auth_source = None;
        if let Ok(txt_out) = Command::new("dig")
            .args(["+short", "TXT", srv_host.trim()])
            .output()
        {
            if txt_out.status.success() {
                let txt = String::from_utf8_lossy(&txt_out.stdout)
                    .replace('"', "")
                    .replace('\n', "&");
                for pair in txt.split('&') {
                    if let Some((k, v)) = pair.split_once('=') {
                        if k.trim().eq_ignore_ascii_case("authSource") && !v.trim().is_empty() {
                            auth_source = Some(v.trim().to_string());
                        }
                    }
                }
            }
        }
        Ok(ResolvedMongoSrv {
            host,
            port,
            auth_source,
        })
    }
}

// ==================== RS256 JWT SIGNING (GCP SERVICE ACCOUNT & SNOWFLAKE KEY-PAIR) ====================

fn b64url_encode(data: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(data)
}

/// Signs `signing_input` with an RSA PKCS#8 PEM private key using RS256 (SHA-256 + PKCS#1 v1.5)
/// via Windows built-in .NET `System.Security.Cryptography.RSA` (zero external OpenSSL required!).
/// Also returns the optional SHA-256 public-key SPKI fingerprint (used by Snowflake Key-Pair JWT).
fn sign_rs256_pem_windows(pem_key: &str, signing_input: &str) -> Result<(String, String), String> {
    #[cfg(windows)]
    {
        let key_b64 = base64::engine::general_purpose::STANDARD.encode(pem_key.as_bytes());
        let msg_b64 = base64::engine::general_purpose::STANDARD.encode(signing_input.as_bytes());

        let ps = format!(
            "$pem = [System.Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{}')); \
             $msg = [Convert]::FromBase64String('{}'); \
             $rsa = [System.Security.Cryptography.RSA]::Create(); \
             $rsa.ImportFromPem($pem.ToCharArray()); \
             $sig = $rsa.SignData($msg, [System.Security.Cryptography.HashAlgorithmName]::SHA256, [System.Security.Cryptography.RSASignaturePadding]::Pkcs1); \
             $pub = $rsa.ExportSubjectPublicKeyInfo(); \
             $fp = [Convert]::ToBase64String([System.Security.Cryptography.SHA256]::HashData($pub)); \
             Write-Output (([Convert]::ToBase64String($sig)) + '|' + $fp)",
            key_b64, msg_b64
        );

        let mut cmd = Command::new("pwsh");
        cmd.args(["-NoProfile", "-NonInteractive", "-Command", &ps]);
        cmd.creation_flags(CREATE_NO_WINDOW);

        // Fallback to openssl if pwsh (.NET 6+) isn't installed
        if let Ok(out) = cmd.output() {
            if out.status.success() {
                let txt = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if let Some((sig_std_b64, fp)) = txt.split_once('|') {
                    let raw_sig = base64::engine::general_purpose::STANDARD
                        .decode(sig_std_b64.trim())
                        .map_err(|e| format!("Invalid RS256 signature base64: {}", e))?;
                    return Ok((b64url_encode(&raw_sig), fp.trim().to_string()));
                }
            }
        }
    }

    // Fallback: OpenSSL CLI (bundled with Git for Windows!)
    let tmp_dir = std::env::temp_dir();
    let nonce = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0);
    let key_file = tmp_dir.join(format!("da_key_{}.pem", nonce));
    let msg_file = tmp_dir.join(format!("da_msg_{}.bin", nonce));
    let sig_file = tmp_dir.join(format!("da_sig_{}.bin", nonce));
    let _ = std::fs::write(&key_file, pem_key);
    let _ = std::fs::write(&msg_file, signing_input.as_bytes());

    let openssl_bin = if std::path::Path::new(r"C:\Program Files\Git\usr\bin\openssl.exe").exists() {
        r"C:\Program Files\Git\usr\bin\openssl.exe"
    } else {
        "openssl"
    };

    let mut sign_cmd = Command::new(openssl_bin);
    sign_cmd.args([
        "dgst",
        "-sha256",
        "-sign",
        &key_file.to_string_lossy(),
        "-out",
        &sig_file.to_string_lossy(),
        &msg_file.to_string_lossy(),
    ]);
    #[cfg(windows)]
    {
        sign_cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let sign_out = sign_cmd
        .output()
        .map_err(|e| format!("RS256 signing requires PowerShell 7 (`pwsh`) or OpenSSL: {}", e))?;

    let mut fp_cmd = Command::new(openssl_bin);
    fp_cmd.args([
        "pkey",
        "-in",
        &key_file.to_string_lossy(),
        "-pubout",
        "-outform",
        "DER",
    ]);
    #[cfg(windows)]
    {
        fp_cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let fp = fp_cmd
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            let digest = Sha256::digest(&o.stdout);
            base64::engine::general_purpose::STANDARD.encode(digest)
        })
        .unwrap_or_default();

    let sig_bytes = std::fs::read(&sig_file);
    let _ = std::fs::remove_file(&key_file);
    let _ = std::fs::remove_file(&msg_file);
    let _ = std::fs::remove_file(&sig_file);

    if !sign_out.status.success() {
        let err = String::from_utf8_lossy(&sign_out.stderr).trim().to_string();
        return Err(format!("RS256 key signing failed: {}", err));
    }
    let raw_sig = sig_bytes.map_err(|e| format!("Failed to read RS256 signature: {}", e))?;
    Ok((b64url_encode(&raw_sig), fp))
}

/// Exchanges a Google Cloud Service Account `.json` key for a live BigQuery OAuth2 access token.
pub fn fetch_gcp_service_account_token(sa_json_path: &str) -> Result<String, String> {
    let raw = std::fs::read_to_string(sa_json_path)
        .map_err(|e| format!("Failed to read GCP Service Account JSON '{}': {}", sa_json_path, e))?;
    let json: Value = serde_json::from_str(&raw)
        .map_err(|e| format!("Invalid GCP Service Account JSON: {}", e))?;

    let client_email = json
        .get("client_email")
        .and_then(|v| v.as_str())
        .ok_or("GCP Service Account JSON missing `client_email`")?;
    let private_key = json
        .get("private_key")
        .and_then(|v| v.as_str())
        .ok_or("GCP Service Account JSON missing `private_key`")?;
    let token_uri = json
        .get("token_uri")
        .and_then(|v| v.as_str())
        .unwrap_or("https://oauth2.googleapis.com/token");

    let now = chrono::Utc::now().timestamp();
    let header = b64url_encode(br#"{"alg":"RS256","typ":"JWT"}"#);
    let claims = serde_json::json!({
        "iss": client_email,
        "scope": "https://www.googleapis.com/auth/bigquery https://www.googleapis.com/auth/cloud-platform.read-only",
        "aud": token_uri,
        "iat": now,
        "exp": now + 3600
    });
    let payload = b64url_encode(claims.to_string().as_bytes());
    let signing_input = format!("{}.{}", header, payload);
    let (sig, _) = sign_rs256_pem_windows(private_key, &signing_input)?;
    let assertion = format!("{}.{}", signing_input, sig);

    // Exchange JWT for OAuth2 access_token via HTTPS POST
    let parsed_url =
        url::Url::parse(token_uri).map_err(|e| format!("Invalid GCP token_uri: {}", e))?;
    let host = parsed_url
        .host_str()
        .ok_or("GCP token_uri missing host")?
        .to_string();
    let port = parsed_url.port_or_known_default().unwrap_or(443);
    let path = parsed_url.path();
    let form_body = format!(
        "grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer&assertion={}",
        assertion
    );

    let sock = format!("{}:{}", host, port)
        .to_socket_addrs()
        .map_err(|e| format!("DNS error for {}: {}", host, e))?
        .next()
        .ok_or_else(|| format!("Cannot resolve {}", host))?;
    let tcp = TcpStream::connect_timeout(&sock, Duration::from_secs(10))
        .map_err(|e| format!("GCP OAuth connect failed: {}", e))?;
    let _ = tcp.set_read_timeout(Some(Duration::from_secs(12)));
    let _ = tcp.set_write_timeout(Some(Duration::from_secs(10)));
    let connector = native_tls::TlsConnector::new()
        .map_err(|e| format!("TLS error for GCP OAuth: {}", e))?;
    let mut tls = connector
        .connect(&host, tcp)
        .map_err(|e| format!("TLS handshake failed for GCP OAuth: {}", e))?;

    let req = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{}",
        path,
        host,
        form_body.len(),
        form_body
    );
    tls.write_all(req.as_bytes())
        .map_err(|e| format!("GCP OAuth write failed: {}", e))?;
    let mut resp_bytes = Vec::new();
    tls.read_to_end(&mut resp_bytes)
        .map_err(|e| format!("GCP OAuth read failed: {}", e))?;

    let resp_json = parse_http_json_response(&resp_bytes, "GCP OAuth")?;
    resp_json
        .get("access_token")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| format!("GCP OAuth response missing access_token: {}", resp_json))
}

/// Generates a Snowflake Key-Pair RS256 JWT from an RSA PKCS#8 `.p8` private key file.
pub fn generate_snowflake_keypair_jwt(
    account_host: &str,
    username: &str,
    p8_key_path: &str,
) -> Result<String, String> {
    let pem = std::fs::read_to_string(p8_key_path)
        .map_err(|e| format!("Failed to read Snowflake private key '{}': {}", p8_key_path, e))?;
    // Account identifier is the first DNS label of `<account>.snowflakecomputing.com` (uppercased)
    let account = account_host
        .trim()
        .split('.')
        .next()
        .unwrap_or(account_host)
        .to_uppercase();
    let user = username.trim().to_uppercase();
    if account.is_empty() || user.is_empty() {
        return Err("Snowflake Key-Pair JWT requires both Account Host and Username.".into());
    }

    // First compute fingerprint via signing a tiny probe, or compute exact JWT directly
    let (_, fp) = sign_rs256_pem_windows(&pem, "probe")?;
    if fp.is_empty() {
        return Err("Could not compute RSA public key fingerprint from `.p8` key.".into());
    }
    let qualified_user = format!("{}.{}", account, user);
    let issuer = format!("{}.SHA256:{}", qualified_user, fp);
    let now = chrono::Utc::now().timestamp();

    let header = b64url_encode(br#"{"alg":"RS256","typ":"JWT"}"#);
    let claims = serde_json::json!({
        "iss": issuer,
        "sub": qualified_user,
        "iat": now,
        "exp": now + 3500
    });
    let payload = b64url_encode(claims.to_string().as_bytes());
    let signing_input = format!("{}.{}", header, payload);
    let (sig, _) = sign_rs256_pem_windows(&pem, &signing_input)?;
    Ok(format!("{}.{}", signing_input, sig))
}

// ==================== INTERACTIVE BROWSER OAUTH 2.0 PKCE SSO ====================

fn generate_pkce_pair() -> (String, String, String) {
    let nanos = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0);
    let pid = std::process::id();
    let seed_a = format!("da-pkce-a-{}-{}-{:p}", nanos, pid, &nanos as *const i64);
    let seed_b = format!("da-pkce-b-{}-{}-state", nanos.wrapping_mul(31), pid);
    let mut verifier_bytes = Vec::with_capacity(48);
    verifier_bytes.extend_from_slice(&Sha256::digest(seed_a.as_bytes()));
    verifier_bytes.extend_from_slice(&Sha256::digest(seed_b.as_bytes())[..16]);
    let verifier = b64url_encode(&verifier_bytes);
    let challenge = b64url_encode(&Sha256::digest(verifier.as_bytes()));
    let state = b64url_encode(&Sha256::digest(seed_b.as_bytes())[..18]);
    (verifier, challenge, state)
}

fn open_system_browser(url: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        let mut cmd = Command::new("cmd");
        cmd.args(["/C", "start", "", url]);
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.spawn()
            .map_err(|e| format!("Failed to open browser: {}", e))?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(url)
            .spawn()
            .map_err(|e| format!("Failed to open browser: {}", e))?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map_err(|e| format!("Failed to open browser: {}", e))?;
        Ok(())
    }
}

fn parse_oauth_callback_query(http_request_line: &str) -> HashMap<String, String> {
    let mut params = HashMap::new();
    let target = http_request_line
        .split_whitespace()
        .nth(1)
        .unwrap_or("");
    let Some((_, query)) = target.split_once('?') else {
        return params;
    };
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            let decoded_k = url_percent_decode(k);
            let decoded_v = url_percent_decode(v);
            params.insert(decoded_k, decoded_v);
        }
    }
    params
}

fn url_percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn https_post_form(token_url: &str, form_body: &str, label: &str) -> Result<serde_json::Value, String> {
    let parsed = url::Url::parse(token_url)
        .map_err(|e| format!("Invalid {} URL: {}", label, e))?;
    let host = parsed
        .host_str()
        .ok_or_else(|| format!("{} URL missing host", label))?
        .to_string();
    let port = parsed.port_or_known_default().unwrap_or(443);
    let path = parsed.path().to_string();

    let sock = format!("{}:{}", host, port)
        .to_socket_addrs()
        .map_err(|e| format!("DNS error for {}: {}", host, e))?
        .next()
        .ok_or_else(|| format!("Cannot resolve {}", host))?;
    let tcp = TcpStream::connect_timeout(&sock, Duration::from_secs(12))
        .map_err(|e| format!("{} TCP connect failed: {}", label, e))?;
    let _ = tcp.set_read_timeout(Some(Duration::from_secs(12)));
    let _ = tcp.set_write_timeout(Some(Duration::from_secs(10)));
    let connector = native_tls::TlsConnector::new()
        .map_err(|e| format!("TLS init error for {}: {}", label, e))?;
    let mut tls = connector
        .connect(&host, tcp)
        .map_err(|e| format!("TLS handshake failed for {}: {}", label, e))?;

    let req = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{}",
        path,
        host,
        form_body.len(),
        form_body
    );
    tls.write_all(req.as_bytes())
        .map_err(|e| format!("{} write failed: {}", label, e))?;
    let mut resp_bytes = Vec::new();
    tls.read_to_end(&mut resp_bytes)
        .map_err(|e| format!("{} read failed: {}", label, e))?;
    parse_http_json_response(&resp_bytes, label)
}

/// Runs an interactive OAuth 2.0 PKCE (`S256`) browser sign-in flow using a loopback
/// `http://localhost:<port>/callback` listener.
///
/// Supports:
/// - **Microsoft Entra ID (Azure AD)**: Azure SQL, SQL Server, PostgreSQL, MySQL
/// - **Google Cloud / BigQuery**: Uses `gcloud auth print-access-token` or browser OAuth PKCE
/// - **Snowflake**: OAuth2 PKCE against `https://<account>.snowflakecomputing.com/oauth/authorize`
pub fn run_interactive_browser_oauth(profile: &ConnectionProfile) -> Result<String, String> {
    // BigQuery fast path: if gcloud CLI is already authenticated, grab fresh token directly
    if profile.engine == EngineKind::BigQuery && profile.auth.azure_tenant_id.trim().is_empty() {
        let mut cmd = if cfg!(windows) {
            let mut c = Command::new("cmd");
            c.args(["/C", "gcloud", "auth", "print-access-token"]);
            c
        } else {
            let mut c = Command::new("gcloud");
            c.args(["auth", "print-access-token"]);
            c
        };
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        if let Ok(out) = cmd.output() {
            if out.status.success() {
                let tok = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !tok.is_empty() {
                    return Ok(tok);
                }
            }
        }
    }

    let listener = std::net::TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("Failed to bind localhost OAuth callback listener: {}", e))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("Failed reading OAuth listener port: {}", e))?
        .port();
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("Failed configuring OAuth listener: {}", e))?;

    let redirect_uri = format!("http://localhost:{}", port);
    let (verifier, challenge, expected_state) = generate_pkce_pair();

    let (auth_url, token_url, client_id, scope) = match profile.engine {
        EngineKind::BigQuery => {
            let cid = profile.auth.azure_tenant_id.trim();
            if cid.is_empty() {
                return Err(
                    "For BigQuery Browser SSO, either sign in with `gcloud auth login` or enter a Google OAuth Client ID in the Tenant / Client ID field (or use Service Account JSON)."
                        .into(),
                );
            }
            (
                "https://accounts.google.com/o/oauth2/v2/auth".to_string(),
                "https://oauth2.googleapis.com/token".to_string(),
                cid.to_string(),
                "https://www.googleapis.com/auth/bigquery".to_string(),
            )
        }
        EngineKind::Snowflake => {
            let host = profile.host.trim().trim_end_matches('/');
            let cid = if profile.auth.azure_tenant_id.trim().is_empty() {
                "DATAANVIL_LOCAL_CLIENT"
            } else {
                profile.auth.azure_tenant_id.trim()
            };
            (
                format!("https://{}/oauth/authorize", host),
                format!("https://{}/oauth/token-request", host),
                cid.to_string(),
                "session:role-any".to_string(),
            )
        }
        _ => {
            // Microsoft Entra ID (Azure AD) for SQL Server, Azure SQL, PostgreSQL, MySQL
            let tenant = if profile.auth.azure_tenant_id.trim().is_empty() {
                "organizations"
            } else {
                profile.auth.azure_tenant_id.trim()
            };
            let resource = if !profile.auth.azure_resource.trim().is_empty() {
                profile.auth.azure_resource.trim().trim_end_matches('/')
            } else if profile.engine.is_tds_wire() {
                "https://database.windows.net"
            } else {
                "https://ossrdbms-aad.database.windows.net"
            };
            (
                format!(
                    "https://login.microsoftonline.com/{}/oauth2/v2.0/authorize",
                    tenant
                ),
                format!(
                    "https://login.microsoftonline.com/{}/oauth2/v2.0/token",
                    tenant
                ),
                // Well-known Microsoft Azure CLI public client ID supporting http://localhost redirects
                "04b07795-8ddb-461a-bbee-02f9e1bf7b46".to_string(),
                format!("{}/.default offline_access", resource),
            )
        }
    };

    let full_auth_url = format!(
        "{}?client_id={}&response_type=code&redirect_uri={}&response_mode=query&scope={}&state={}&code_challenge={}&code_challenge_method=S256",
        auth_url,
        aws_percent_encode(&client_id),
        aws_percent_encode(&redirect_uri),
        aws_percent_encode(&scope),
        aws_percent_encode(&expected_state),
        aws_percent_encode(&challenge),
    );

    open_system_browser(&full_auth_url)?;

    let deadline = std::time::Instant::now() + Duration::from_secs(120);
    let mut auth_code: Option<String> = None;

    while std::time::Instant::now() < deadline {
        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut buf = [0u8; 8192];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req_str = String::from_utf8_lossy(&buf[..n]);
                let first_line = req_str.lines().next().unwrap_or("");
                let params = parse_oauth_callback_query(first_line);

                if let Some(err) = params.get("error") {
                    let desc = params
                        .get("error_description")
                        .cloned()
                        .unwrap_or_default();
                    let html = format!(
                        "<html><body style='font-family:sans-serif;background:#141923;color:#e6edf3;padding:40px'><h2>DataAnvil Sign-In Failed</h2><p>{}: {}</p></body></html>",
                        err, desc
                    );
                    let _ = stream.write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            html.len(),
                            html
                        )
                        .as_bytes(),
                    );
                    return Err(format!("OAuth sign-in declined: {} ({})", err, desc));
                }

                if let Some(code) = params.get("code") {
                    let got_state = params.get("state").map(String::as_str).unwrap_or("");
                    if got_state != expected_state {
                        return Err("OAuth state mismatch (CSRF protection). Please retry.".into());
                    }
                    let html = "<html><body style='font-family:sans-serif;background:#141923;color:#e6edf3;padding:40px'><h2 style='color:#38bdf8'>DataAnvil Sign-In Complete</h2><p>Access token received. You can safely close this tab and return to DataAnvil.</p></body></html>";
                    let _ = stream.write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            html.len(),
                            html
                        )
                        .as_bytes(),
                    );
                    auth_code = Some(code.clone());
                    break;
                }
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(120));
            }
            Err(e) => {
                return Err(format!("OAuth localhost listener error: {}", e));
            }
        }
    }

    let code = auth_code.ok_or_else(|| {
        "Interactive browser sign-in timed out after 120 seconds. Please try again.".to_string()
    })?;

    let form_body = format!(
        "grant_type=authorization_code&client_id={}&code={}&redirect_uri={}&code_verifier={}&scope={}",
        aws_percent_encode(&client_id),
        aws_percent_encode(&code),
        aws_percent_encode(&redirect_uri),
        aws_percent_encode(&verifier),
        aws_percent_encode(&scope),
    );
    let resp = https_post_form(&token_url, &form_body, "OAuth Token Exchange")?;
    resp.get("access_token")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| format!("OAuth token exchange response missing access_token: {}", resp))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_aws_rds_iam_sigv4_token() {
        let creds = ResolvedAwsCreds {
            access_key_id: "AKIAIOSFODNN7EXAMPLE".into(),
            secret_access_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into(),
            session_token: Some("AQoDYXdzEJr".into()),
            region: "us-east-1".into(),
        };
        let dt = chrono::DateTime::parse_from_rfc3339("2026-11-29T10:00:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc);
        let tok = generate_aws_rds_iam_token("mydb.abc.us-east-1.rds.amazonaws.com", 5432, "iam_user", &creds, dt);
        assert!(tok.starts_with("mydb.abc.us-east-1.rds.amazonaws.com:5432/?"));
        assert!(tok.contains("Action=connect"));
        assert!(tok.contains("DBUser=iam_user"));
        assert!(tok.contains("X-Amz-Algorithm=AWS4-HMAC-SHA256"));
        assert!(tok.contains("X-Amz-Security-Token=AQoDYXdzEJr"));
        assert!(tok.contains("X-Amz-Signature="));
    }

    #[test]
    fn parses_aws_ini_credentials_sections() {
        let ini = r#"
[default]
aws_access_key_id = AKIA111
aws_secret_access_key = SECRET111

[prod]
aws_access_key_id = AKIA222
aws_secret_access_key = SECRET222
aws_session_token = TOK222
"#;
        let prod = parse_ini_section(ini, "prod");
        assert_eq!(prod.get("aws_access_key_id").map(String::as_str), Some("AKIA222"));
        assert_eq!(prod.get("aws_session_token").map(String::as_str), Some("TOK222"));
    }

    #[test]
    fn splits_multi_certificate_pem_bundles() {
        let pem = "-----BEGIN CERTIFICATE-----\nAAA\n-----END CERTIFICATE-----\n\n-----BEGIN CERTIFICATE-----\nBBB\n-----END CERTIFICATE-----";
        let blocks = split_pem_blocks(pem, "CERTIFICATE");
        assert_eq!(blocks.len(), 2);
        assert!(blocks[0].contains("AAA"));
        assert!(blocks[1].contains("BBB"));
    }

    #[test]
    fn generates_pkce_s256_and_parses_oauth_callback() {
        let (verifier, challenge, state) = generate_pkce_pair();
        assert!(verifier.len() >= 43);
        assert_eq!(challenge, b64url_encode(&Sha256::digest(verifier.as_bytes())));
        assert!(!state.is_empty());

        let params = parse_oauth_callback_query(
            "GET /?code=abc%2B123&state=xyz_99&session_state=ok HTTP/1.1",
        );
        assert_eq!(params.get("code").map(String::as_str), Some("abc+123"));
        assert_eq!(params.get("state").map(String::as_str), Some("xyz_99"));
    }
}
