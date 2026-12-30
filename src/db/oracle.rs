// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

//! Native pure-Rust Oracle Database driver (`oracle-thin`, zero OCI / Instant Client needed).
//!
//! Supports Oracle **11g (11.2), 12c, 18c, 19c, 21c, and 23c/23ai** over TCP/TCPS with:
//! - Service Name (`FREEPDB1`, `ORCLPDB1`), legacy SID (`ORCL`, `XE`), TNS Descriptor (`(DESCRIPTION=...)`),
//!   and `tnsnames.ora` alias resolution (`TNS_ADMIN` / Wallet directory)
//! - Administrative privileges (`SYSDBA`, `SYSOPER`, `SYSBACKUP`, `SYSDG`, `SYSKM`, `SYSASM`, `SYSRAC`)
//! - Proxy users (`proxy_user[target_user]`), DRCP pooled servers (`SERVER=POOLED`)
//! - Multi-host failover (`multi_hosts`)
//! - TCPS / TLS with public roots, custom Root CA / `ewallet.pem`, and optional self-signed trust
//! - JDBC-style lazy metadata discovery (`ALL_USERS` -> `ALL_TABLES`/`ALL_VIEWS` -> `ALL_TAB_COLUMNS`)

use crate::models::{
    CellValue, ColumnMeta, ConnectionProfile, IndexMeta, OracleConnectKind, OraclePrivilege,
    QueryResult, SchemaGraph, SslMode, TableMeta,
};
use oracle_thin::{
    Config, Connection, Privilege, ServiceMethod, Tags, TlsConfig, Value as OraVal,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedTnsEndpoint {
    pub host: String,
    pub port: u16,
    pub failover_endpoints: Vec<(String, u16)>,
    pub protocol_tcps: bool,
    pub service_name: Option<String>,
    pub sid: Option<String>,
    pub pooled: bool,
}

/// Parses an Oracle TNS descriptor like:
/// `(DESCRIPTION=(ADDRESS=(PROTOCOL=TCPS)(HOST=db.example.com)(PORT=2484))(CONNECT_DATA=(SERVICE_NAME=FREEPDB1)))`
/// (tolerates optional spaces around `=` and extracts multi-address RAC `ADDRESS_LIST` failover hosts).
pub fn parse_tns_descriptor(desc: &str) -> Option<ParsedTnsEndpoint> {
    let extract_all = |key: &str| -> Vec<String> {
        let key_u = key.to_ascii_uppercase();
        let bytes = desc.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'(' {
                let rest = &desc[i + 1..];
                if let Some(close) = rest.find(')') {
                    let inside = rest[..close].trim();
                    if let Some((k, v)) = inside.split_once('=') {
                        if k.trim().eq_ignore_ascii_case(&key_u) {
                            let val = v.trim();
                            if !val.is_empty() && !val.starts_with('(') {
                                out.push(val.to_string());
                            }
                        }
                    }
                }
            }
            i += 1;
        }
        out
    };
    let extract = |key: &str| -> Option<String> { extract_all(key).into_iter().next() };

    let hosts = extract_all("HOST");
    let ports = extract_all("PORT");
    let host = hosts.first()?.clone();
    let port: u16 = ports
        .first()
        .and_then(|p| p.parse().ok())
        .unwrap_or(1521);
    let mut failover_endpoints = Vec::new();
    for (idx, h) in hosts.iter().enumerate().skip(1) {
        let p = ports
            .get(idx)
            .and_then(|ps| ps.parse().ok())
            .unwrap_or(port);
        failover_endpoints.push((h.clone(), p));
    }
    let protocol_tcps = extract("PROTOCOL")
        .map(|p| p.eq_ignore_ascii_case("TCPS"))
        .unwrap_or(false);
    let service_name = extract("SERVICE_NAME");
    let sid = extract("SID");
    let pooled = extract("SERVER")
        .map(|s| s.eq_ignore_ascii_case("POOLED"))
        .unwrap_or(false);

    if service_name.is_none() && sid.is_none() {
        return None;
    }

    Some(ParsedTnsEndpoint {
        host,
        port,
        failover_endpoints,
        protocol_tcps,
        service_name,
        sid,
        pooled,
    })
}

/// Extracts an Oracle Cloud `Wallet_*.zip` archive into `%APPDATA%\DataAnvil\wallets\<profile_id>\`
/// using the OS built-in `tar` (`bsdtar` on Windows 10/11, macOS, Linux) with `Expand-Archive` / `unzip` fallback.
/// Returns the extracted directory path (which contains `tnsnames.ora`, `ewallet.pem`, `cwallet.sso`, etc.).
pub fn extract_oracle_wallet_zip(zip_path: &str, profile_id: &str) -> Result<PathBuf, String> {
    let zip = Path::new(zip_path.trim());
    if !zip.exists() {
        return Err(format!("Oracle Wallet zip not found: {}", zip_path));
    }
    let safe_id: String = profile_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    let folder = if safe_id.is_empty() { "default" } else { &safe_id };
    let dest = crate::connections::config_dir().join("wallets").join(folder);
    std::fs::create_dir_all(&dest)
        .map_err(|e| format!("Failed to create wallet directory {}: {}", dest.display(), e))?;

    let mut cmd = std::process::Command::new("tar");
    cmd.arg("-xf").arg(zip).arg("-C").arg(&dest);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let tar_ok = cmd.status().map(|s| s.success()).unwrap_or(false);
    if !tar_ok {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let script = format!(
                "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
                zip.to_string_lossy().replace('\'', "''"),
                dest.to_string_lossy().replace('\'', "''")
            );
            let ok = std::process::Command::new("powershell")
                .args(["-NoProfile", "-Command", &script])
                .creation_flags(0x0800_0000)
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if !ok {
                return Err(format!(
                    "Failed to extract Oracle Wallet '{}'. Extract it manually and select the folder.",
                    zip_path
                ));
            }
        }
        #[cfg(not(windows))]
        {
            let ok = std::process::Command::new("unzip")
                .args(["-o"])
                .arg(zip)
                .arg("-d")
                .arg(&dest)
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if !ok {
                return Err(format!(
                    "Failed to extract Oracle Wallet '{}'. Extract it manually and select the folder.",
                    zip_path
                ));
            }
        }
    }

    Ok(dest)
}

/// Resolves a `tns_admin_path` that may point to either a directory or a `Wallet_*.zip` archive.
fn resolve_tns_admin_dir(profile: &ConnectionProfile) -> Option<String> {
    let raw = profile.auth.tns_admin_path.trim();
    if raw.is_empty() {
        return None;
    }
    if raw.to_ascii_lowercase().ends_with(".zip") {
        extract_oracle_wallet_zip(raw, &profile.id)
            .ok()
            .map(|p| p.to_string_lossy().to_string())
    } else {
        Some(raw.to_string())
    }
}

/// Returns all alias names found inside `tnsnames.ora` (checks custom `TNS_ADMIN`, env `TNS_ADMIN`, `ORACLE_HOME`).
pub fn list_tnsnames_aliases(tns_admin_dir: Option<&str>) -> Vec<String> {
    let mut candidate_dirs: Vec<PathBuf> = Vec::new();
    if let Some(d) = tns_admin_dir {
        if !d.trim().is_empty() {
            candidate_dirs.push(PathBuf::from(d.trim()));
        }
    }
    if let Ok(env_d) = std::env::var("TNS_ADMIN") {
        if !env_d.trim().is_empty() {
            candidate_dirs.push(PathBuf::from(env_d.trim()));
        }
    }
    if let Ok(oh) = std::env::var("ORACLE_HOME") {
        if !oh.trim().is_empty() {
            candidate_dirs.push(Path::new(oh.trim()).join("network").join("admin"));
        }
    }
    let mut aliases = Vec::new();
    for dir in candidate_dirs {
        let Ok(content) = std::fs::read_to_string(dir.join("tnsnames.ora")) else {
            continue;
        };
        for raw in content.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('(') {
                continue;
            }
            if let Some((lhs, _)) = line.split_once('=') {
                for a in lhs.split(',') {
                    let t = a.trim();
                    if !t.is_empty() && !aliases.iter().any(|x: &String| x.eq_ignore_ascii_case(t)) {
                        aliases.push(t.to_string());
                    }
                }
            }
        }
    }
    aliases.sort();
    aliases
}

/// Detects Oracle PL/SQL blocks & DDL bodies that MUST retain their trailing semicolon (`;`).
pub fn is_plsql_block(sql: &str) -> bool {
    let mut lines = sql.lines().map(str::trim);
    let first_code = lines
        .find(|l| !l.is_empty() && !l.starts_with("--"))
        .unwrap_or("")
        .to_ascii_uppercase();
    if first_code.starts_with("BEGIN") || first_code.starts_with("DECLARE") {
        return true;
    }
    if first_code.starts_with("CREATE ") {
        let rest = first_code.replace("OR REPLACE ", "");
        let rest = rest.trim_start_matches("CREATE ").trim_start();
        for kw in [
            "PROCEDURE",
            "FUNCTION",
            "TRIGGER",
            "PACKAGE",
            "TYPE BODY",
            "EDITIONABLE PROCEDURE",
            "EDITIONABLE FUNCTION",
            "EDITIONABLE TRIGGER",
            "EDITIONABLE PACKAGE",
        ] {
            if rest.starts_with(kw) {
                return true;
            }
        }
    }
    false
}

/// Looks up an alias inside a `tnsnames.ora` file and returns its raw descriptor block.
pub fn lookup_tnsnames_alias(alias: &str, tns_admin_dir: Option<&str>) -> Option<String> {
    let target = alias.trim().to_ascii_lowercase();
    if target.is_empty() {
        return None;
    }
    let mut candidate_dirs: Vec<PathBuf> = Vec::new();
    if let Some(d) = tns_admin_dir {
        if !d.trim().is_empty() {
            candidate_dirs.push(PathBuf::from(d.trim()));
        }
    }
    if let Ok(env_d) = std::env::var("TNS_ADMIN") {
        if !env_d.trim().is_empty() {
            candidate_dirs.push(PathBuf::from(env_d.trim()));
        }
    }
    if let Ok(oh) = std::env::var("ORACLE_HOME") {
        if !oh.trim().is_empty() {
            candidate_dirs.push(Path::new(oh.trim()).join("network").join("admin"));
        }
    }

    for dir in candidate_dirs {
        let file = dir.join("tnsnames.ora");
        let Ok(content) = std::fs::read_to_string(&file) else {
            continue;
        };
        if let Some(desc) = extract_alias_from_tnsnames(&content, &target) {
            return Some(desc);
        }
    }
    None
}

fn extract_alias_from_tnsnames(content: &str, target_lower: &str) -> Option<String> {
    let mut lines = content.lines().peekable();
    while let Some(raw) = lines.next() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // Alias entries begin without leading '(' and contain '='
        if !line.starts_with('(') {
            if let Some((lhs, rhs)) = line.split_once('=') {
                let matches = lhs
                    .split(',')
                    .any(|a| a.trim().eq_ignore_ascii_case(target_lower));
                if matches {
                    let mut buf = rhs.trim().to_string();
                    let mut seen_open = buf.contains('(');
                    let mut depth = buf.chars().filter(|&c| c == '(').count() as i32
                        - buf.chars().filter(|&c| c == ')').count() as i32;
                    while !seen_open || depth > 0 {
                        let Some(next) = lines.next() else {
                            break;
                        };
                        let nt = next.trim();
                        if nt.is_empty() || nt.starts_with('#') {
                            continue;
                        }
                        if nt.contains('(') {
                            seen_open = true;
                        }
                        buf.push(' ');
                        buf.push_str(nt);
                        depth += nt.chars().filter(|&c| c == '(').count() as i32
                            - nt.chars().filter(|&c| c == ')').count() as i32;
                    }
                    return Some(buf);
                }
            }
        }
    }
    None
}

/// Custom `rustls` certificate verifier used only when user enables "Trust self-signed server cert"
/// with `SslMode::Prefer` or `SslMode::Require` on Oracle TCPS.
#[derive(Debug)]
struct AcceptAnyOracleCert(Arc<oracle_thin::rustls::crypto::CryptoProvider>);

impl oracle_thin::rustls::client::danger::ServerCertVerifier for AcceptAnyOracleCert {
    fn verify_server_cert(
        &self,
        _end_entity: &oracle_thin::rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[oracle_thin::rustls::pki_types::CertificateDer<'_>],
        _server_name: &oracle_thin::rustls::pki_types::ServerName<'_>,
        _ocsp_response: &[u8],
        _now: oracle_thin::rustls::pki_types::UnixTime,
    ) -> Result<oracle_thin::rustls::client::danger::ServerCertVerified, oracle_thin::rustls::Error>
    {
        Ok(oracle_thin::rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &oracle_thin::rustls::pki_types::CertificateDer<'_>,
        dss: &oracle_thin::rustls::DigitallySignedStruct,
    ) -> Result<oracle_thin::rustls::client::danger::HandshakeSignatureValid, oracle_thin::rustls::Error>
    {
        oracle_thin::rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &oracle_thin::rustls::pki_types::CertificateDer<'_>,
        dss: &oracle_thin::rustls::DigitallySignedStruct,
    ) -> Result<oracle_thin::rustls::client::danger::HandshakeSignatureValid, oracle_thin::rustls::Error>
    {
        oracle_thin::rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<oracle_thin::rustls::SignatureScheme> {
        self.0
            .signature_verification_algorithms
            .supported_schemes()
    }
}

fn build_oracle_tls_config(profile: &ConnectionProfile, resolved_tns_dir: Option<&str>) -> Result<TlsConfig, String> {
    let ca_path = profile.auth.ca_cert_path.trim();
    let wallet_pem = resolved_tns_dir.and_then(|dir| {
        let p = Path::new(dir).join("ewallet.pem");
        p.exists().then(|| p.to_string_lossy().to_string())
    });

    if !ca_path.is_empty() {
        return TlsConfig::from_pem_file(ca_path).map_err(|e| e.to_string());
    }
    if let Some(wp) = wallet_pem {
        return TlsConfig::from_pem_file(&wp).map_err(|e| e.to_string());
    }
    if profile.trust_server_cert && profile.ssl_mode != SslMode::VerifyCa {
        #[allow(deprecated)]
        let provider = Arc::new(oracle_thin::rustls::crypto::ring::default_provider());
        let cfg = oracle_thin::rustls::ClientConfig::builder_with_provider(Arc::clone(&provider))
            .with_safe_default_protocol_versions()
            .map_err(|e| format!("Oracle TLS config error: {}", e))?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AcceptAnyOracleCert(provider)))
            .with_no_client_auth();
        return Ok(TlsConfig::from_rustls(Arc::new(cfg)));
    }
    TlsConfig::new().map_err(|e| e.to_string())
}

fn map_privilege(priv_kind: OraclePrivilege) -> Option<Privilege> {
    match priv_kind {
        OraclePrivilege::Default => None,
        OraclePrivilege::SysDba => Some(Privilege::SysDba),
        OraclePrivilege::SysOper => Some(Privilege::SysOper),
        OraclePrivilege::SysAsm => Some(Privilege::SysAsm),
        OraclePrivilege::SysBackup => Some(Privilege::SysBackup),
        OraclePrivilege::SysDg => Some(Privilege::SysDg),
        OraclePrivilege::SysKm => Some(Privilege::SysKm),
        OraclePrivilege::SysRac => Some(Privilege::SysRac),
    }
}

/// Parses proxy syntax `proxy_user[target_user]` cleanly.
fn split_proxy_user(user: &str, explicit_proxy: &str) -> (String, Option<String>) {
    if !explicit_proxy.trim().is_empty() {
        return (user.trim().to_string(), Some(explicit_proxy.trim().to_string()));
    }
    let trimmed = user.trim();
    if let (Some(open), Some(close)) = (trimmed.find('['), trimmed.rfind(']')) {
        if close > open + 1 {
            let proxy = trimmed[..open].trim().to_string();
            let target = trimmed[open + 1..close].trim().to_string();
            return (proxy, Some(target));
        }
    }
    (trimmed.to_string(), None)
}

/// Live native pure-Rust Oracle session (`11g`–`23ai`).
pub struct OracleSession {
    conn: Connection,
    username: String,
    default_schema: String,
    service_label: String,
}

impl OracleSession {
    pub async fn connect(
        profile: &ConnectionProfile,
        host_override: Option<&str>,
        port_override: Option<u16>,
    ) -> Result<Self, String> {
        let mut target_host = host_override.unwrap_or(&profile.host).trim().to_string();
        let mut target_port = port_override.unwrap_or(profile.port);
        let mut force_tcps = matches!(profile.ssl_mode, SslMode::Require | SslMode::VerifyCa)
            || target_port == 2484
            || !profile.auth.ca_cert_path.trim().is_empty();
        let mut service_name = profile.database.trim().to_string();
        let mut is_sid = profile.auth.oracle_connect_kind == OracleConnectKind::Sid;
        let mut pooled = !profile.auth.oracle_drcp_class.trim().is_empty();

        // Auto-extract Oracle Cloud Wallet `.zip` if given directly in `tns_admin_path`
        let resolved_tns_dir = resolve_tns_admin_dir(profile);
        if resolved_tns_dir.as_deref().is_some_and(|d| Path::new(d).join("ewallet.pem").exists()) {
            force_tcps = true;
        }

        // Resolve TNS Descriptor or tnsnames.ora alias if provided
        let desc_candidate = match profile.auth.oracle_connect_kind {
            OracleConnectKind::TnsDescriptor => Some(profile.database.trim().to_string()),
            OracleConnectKind::TnsAlias => lookup_tnsnames_alias(
                profile.database.trim(),
                resolved_tns_dir.as_deref(),
            ),
            _ if profile.database.trim().starts_with('(') => {
                Some(profile.database.trim().to_string())
            }
            _ => None,
        };
        let mut tns_failover: Vec<(String, u16)> = Vec::new();
        if let Some(desc) = desc_candidate {
            if let Some(parsed) = parse_tns_descriptor(&desc) {
                if host_override.is_none() {
                    target_host = parsed.host;
                    target_port = parsed.port;
                    tns_failover = parsed.failover_endpoints;
                }
                if parsed.protocol_tcps {
                    force_tcps = true;
                }
                if parsed.pooled {
                    pooled = true;
                }
                if let Some(sn) = parsed.service_name {
                    service_name = sn;
                    is_sid = false;
                } else if let Some(sd) = parsed.sid {
                    service_name = sd;
                    is_sid = true;
                }
            } else {
                return Err(
                    "Could not parse Oracle TNS Descriptor / alias. Check `(DESCRIPTION=(ADDRESS=...)(CONNECT_DATA=...))` or `TNS_ADMIN` directory."
                        .into(),
                );
            }
        }

        if service_name.is_empty() {
            service_name = "FREEPDB1".into();
        }
        if target_port == 0 {
            target_port = if force_tcps { 2484 } else { 1521 };
        }

        // Build candidate host list for failover (`host_override` wins when SSH tunnel is active)
        let mut endpoints: Vec<(String, u16)> = vec![(target_host.clone(), target_port)];
        endpoints.extend(tns_failover);
        if host_override.is_none() && !profile.auth.multi_hosts.trim().is_empty() {
            for entry in profile.auth.multi_hosts.split(',') {
                let e = entry.trim();
                if e.is_empty() {
                    continue;
                }
                if let Some((h, p_str)) = e.rsplit_once(':') {
                    let p = p_str.trim().parse::<u16>().unwrap_or(target_port);
                    endpoints.push((h.trim().to_string(), p));
                } else {
                    endpoints.push((e.to_string(), target_port));
                }
            }
        }

        let (login_user, proxy_target) =
            split_proxy_user(&profile.username, &profile.auth.oracle_proxy_user);
        let timeout_secs = profile.query_timeout_secs.clamp(8, 30);

        let mut last_err = String::new();
        for (ep_host, ep_port) in endpoints {
            let mut cfg = Config::new(
                &ep_host,
                ep_port,
                &service_name,
                &login_user,
                &profile.password,
            )
            .connect_timeout(Duration::from_secs(timeout_secs))
            .inline_lobs(true);

            if is_sid {
                cfg.service = ServiceMethod::Sid(service_name.clone());
            }
            if let Some(priv_role) = map_privilege(profile.auth.oracle_privilege) {
                cfg = cfg.privilege(priv_role);
            }
            if let Some(target_user) = &proxy_target {
                cfg = cfg.act_for(target_user);
            }
            if pooled {
                let cls = if profile.auth.oracle_drcp_class.trim().is_empty() {
                    "DATAANVIL"
                } else {
                    profile.auth.oracle_drcp_class.trim()
                };
                cfg = cfg.shared(cls);
            }
            for (k, v) in &profile.auth.driver_properties {
                if !k.trim().is_empty() {
                    cfg = cfg.session(k.trim(), v.trim());
                }
            }
            if force_tcps {
                cfg = cfg.tls(build_oracle_tls_config(profile, resolved_tns_dir.as_deref())?);
            }

            match Connection::connect_with(cfg).await {
                Ok(conn) => {
                    let app_name = if profile.auth.application_name.trim().is_empty() {
                        "DataAnvil"
                    } else {
                        profile.auth.application_name.trim()
                    };
                    let _ = conn.tag(Tags::default().module(app_name)).await;
                    let default_schema = if !profile.auth.cloud_schema.trim().is_empty() {
                        profile.auth.cloud_schema.trim().to_uppercase()
                    } else if let Some(t) = &proxy_target {
                        t.to_uppercase()
                    } else {
                        login_user.to_uppercase()
                    };
                    return Ok(Self {
                        conn,
                        username: login_user.to_uppercase(),
                        default_schema,
                        service_label: service_name,
                    });
                }
                Err(e) => {
                    last_err = format!("Oracle connect failed ({}:{} / {}): {}", ep_host, ep_port, service_name, e);
                }
            }
        }

        Err(last_err)
    }

    pub async fn introspect(&self) -> Result<SchemaGraph, String> {
        let ver = self.conn.server_version();
        let server_version = format!("Oracle Database {}.{}.{}", ver[0], ver[1], ver[2]);

        // JDBC-style instant discovery: list visible schemas/owners (`ALL_USERS`) — zero table scan on connect!
        let mut schemas: Vec<String> = Vec::new();
        if let Ok(rows) = self
            .conn
            .query("SELECT username FROM all_users ORDER BY username", ())
            .await
        {
            for r in rows {
                if let Ok(u) = r.get::<String>(0) {
                    if !u.trim().is_empty() {
                        schemas.push(u);
                    }
                }
            }
        }
        if schemas.is_empty() && !self.default_schema.is_empty() {
            schemas.push(self.default_schema.clone());
        }

        // Eagerly load tables ONLY for the active/default schema so Explorer feels instant
        let tables = if !self.default_schema.is_empty() {
            self.list_schema_tables(&self.default_schema)
                .await
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        let _ = &self.username;
        Ok(SchemaGraph {
            database_name: self.service_label.clone(),
            server_version,
            databases: vec![self.service_label.clone()],
            schemas,
            catalog_schemas: Default::default(),
            tables,
            foreign_keys: Vec::new(),
            indexes: Vec::new(),
            triggers: Vec::new(),
        })
    }

    pub async fn list_schema_tables(&self, owner: &str) -> Result<Vec<TableMeta>, String> {
        let owner_u = owner.trim().to_uppercase();
        let mut out = Vec::new();

        // Tables with O(1) optimizer stats (`NUM_ROWS`)
        let tsql = format!(
            "SELECT table_name, num_rows FROM all_tables WHERE owner = '{}' ORDER BY table_name",
            owner_u.replace('\'', "''")
        );
        if let Ok(rows) = self.conn.query(&tsql, ()).await {
            for r in rows {
                let Ok(name) = r.get::<String>(0) else {
                    continue;
                };
                let row_count_estimate = r.get::<Option<i64>>(1).ok().flatten();
                out.push(TableMeta {
                    schema: owner_u.clone(),
                    name,
                    is_view: false,
                    row_count_estimate,
                    size_bytes: None,
                    columns: Vec::new(),
                    ddl: None,
                });
            }
        }

        // Views
        let vsql = format!(
            "SELECT view_name FROM all_views WHERE owner = '{}' ORDER BY view_name",
            owner_u.replace('\'', "''")
        );
        if let Ok(rows) = self.conn.query(&vsql, ()).await {
            for r in rows {
                if let Ok(name) = r.get::<String>(0) {
                    out.push(TableMeta {
                        schema: owner_u.clone(),
                        name,
                        is_view: true,
                        row_count_estimate: None,
                        size_bytes: None,
                        columns: Vec::new(),
                        ddl: None,
                    });
                }
            }
        }

        Ok(out)
    }

    pub async fn list_table_columns(
        &self,
        owner: &str,
        table: &str,
    ) -> Result<(Vec<ColumnMeta>, Vec<IndexMeta>), String> {
        let owner_u = if owner.trim().is_empty() {
            self.default_schema.clone()
        } else {
            owner.trim().to_uppercase()
        };
        let table_u = table.trim().to_uppercase();

        let mut pk_cols = std::collections::HashSet::new();
        let pk_sql = format!(
            "SELECT acc.column_name \
             FROM all_constraints ac \
             JOIN all_cons_columns acc ON ac.owner = acc.owner AND ac.constraint_name = acc.constraint_name \
             WHERE ac.constraint_type = 'P' AND ac.owner = '{}' AND ac.table_name = '{}'",
            owner_u.replace('\'', "''"),
            table_u.replace('\'', "''")
        );
        if let Ok(rows) = self.conn.query(&pk_sql, ()).await {
            for r in rows {
                if let Ok(c) = r.get::<String>(0) {
                    pk_cols.insert(c.to_uppercase());
                }
            }
        }

        let col_sql = format!(
            "SELECT column_name, data_type, nullable, data_default \
             FROM all_tab_columns \
             WHERE owner = '{}' AND table_name = '{}' \
             ORDER BY column_id",
            owner_u.replace('\'', "''"),
            table_u.replace('\'', "''")
        );
        let mut columns = Vec::new();
        let rows = self
            .conn
            .query(&col_sql, ())
            .await
            .map_err(|e| format!("Oracle column metadata error: {}", e))?;
        for r in rows {
            let Ok(name) = r.get::<String>(0) else {
                continue;
            };
            let data_type = r.get::<String>(1).unwrap_or_else(|_| "VARCHAR2".into());
            let nullable = r
                .get::<String>(2)
                .map(|s| s.eq_ignore_ascii_case("Y"))
                .unwrap_or(true);
            let default_value = r.get::<Option<String>>(3).ok().flatten();
            columns.push(ColumnMeta {
                is_primary_key: pk_cols.contains(&name.to_uppercase()),
                is_foreign_key: false,
                name,
                data_type,
                nullable,
                default_value,
            });
        }

        // Indexes (best-effort)
        let mut indexes = Vec::new();
        let idx_sql = format!(
            "SELECT ai.index_name, ai.uniqueness, aic.column_name \
             FROM all_indexes ai \
             JOIN all_ind_columns aic ON ai.owner = aic.index_owner AND ai.index_name = aic.index_name \
             WHERE ai.table_owner = '{}' AND ai.table_name = '{}' \
             ORDER BY ai.index_name, aic.column_position",
            owner_u.replace('\'', "''"),
            table_u.replace('\'', "''")
        );
        let mut by_idx: std::collections::BTreeMap<String, (bool, Vec<String>)> =
            std::collections::BTreeMap::new();
        if let Ok(rows) = self.conn.query(&idx_sql, ()).await {
            for r in rows {
                if let (Ok(iname), Ok(uniq), Ok(col)) = (
                    r.get::<String>(0),
                    r.get::<String>(1),
                    r.get::<String>(2),
                ) {
                    let entry = by_idx
                        .entry(iname)
                        .or_insert_with(|| (uniq.eq_ignore_ascii_case("UNIQUE"), Vec::new()));
                    entry.1.push(col);
                }
            }
        }
        for (iname, (is_unique, cols)) in by_idx {
            indexes.push(IndexMeta {
                name: iname,
                table_schema: owner_u.clone(),
                table_name: table_u.clone(),
                columns: cols,
                is_primary: false,
                is_unique,
                method: "BTREE".into(),
                definition: String::new(),
            });
        }

        Ok((columns, indexes))
    }

    /// Recovers the underlying `oracle-thin` TNS wire state after a cancelled or timed-out future
    /// so subsequent queries on the same session succeed without `Error::Closed`.
    pub async fn recover_cancelled(&self) {
        let _ = tokio::time::timeout(Duration::from_secs(3), self.conn.recover()).await;
    }

    pub async fn execute_query(
        &self,
        sql: &str,
        src_schema: Option<String>,
        src_table: Option<String>,
    ) -> Result<QueryResult, String> {
        if self.conn.is_closed() {
            self.recover_cancelled().await;
        }
        let started = Instant::now();
        let trimmed_raw = sql.trim().trim_end_matches('/').trim();
        let trimmed = if is_plsql_block(trimmed_raw) {
            if trimmed_raw.ends_with(';') {
                trimmed_raw.to_string()
            } else {
                format!("{};", trimmed_raw)
            }
        } else {
            trimmed_raw.trim_end_matches(';').trim().to_string()
        };
        let res = self
            .conn
            .execute(&trimmed, ())
            .await
            .map_err(|e| format!("Oracle SQL error: {}", e))?;

        let columns: Vec<String> = res.columns.iter().map(|c| c.name.clone()).collect();
        let mut rows: Vec<Vec<CellValue>> = Vec::with_capacity(res.rows.len());

        if !columns.is_empty() {
            let all_rows = if res.has_more_rows {
                let mut stream = res.into_rows(&self.conn);
                let mut extra = Vec::new();
                while let Ok(Some(r)) = stream.next().await {
                    extra.push(r);
                    if extra.len() >= 10_000 {
                        break;
                    }
                }
                extra
            } else {
                res.rows
            };
            for r in &all_rows {
                let mut out_row = Vec::with_capacity(columns.len());
                for val_res in r.values() {
                    let cell = match val_res.map(|vr| vr.to_value()) {
                        Ok(OraVal::Null) | Ok(OraVal::NullOf(_)) | Ok(OraVal::NullObject(_)) => {
                            CellValue::Null
                        }
                        Ok(OraVal::String(s)) => CellValue::Text(s),
                        Ok(OraVal::Boolean(b)) => CellValue::Bool(b),
                        Ok(OraVal::Integer(n)) => CellValue::Int(n),
                        Ok(OraVal::Float(f)) => CellValue::Float(f),
                        Ok(OraVal::Number(n)) => {
                            if let Some(i64v) = n.to_i64() {
                                CellValue::Int(i64v)
                            } else {
                                let f64v = n.to_f64();
                                if f64v.is_finite() {
                                    CellValue::Float(f64v)
                                } else {
                                    CellValue::Text(n.to_string())
                                }
                            }
                        }
                        Ok(OraVal::Bytes(b)) => CellValue::Text(format!("0x{} ({} B)", hex_prefix(&b, 8), b.len())),
                        Ok(OraVal::Date(d)) | Ok(OraVal::Timestamp(d)) => CellValue::Text(d.to_string()),
                        Ok(OraVal::Interval(iv)) => CellValue::Text(iv.to_string()),
                        Ok(OraVal::YearMonth(ym)) => CellValue::Text(ym.to_string()),
                        Ok(other) => CellValue::Text(format!("{:?}", other)),
                        Err(_) => CellValue::Null,
                    };
                    out_row.push(cell);
                }
                rows.push(out_row);
            }
            let message = format!("{} row(s) returned", rows.len());
            Ok(QueryResult {
                columns,
                rows,
                elapsed_ms: started.elapsed().as_millis() as u64,
                message,
                sql: sql.to_string(),
                source_schema: src_schema,
                source_table: src_table,
            })
        } else {
            let affected = res.rows_affected;
            if crate::db::is_mutating_sql(&trimmed) {
                let _ = self.conn.commit().await;
            }
            Ok(QueryResult {
                columns: Vec::new(),
                rows: Vec::new(),
                elapsed_ms: started.elapsed().as_millis() as u64,
                message: format!("{} row(s) affected", affected),
                sql: sql.to_string(),
                source_schema: None,
                source_table: None,
            })
        }
    }

    pub async fn fetch_table_stats(&self, owner: &str, table: &str) -> (Option<i64>, Option<i64>) {
        let owner_u = if owner.trim().is_empty() {
            self.default_schema.clone()
        } else {
            owner.trim().to_uppercase()
        };
        let sql = format!(
            "SELECT num_rows FROM all_tables WHERE owner = '{}' AND table_name = '{}'",
            owner_u.replace('\'', "''"),
            table.trim().to_uppercase().replace('\'', "''")
        );
        let rows_est = self
            .conn
            .query_opt(&sql, ())
            .await
            .ok()
            .flatten()
            .and_then(|r| r.get::<Option<i64>>(0).ok().flatten());
        (rows_est, None)
    }
}

fn hex_prefix(bytes: &[u8], max: usize) -> String {
    bytes
        .iter()
        .take(max)
        .map(|b| format!("{:02x}", b))
        .collect::<Vec<_>>()
        .join("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tns_descriptors_and_tnsnames() {
        let desc = "(DESCRIPTION=(ADDRESS=(PROTOCOL=TCPS)(HOST=adb.us-ashburn-1.oraclecloud.com)(PORT=1522))(CONNECT_DATA=(SERVICE_NAME=mydb_high.adb.oraclecloud.com)(SERVER=POOLED)))";
        let ep = parse_tns_descriptor(desc).expect("tns descriptor");
        assert_eq!(ep.host, "adb.us-ashburn-1.oraclecloud.com");
        assert_eq!(ep.port, 1522);
        assert!(ep.protocol_tcps);
        assert_eq!(ep.service_name.as_deref(), Some("mydb_high.adb.oraclecloud.com"));
        assert!(ep.pooled);

        let sid_desc = "(DESCRIPTION=(ADDRESS=(PROTOCOL=TCP)(HOST=legacy.corp)(PORT=1521))(CONNECT_DATA=(SID=ORCL11G)))";
        let sep = parse_tns_descriptor(sid_desc).expect("sid descriptor");
        assert_eq!(sep.sid.as_deref(), Some("ORCL11G"));
        assert!(!sep.protocol_tcps);

        let tnsnames = r#"
# Production Oracle 19c
PROD19C, PROD_ALIAS =
  (DESCRIPTION =
    (ADDRESS = (PROTOCOL = TCP)(HOST = ora19.corp)(PORT = 1521))
    (CONNECT_DATA =
      (SERVER = DEDICATED)
      (SERVICE_NAME = prod19pdb)
    )
  )
"#;
        let found = extract_alias_from_tnsnames(tnsnames, "prod_alias").expect("alias");
        let parsed = parse_tns_descriptor(&found).expect("parsed alias");
        assert_eq!(parsed.host, "ora19.corp");
        assert_eq!(parsed.service_name.as_deref(), Some("prod19pdb"));

        let (u, p) = split_proxy_user("app_proxy[hr_owner]", "");
        assert_eq!(u, "app_proxy");
        assert_eq!(p.as_deref(), Some("hr_owner"));

        assert!(is_plsql_block("BEGIN NULL; END;"));
        assert!(is_plsql_block("-- comment\nDECLARE x NUMBER; BEGIN x := 1; END;"));
        assert!(is_plsql_block("CREATE OR REPLACE PROCEDURE p AS BEGIN NULL; END;"));
        assert!(!is_plsql_block("SELECT * FROM dual;"));
        assert!(!is_plsql_block("CREATE TABLE t (id NUMBER);"));

        let rac = "(DESCRIPTION=(ADDRESS_LIST=(ADDRESS=(PROTOCOL=TCP)(HOST=rac1.corp)(PORT=1521))(ADDRESS=(PROTOCOL=TCP)(HOST=rac2.corp)(PORT=1522)))(CONNECT_DATA=(SERVICE_NAME=racsvc)))";
        let rep = parse_tns_descriptor(rac).expect("rac tns");
        assert_eq!(rep.host, "rac1.corp");
        assert_eq!(rep.failover_endpoints, vec![("rac2.corp".into(), 1522)]);
    }
}
