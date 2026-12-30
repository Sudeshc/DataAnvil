// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::db::auth::{build_tls_connector, resolve_mongodb_srv};
use crate::db::sql_to_nosql::{documents_to_query_result, parse_sql_select, to_mongo_filter};
use crate::models::{
    AuthMode, ColumnMeta, ConnectionProfile, IndexMeta, QueryResult, SchemaGraph, SslMode,
    TableMeta,
};
use base64::Engine as _;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Map, Value};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

type HmacSha256 = Hmac<Sha256>;

enum MongoStream {
    Plain(TcpStream),
    Tls(Box<native_tls::TlsStream<TcpStream>>),
}

impl MongoStream {
    fn write_all(&mut self, buf: &[u8]) -> Result<(), String> {
        match self {
            MongoStream::Plain(s) => s
                .write_all(buf)
                .map_err(|e| format!("MongoDB write error: {}", e)),
            MongoStream::Tls(s) => s
                .write_all(buf)
                .map_err(|e| format!("MongoDB TLS write error: {}", e)),
        }
    }

    fn read_exact(&mut self, buf: &mut [u8]) -> Result<(), String> {
        match self {
            MongoStream::Plain(s) => s
                .read_exact(buf)
                .map_err(|e| format!("MongoDB read error: {}", e)),
            MongoStream::Tls(s) => s
                .read_exact(buf)
                .map_err(|e| format!("MongoDB TLS read error: {}", e)),
        }
    }

    fn set_read_timeout(&self, dur: Option<Duration>) {
        match self {
            MongoStream::Plain(s) => {
                let _ = s.set_read_timeout(dur);
            }
            MongoStream::Tls(s) => {
                let _ = s.get_ref().set_read_timeout(dur);
            }
        }
    }
}

fn is_transport_error(err: &str) -> bool {
    err.contains("read error")
        || err.contains("write error")
        || err.contains("timed out")
        || err.contains("Unexpected MongoDB reply")
        || err.contains("Invalid MongoDB reply")
}

/// Native pure-Rust MongoDB & AWS DocumentDB client (`OP_MSG` + BSON + SCRAM-SHA-256/SHA-1 + TLS).
pub struct MongoClient {
    stream: MongoStream,
    database: String,
    explicit_database: Option<String>,
    is_documentdb: bool,
    req_id: i32,
}

impl MongoClient {
    pub fn connect(
        profile: &ConnectionProfile,
        host_override: Option<&str>,
        port_override: Option<u16>,
    ) -> Result<Self, String> {
        let mut srv_auth_source: Option<String> = None;
        let mut endpoints: Vec<(String, u16)> = Vec::new();
        let default_port = port_override.unwrap_or(profile.port).max(1);
        if profile.auth.use_srv && host_override.is_none() {
            let srv = resolve_mongodb_srv(&profile.host)?;
            srv_auth_source = srv.auth_source;
            endpoints.push((srv.host, srv.port));
        } else {
            let raw_host = host_override.unwrap_or(&profile.host).trim();
            for part in raw_host.split(',') {
                let p = part.trim();
                if p.is_empty() {
                    continue;
                }
                if let Some((h, ps)) = p.rsplit_once(':') {
                    endpoints.push((h.trim().to_string(), ps.trim().parse().unwrap_or(default_port)));
                } else {
                    endpoints.push((p.to_string(), default_port));
                }
            }
            if host_override.is_none() && !profile.auth.multi_hosts.trim().is_empty() {
                for part in profile.auth.multi_hosts.split(',') {
                    let p = part.trim();
                    if p.is_empty() {
                        continue;
                    }
                    if let Some((h, ps)) = p.rsplit_once(':') {
                        endpoints.push((h.trim().to_string(), ps.trim().parse().unwrap_or(default_port)));
                    } else {
                        endpoints.push((p.to_string(), default_port));
                    }
                }
            }
        }
        if endpoints.is_empty() {
            endpoints.push((profile.host.trim().to_string(), default_port));
        }

        let is_docdb = profile.engine == crate::models::EngineKind::DocumentDb;
        let use_tls = matches!(profile.ssl_mode, SslMode::Require | SslMode::VerifyCa)
            || (is_docdb && profile.ssl_mode != SslMode::Disable)
            || profile.auth.use_srv
            || profile.auth.mode == AuthMode::ClientCertMtls
            || !profile.auth.ca_cert_path.trim().is_empty();

        let mut connected_opt: Option<(MongoStream, String)> = None;
        let mut last_conn_err = String::new();
        for (ep_host, ep_port) in &endpoints {
            let addr = format!("{}:{}", ep_host, ep_port);
            let sock_addr = match addr.to_socket_addrs().ok().and_then(|mut it| it.next()) {
                Some(sa) => sa,
                None => {
                    last_conn_err = format!("DNS lookup failed for {}", addr);
                    continue;
                }
            };
            let tcp = match TcpStream::connect_timeout(&sock_addr, Duration::from_secs(8)) {
                Ok(t) => t,
                Err(e) => {
                    last_conn_err = format!("MongoDB/DocumentDB connect failed ({}): {}", addr, e);
                    continue;
                }
            };
            let _ = tcp.set_read_timeout(Some(Duration::from_secs(8)));
            let _ = tcp.set_write_timeout(Some(Duration::from_secs(8)));

            let stream = if use_tls {
                let connector = build_tls_connector(profile)?;
                match connector.connect(ep_host.as_str(), tcp) {
                    Ok(tls) => MongoStream::Tls(Box::new(tls)),
                    Err(e) => {
                        last_conn_err = format!(
                            "MongoDB/DocumentDB TLS handshake failed ({}): {}",
                            ep_host, e
                        );
                        continue;
                    }
                }
            } else {
                MongoStream::Plain(tcp)
            };
            connected_opt = Some((stream, addr));
            break;
        }
        let (stream, addr) = connected_opt.ok_or(last_conn_err)?;

        let trimmed_db = profile.database.trim();
        let explicit_database = if trimmed_db.is_empty() || trimmed_db.eq_ignore_ascii_case("admin") {
            None
        } else {
            Some(trimmed_db.to_string())
        };
        let database = explicit_database
            .clone()
            .unwrap_or_else(|| "admin".to_string());

        let mut client = Self {
            stream,
            database: database.clone(),
            explicit_database,
            is_documentdb: profile.engine == crate::models::EngineKind::DocumentDb,
            req_id: 1,
        };

        // Handshake (`hello` for MongoDB 5+/DocumentDB 5+, fallback to `isMaster` for DocumentDB 3.6/4.0)
        if let Err(hello_err) = client.run_command("admin", serde_json::json!({ "hello": 1 })) {
            if is_transport_error(&hello_err) {
                return Err(format!(
                    "Handshake failed ({}): {}. Check TLS settings, firewall/VPC access, or SSH tunnel.",
                    addr, hello_err
                ));
            }
            let _ = client.run_command("admin", serde_json::json!({ "isMaster": 1 }))?;
        }

        let primary_auth_db = if !profile.auth.auth_source.trim().is_empty() {
            profile.auth.auth_source.trim().to_string()
        } else if let Some(src) = srv_auth_source {
            src
        } else {
            "admin".to_string()
        };

        match profile.auth.mode {
            AuthMode::None => {}
            AuthMode::ClientCertMtls => {
                // MongoDB X.509 certificate authentication against `$external`
                let x509_db = if profile.auth.auth_source.trim().is_empty() {
                    "$external"
                } else {
                    profile.auth.auth_source.trim()
                };
                let mut cmd = serde_json::json!({
                    "authenticate": 1,
                    "mechanism": "MONGODB-X509"
                });
                if !profile.username.trim().is_empty() {
                    cmd["user"] = Value::String(profile.username.trim().to_string());
                }
                let _ = client.run_command(x509_db, cmd)?;
            }
            AuthMode::ScramSha1 => {
                if !profile.username.trim().is_empty() {
                    let res = client.authenticate_scram_sha1(
                        &primary_auth_db,
                        profile.username.trim(),
                        &profile.password,
                    );
                    if res.is_err() && database != primary_auth_db {
                        client.authenticate_scram_sha1(
                            &database,
                            profile.username.trim(),
                            &profile.password,
                        )?;
                    } else {
                        res?;
                    }
                }
            }
            _ => {
                // Default: try SCRAM-SHA-256 first, with automatic SCRAM-SHA-1 fallback for AWS DocumentDB / legacy Mongo!
                if !profile.username.trim().is_empty() {
                    let auth_res = client.authenticate_scram_sha256(
                        &primary_auth_db,
                        profile.username.trim(),
                        &profile.password,
                    );
                    if auth_res.is_err() {
                        let fallback_db = if database != primary_auth_db {
                            client.authenticate_scram_sha256(
                                &database,
                                profile.username.trim(),
                                &profile.password,
                            )
                        } else {
                            Err("skip".into())
                        };
                        if fallback_db.is_err() {
                            client
                                .authenticate_scram_sha1(
                                    &primary_auth_db,
                                    profile.username.trim(),
                                    &profile.password,
                                )
                                .or_else(|_| {
                                    if database != primary_auth_db {
                                        client.authenticate_scram_sha1(
                                            &database,
                                            profile.username.trim(),
                                            &profile.password,
                                        )
                                    } else {
                                        auth_res
                                    }
                                })?;
                        }
                    }
                }
            }
        }

        client.stream.set_read_timeout(Some(Duration::from_secs(20)));
        Ok(client)
    }

    /// Resolves the target database name across multi-DB clusters:
    /// prefers `schema_hint` (when operating on a specific DB's collection), then `profile_db`,
    /// then the active session database (or `"admin"`).
    pub fn resolve_db(&self, schema_hint: &str, profile_db: &str) -> String {
        if !schema_hint.trim().is_empty() {
            schema_hint.trim().to_string()
        } else if !profile_db.trim().is_empty() {
            profile_db.trim().to_string()
        } else if !self.database.trim().is_empty() {
            self.database.trim().to_string()
        } else {
            "admin".to_string()
        }
    }

    pub fn run_command(&mut self, db: &str, cmd: Value) -> Result<Value, String> {
        let bson_body = encode_bson_command_with_db(&cmd, db)?;
        let req_id = self.req_id;
        self.req_id = self.req_id.wrapping_add(1).max(1);

        // OP_MSG (opcode 2013): 16-byte header + 4-byte flags (0) + 1-byte section kind (0) + BSON
        let total_len = (16 + 4 + 1 + bson_body.len()) as i32;
        let mut frame = Vec::with_capacity(total_len as usize);
        frame.extend_from_slice(&total_len.to_le_bytes());
        frame.extend_from_slice(&req_id.to_le_bytes());
        frame.extend_from_slice(&0_i32.to_le_bytes()); // responseTo
        frame.extend_from_slice(&2013_i32.to_le_bytes()); // OP_MSG
        frame.extend_from_slice(&0_u32.to_le_bytes()); // flagBits
        frame.push(0_u8); // section kind 0 (body)
        frame.extend_from_slice(&bson_body);

        self.stream.write_all(&frame)?;

        // Read 16-byte reply header
        let mut hdr = [0u8; 16];
        self.stream.read_exact(&mut hdr)?;
        let reply_len = i32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as usize;
        let op_code = i32::from_le_bytes([hdr[12], hdr[13], hdr[14], hdr[15]]);
        if !(21..=64 * 1024 * 1024).contains(&reply_len) {
            return Err(format!("Invalid MongoDB reply length: {}", reply_len));
        }

        let mut payload = vec![0u8; reply_len - 16];
        self.stream.read_exact(&mut payload)?;

        if op_code != 2013 {
            return Err(format!("Unexpected MongoDB reply opcode: {}", op_code));
        }
        // Skip 4-byte flags + 1-byte section kind (0)
        if payload.len() < 9 || payload[4] != 0 {
            return Err("Malformed MongoDB OP_MSG response.".into());
        }
        let (doc, _) = decode_bson_document(&payload[5..])?;
        if let Some(ok) = doc.get("ok").and_then(|v| v.as_f64()) {
            if ok == 0.0 {
                let msg = doc
                    .get("errmsg")
                    .and_then(|v| v.as_str())
                    .unwrap_or("MongoDB command failed");
                return Err(format!("MongoDB error: {}", msg));
            }
        }
        Ok(doc)
    }

    fn authenticate_scram_sha256(
        &mut self,
        auth_db: &str,
        username: &str,
        password: &str,
    ) -> Result<(), String> {
        let nonce_raw = format!(
            "df{}{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(1),
            self.req_id
        );
        let client_nonce = base64::engine::general_purpose::STANDARD.encode(nonce_raw.as_bytes());
        let escaped_user = username.replace('=', "=3D").replace(',', "=2C");
        let client_first_bare = format!("n={},r={}", escaped_user, client_nonce);
        let client_first = format!("n,,{}", client_first_bare);

        let start_cmd = serde_json::json!({
            "saslStart": 1,
            "mechanism": "SCRAM-SHA-256",
            "payload": { "$binary_raw": base64::engine::general_purpose::STANDARD.encode(client_first.as_bytes()) },
            "autoAuthorize": 1
        });
        let start_reply = self.run_command(auth_db, start_cmd)?;
        let conv_id = start_reply
            .get("conversationId")
            .and_then(|v| v.as_i64())
            .unwrap_or(1);
        let server_first_b64 = start_reply
            .get("payload")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "Missing SCRAM server-first payload".to_string())?;
        let server_first_bytes = base64::engine::general_purpose::STANDARD
            .decode(server_first_b64)
            .map_err(|e| format!("Invalid SCRAM base64: {}", e))?;
        let server_first = String::from_utf8_lossy(&server_first_bytes).to_string();

        let mut server_nonce = String::new();
        let mut salt_b64 = String::new();
        let mut iterations: u32 = 4096;
        for part in server_first.split(',') {
            if let Some(v) = part.strip_prefix("r=") {
                server_nonce = v.to_string();
            } else if let Some(v) = part.strip_prefix("s=") {
                salt_b64 = v.to_string();
            } else if let Some(v) = part.strip_prefix("i=") {
                iterations = v.parse().unwrap_or(4096);
            }
        }
        if !server_nonce.starts_with(&client_nonce) {
            return Err("SCRAM server nonce mismatch".into());
        }
        let salt = base64::engine::general_purpose::STANDARD
            .decode(&salt_b64)
            .map_err(|e| format!("Invalid SCRAM salt: {}", e))?;

        let salted_password = pbkdf2_hmac_sha256(password.as_bytes(), &salt, iterations);
        let client_key = hmac_sha256(&salted_password, b"Client Key");
        let stored_key = Sha256::digest(&client_key);
        let client_final_no_proof = format!("c=biws,r={}", server_nonce);
        let auth_message = format!(
            "{},{},{}",
            client_first_bare, server_first, client_final_no_proof
        );
        let client_sig = hmac_sha256(&stored_key, auth_message.as_bytes());
        let client_proof: Vec<u8> = client_key
            .iter()
            .zip(client_sig.iter())
            .map(|(a, b)| a ^ b)
            .collect();
        let proof_b64 = base64::engine::general_purpose::STANDARD.encode(client_proof);
        let client_final = format!("{},p={}", client_final_no_proof, proof_b64);

        let cont_cmd = serde_json::json!({
            "saslContinue": 1,
            "conversationId": conv_id,
            "payload": { "$binary_raw": base64::engine::general_purpose::STANDARD.encode(client_final.as_bytes()) }
        });
        let cont_reply = self.run_command(auth_db, cont_cmd)?;

        if !cont_reply
            .get("done")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            let empty_cont = serde_json::json!({
                "saslContinue": 1,
                "conversationId": conv_id,
                "payload": { "$binary_raw": "" }
            });
            let _ = self.run_command(auth_db, empty_cont)?;
        }
        Ok(())
    }

    /// MongoDB / AWS DocumentDB RFC 5802 `SCRAM-SHA-1` authentication
    /// (salts `hex(md5(user + ":mongo:" + password))` with PBKDF2-HMAC-SHA1).
    fn authenticate_scram_sha1(
        &mut self,
        auth_db: &str,
        username: &str,
        password: &str,
    ) -> Result<(), String> {
        let nonce_raw = format!(
            "da1{}{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(1),
            self.req_id
        );
        let client_nonce = base64::engine::general_purpose::STANDARD.encode(nonce_raw.as_bytes());
        let escaped_user = username.replace('=', "=3D").replace(',', "=2C");
        let client_first_bare = format!("n={},r={}", escaped_user, client_nonce);
        let client_first = format!("n,,{}", client_first_bare);

        let start_cmd = serde_json::json!({
            "saslStart": 1,
            "mechanism": "SCRAM-SHA-1",
            "payload": { "$binary_raw": base64::engine::general_purpose::STANDARD.encode(client_first.as_bytes()) },
            "autoAuthorize": 1
        });
        let start_reply = self.run_command(auth_db, start_cmd)?;
        let conv_id = start_reply
            .get("conversationId")
            .and_then(|v| v.as_i64())
            .unwrap_or(1);
        let server_first_b64 = start_reply
            .get("payload")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "Missing SCRAM-SHA-1 server-first payload".to_string())?;
        let server_first_bytes = base64::engine::general_purpose::STANDARD
            .decode(server_first_b64)
            .map_err(|e| format!("Invalid SCRAM-SHA-1 base64: {}", e))?;
        let server_first = String::from_utf8_lossy(&server_first_bytes).to_string();

        let mut server_nonce = String::new();
        let mut salt_b64 = String::new();
        let mut iterations: u32 = 10_000;
        for part in server_first.split(',') {
            if let Some(v) = part.strip_prefix("r=") {
                server_nonce = v.to_string();
            } else if let Some(v) = part.strip_prefix("s=") {
                salt_b64 = v.to_string();
            } else if let Some(v) = part.strip_prefix("i=") {
                iterations = v.parse().unwrap_or(10_000);
            }
        }
        if !server_nonce.starts_with(&client_nonce) {
            return Err("SCRAM-SHA-1 server nonce mismatch".into());
        }
        let salt = base64::engine::general_purpose::STANDARD
            .decode(&salt_b64)
            .map_err(|e| format!("Invalid SCRAM-SHA-1 salt: {}", e))?;

        let mongo_digest = md5_hex(format!("{}:mongo:{}", username, password).as_bytes());
        let salted_password = pbkdf2_hmac_sha1(mongo_digest.as_bytes(), &salt, iterations);
        let client_key = hmac_sha1(&salted_password, b"Client Key");
        let stored_key = sha1_digest(&client_key);
        let client_final_no_proof = format!("c=biws,r={}", server_nonce);
        let auth_message = format!(
            "{},{},{}",
            client_first_bare, server_first, client_final_no_proof
        );
        let client_sig = hmac_sha1(&stored_key, auth_message.as_bytes());
        let client_proof: Vec<u8> = client_key
            .iter()
            .zip(client_sig.iter())
            .map(|(a, b)| a ^ b)
            .collect();
        let proof_b64 = base64::engine::general_purpose::STANDARD.encode(client_proof);
        let client_final = format!("{},p={}", client_final_no_proof, proof_b64);

        let cont_cmd = serde_json::json!({
            "saslContinue": 1,
            "conversationId": conv_id,
            "payload": { "$binary_raw": base64::engine::general_purpose::STANDARD.encode(client_final.as_bytes()) }
        });
        let cont_reply = self.run_command(auth_db, cont_cmd)?;

        if !cont_reply
            .get("done")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            let empty_cont = serde_json::json!({
                "saslContinue": 1,
                "conversationId": conv_id,
                "payload": { "$binary_raw": "" }
            });
            let _ = self.run_command(auth_db, empty_cont)?;
        }
        Ok(())
    }

    pub fn list_databases(&mut self) -> Result<Vec<String>, String> {
        let reply = self
            .run_command("admin", serde_json::json!({ "listDatabases": 1, "nameOnly": true }))
            .or_else(|_| self.run_command("admin", serde_json::json!({ "listDatabases": 1 })))?;
        let mut names: Vec<String> = reply
            .get("databases")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|d| d.get("name").and_then(|v| v.as_str()).map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names.dedup();
        Ok(names)
    }

    fn list_collections_all(&mut self, db: &str) -> Result<Vec<Value>, String> {
        let list_res = self
            .run_command(
                db,
                serde_json::json!({ "listCollections": 1, "nameOnly": true }),
            )
            .or_else(|e| {
                if is_transport_error(&e) {
                    Err(e)
                } else {
                    self.run_command(db, serde_json::json!({ "listCollections": 1 }))
                }
            })?;
        let mut items = list_res
            .pointer("/cursor/firstBatch")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        let mut cursor_id = list_res
            .pointer("/cursor/id")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        let ns_coll = list_res
            .pointer("/cursor/ns")
            .and_then(|v| v.as_str())
            .and_then(|ns| ns.split_once('.').map(|(_, c)| c.to_string()))
            .unwrap_or_else(|| "$cmd.listCollections".to_string());

        for _ in 0..10 {
            if cursor_id == 0 {
                break;
            }
            let Ok(more) = self.run_command(
                db,
                serde_json::json!({ "getMore": cursor_id, "collection": ns_coll }),
            ) else {
                break;
            };
            if let Some(batch) = more.pointer("/cursor/nextBatch").and_then(|v| v.as_array()) {
                items.extend(batch.iter().cloned());
            }
            cursor_id = more
                .pointer("/cursor/id")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
        }
        Ok(items)
    }

    /// Fetches O(1) storage engine metadata (`count`, `size`/`storageSize`) via `collStats`
    /// without scanning a single document (same approach as NoSQLBooster / MongoDB Compass).
    pub fn collection_stats(
        &mut self,
        db: &str,
        collection: &str,
    ) -> Result<(Option<i64>, Option<i64>), String> {
        let stats = self.run_command(db, serde_json::json!({ "collStats": collection }))?;
        let count = stats
            .get("count")
            .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)));
        let size = stats
            .get("storageSize")
            .or_else(|| stats.get("size"))
            .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)));
        Ok((count, size))
    }

    fn introspect_single_db(
        &mut self,
        db: &str,
        deadline: Instant,
        tables: &mut Vec<TableMeta>,
        indexes: &mut Vec<IndexMeta>,
    ) -> Result<usize, String> {
        // Pure metadata-only introspection (`listCollections` + bounded O(1) `collStats` & `listIndexes`):
        // NEVER runs `count` or `find` against live collection data during connect or tree expand!
        let batches = self.list_collections_all(db)?;
        let mut added = 0usize;
        let fetch_meta = batches.len() <= 25;

        for item in batches {
            let Some(name) = item.get("name").and_then(|v| v.as_str()) else {
                continue;
            };
            if name.starts_with("system.") {
                continue;
            }
            let is_view = item.get("type").and_then(|v| v.as_str()) == Some("view");

            // O(1) storage metadata (`collStats`: doc count + storage size) — zero document scans!
            let (row_count_estimate, size_bytes) = if !is_view && fetch_meta && Instant::now() < deadline {
                match self.collection_stats(db, name) {
                    Ok(pair) => pair,
                    Err(e) if is_transport_error(&e) => return Err(e),
                    Err(_) => (None, None),
                }
            } else {
                (None, None)
            };

            // Metadata-only index list (`listIndexes`), bounded by time budget and collection count
            if !is_view && fetch_meta && Instant::now() < deadline {
                match self.run_command(db, serde_json::json!({ "listIndexes": name })) {
                    Ok(idx_res) => {
                        if let Some(arr) = idx_res
                            .pointer("/cursor/firstBatch")
                            .and_then(|v| v.as_array())
                        {
                            for ix in arr {
                                let ix_name = ix
                                    .get("name")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("index")
                                    .to_string();
                                let key_obj = ix.get("key").and_then(|v| v.as_object());
                                let ix_cols: Vec<String> = key_obj
                                    .map(|m| m.keys().cloned().collect())
                                    .unwrap_or_default();
                                let is_primary = ix_name == "_id_";
                                let is_unique = is_primary
                                    || ix
                                        .get("unique")
                                        .and_then(|v| v.as_bool())
                                        .unwrap_or(false);
                                indexes.push(IndexMeta {
                                    name: ix_name,
                                    table_schema: db.to_string(),
                                    table_name: name.to_string(),
                                    columns: ix_cols,
                                    is_primary,
                                    is_unique,
                                    method: "BTREE".into(),
                                    definition: ix
                                        .get("key")
                                        .map(|k| format!("db.{}.createIndex({})", name, k))
                                        .unwrap_or_default(),
                                });
                            }
                        }
                    }
                    Err(e) if is_transport_error(&e) => return Err(e),
                    Err(_) => {}
                }
            }

            tables.push(TableMeta {
                schema: db.to_string(),
                name: name.to_string(),
                is_view,
                row_count_estimate,
                size_bytes,
                columns: vec![ColumnMeta {
                    name: "_id".into(),
                    data_type: "ObjectId".into(),
                    nullable: false,
                    is_primary_key: true,
                    is_foreign_key: false,
                    default_value: None,
                }],
                ddl: Some(format!(
                    "// Collection `{}.{}`\n// Run SQL: SELECT * FROM \"{}\".\"{}\" LIMIT 50;\n// Or native: db.{}.find({{}})",
                    db,
                    name,
                    db,
                    name,
                    name
                )),
            });
            added += 1;
        }
        Ok(added)
    }

    pub fn introspect(&mut self) -> Result<SchemaGraph, String> {
        // Use a tight per-command timeout + 6-second sampling budget during introspection
        // so large AWS DocumentDB / MongoDB clusters never stall the Connect spinner!
        self.stream.set_read_timeout(Some(Duration::from_secs(5)));
        let deadline = Instant::now() + Duration::from_secs(6);

        let ver_prefix = if self.is_documentdb {
            "AWS DocumentDB"
        } else {
            "MongoDB"
        };
        let ver = self
            .run_command("admin", serde_json::json!({ "buildInfo": 1 }))
            .ok()
            .and_then(|d| {
                d.get("version")
                    .and_then(|v| v.as_str())
                    .map(|s| format!("{} {}", ver_prefix, s))
            })
            .unwrap_or_else(|| ver_prefix.into());

        // Discover all databases on the MongoDB / AWS DocumentDB cluster!
        let list_db_res = self.list_databases();
        let discovered_all = match &list_db_res {
            Ok(v) => v.clone(),
            Err(e) if is_transport_error(e) => {
                self.stream.set_read_timeout(Some(Duration::from_secs(20)));
                return Err(format!("Database discovery failed: {}", e));
            }
            Err(_) => Vec::new(),
        };
        let non_system: Vec<String> = discovered_all
            .iter()
            .filter(|d| !matches!(d.as_str(), "admin" | "local" | "config"))
            .cloned()
            .collect();
        let effective_discovered = if !non_system.is_empty() {
            non_system
        } else {
            discovered_all.clone()
        };

        let mut tables = Vec::new();
        let mut indexes = Vec::new();
        let mut databases: Vec<String> = Vec::new();
        let mut transport_aborted = false;

        if let Some(explicit_db) = self.explicit_database.clone() {
            databases.push(explicit_db.clone());
            let count = match self.introspect_single_db(&explicit_db, deadline, &mut tables, &mut indexes) {
                Ok(n) => n,
                Err(e) if is_transport_error(&e) => {
                    transport_aborted = true;
                    0
                }
                Err(_) => 0,
            };
            // Include ALL discovered databases so large clusters (e.g. 45+ DBs) never hide databases.
            // Eagerly introspect other DBs only on small clusters (<= 5 DBs); larger clusters lazy-load on expand!
            let eager_others = count == 0 && !transport_aborted && effective_discovered.len() <= 5;
            for other_db in &effective_discovered {
                if !databases.iter().any(|d| d == other_db) {
                    databases.push(other_db.clone());
                    if eager_others && !transport_aborted {
                        if let Err(e) =
                            self.introspect_single_db(other_db, deadline, &mut tables, &mut indexes)
                        {
                            if is_transport_error(&e) {
                                transport_aborted = true;
                            }
                        }
                    }
                }
            }
        } else {
            // No specific database set: include ALL discovered databases immediately!
            let targets = if !effective_discovered.is_empty() {
                effective_discovered.clone()
            } else {
                vec![self.database.clone()]
            };
            // On small clusters (<= 5 DBs), eagerly introspect collections right away.
            // On large clusters (> 5 DBs, e.g. 45+ DocumentDB databases), return immediately after
            // `listDatabases` (< 500ms!) and lazy-load each database's collections when expanded!
            let eager = targets.len() <= 5;
            for db_name in &targets {
                databases.push(db_name.clone());
                if eager && !transport_aborted {
                    if let Err(e) =
                        self.introspect_single_db(db_name, deadline, &mut tables, &mut indexes)
                    {
                        if is_transport_error(&e) {
                            transport_aborted = true;
                        }
                    }
                }
            }
            if self.database == "admin" {
                if let Some(first_user_db) = effective_discovered.first() {
                    self.database = first_user_db.clone();
                }
            }
        }

        // Restore normal query read timeout
        self.stream.set_read_timeout(Some(Duration::from_secs(20)));

        let db_label = if let Some(ref exp) = self.explicit_database {
            exp.clone()
        } else if databases.len() == 1 {
            databases[0].clone()
        } else if !databases.is_empty() {
            format!("{} databases", databases.len())
        } else {
            self.database.clone()
        };

        Ok(SchemaGraph {
            database_name: db_label,
            server_version: ver,
            schemas: databases.clone(),
            catalog_schemas: Default::default(),
            databases,
            tables,
            foreign_keys: Vec::new(),
            indexes,
            triggers: Vec::new(),
        })
    }

    /// Lazy-loads collections, inferred columns, and indexes for a single database on demand
    /// (called when the user expands a database in the sidebar on large 45+ DB clusters).
    pub fn introspect_database(
        &mut self,
        db: &str,
    ) -> Result<(Vec<TableMeta>, Vec<IndexMeta>), String> {
        self.stream.set_read_timeout(Some(Duration::from_secs(6)));
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut tables = Vec::new();
        let mut indexes = Vec::new();
        let res = self.introspect_single_db(db, deadline, &mut tables, &mut indexes);
        self.stream.set_read_timeout(Some(Duration::from_secs(20)));
        res?;
        Ok((tables, indexes))
    }

    /// Executes BOTH SQL queries (`SELECT ... FROM col WHERE ... ORDER BY ... LIMIT N`)
    /// AND native MongoDB commands (`db.col.find({...})`, `db.col.aggregate([...])`,
    /// `db.col.countDocuments({...})`, `db.col.insertOne({...})`, or raw JSON commands)!
    pub fn execute_query(&mut self, raw_input: &str) -> Result<QueryResult, String> {
        let started = Instant::now();
        let db = self.database.clone();
        let trimmed = raw_input
            .lines()
            .map(|l| l.split("//").next().unwrap_or("").split("--").next().unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n")
            .trim()
            .trim_end_matches(';')
            .trim()
            .to_string();

        if trimmed.is_empty() {
            return Err("Query is empty.".into());
        }

        let upper = trimmed.to_uppercase();

        // 0. Shell helper commands: SHOW DATABASES / SHOW DBS / SHOW COLLECTIONS / USE <db>
        if upper == "SHOW DATABASES" || upper == "SHOW DBS" {
            let reply = self
                .run_command("admin", serde_json::json!({ "listDatabases": 1 }))?;
            let docs = reply
                .get("databases")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            return Ok(documents_to_query_result(
                &docs,
                &[],
                started.elapsed().as_millis() as u64,
                raw_input.to_string(),
                Some("admin".into()),
                None,
                Some("listDatabases".into()),
            ));
        }
        if upper == "SHOW COLLECTIONS" || upper == "SHOW TABLES" {
            let docs = self.list_collections_all(&db)?;
            return Ok(documents_to_query_result(
                &docs,
                &[],
                started.elapsed().as_millis() as u64,
                raw_input.to_string(),
                Some(db),
                None,
                Some("listCollections".into()),
            ));
        }
        if upper.starts_with("USE ") {
            let new_db = trimmed[4..].trim().trim_matches('"').trim_matches('`').to_string();
            if !new_db.is_empty() {
                self.database = new_db.clone();
                let docs = vec![serde_json::json!({ "switched_to_db": new_db })];
                return Ok(documents_to_query_result(
                    &docs,
                    &[],
                    started.elapsed().as_millis() as u64,
                    raw_input.to_string(),
                    Some(self.database.clone()),
                    None,
                    Some(format!("Switched active database to `{}`", self.database)),
                ));
            }
        }

        // 1. SQL-Based Querying on MongoDB / DocumentDB!
        if upper.starts_with("SELECT ") {
            let sel = parse_sql_select(&trimmed)?;
            let target_db = sel.schema.clone().unwrap_or_else(|| db.clone());
            let filter = to_mongo_filter(&sel.filters);

            if sel.is_count {
                let res = self.run_command(
                    &target_db,
                    serde_json::json!({
                        "count": sel.collection,
                        "query": filter
                    }),
                )?;
                let n = res.get("n").and_then(|v| v.as_i64()).unwrap_or(0);
                let docs = vec![serde_json::json!({ "count": n })];
                return Ok(documents_to_query_result(
                    &docs,
                    &[],
                    started.elapsed().as_millis() as u64,
                    raw_input.to_string(),
                    Some(target_db),
                    Some(sel.collection),
                    Some(format!("Mongo filter: {}", filter)),
                ));
            }

            let mut cmd = Map::new();
            cmd.insert("find".into(), Value::String(sel.collection.clone()));
            cmd.insert("filter".into(), filter.clone());
            if !sel.projection.is_empty() {
                let mut proj = Map::new();
                for f in &sel.projection {
                    proj.insert(f.clone(), Value::Number(1.into()));
                }
                cmd.insert("projection".into(), Value::Object(proj));
            }
            if !sel.sort.is_empty() {
                let mut sort_obj = Map::new();
                for (f, asc) in &sel.sort {
                    sort_obj.insert(f.clone(), Value::Number(if *asc { 1 } else { -1 }.into()));
                }
                cmd.insert("sort".into(), Value::Object(sort_obj));
            }
            cmd.insert(
                "limit".into(),
                Value::Number((sel.limit.unwrap_or(200) as i64).into()),
            );
            if let Some(skip) = sel.offset {
                cmd.insert("skip".into(), Value::Number((skip as i64).into()));
            }

            let reply = self.run_command(&target_db, Value::Object(cmd))?;
            let docs = reply
                .pointer("/cursor/firstBatch")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();

            return Ok(documents_to_query_result(
                &docs,
                &sel.projection,
                started.elapsed().as_millis() as u64,
                raw_input.to_string(),
                Some(target_db),
                Some(sel.collection),
                Some(format!("SQL -> Mongo filter: {}", filter)),
            ));
        }

        // 2. Native Mongo shell syntax: `db.<collection>.<method>(<json>)`
        if let Some((coll, method, arg_str)) = parse_mongo_shell_call(&trimmed) {
            let arg_json: Value = if arg_str.trim().is_empty() {
                if method == "aggregate" {
                    Value::Array(Vec::new())
                } else {
                    Value::Object(Map::new())
                }
            } else {
                serde_json::from_str(arg_str.trim())
                    .map_err(|e| format!("Invalid JSON argument for db.{}.{}(): {}", coll, method, e))?
            };

            let (docs, note) = match method.as_str() {
                "find" => {
                    let reply = self.run_command(
                        &db,
                        serde_json::json!({ "find": coll, "filter": arg_json, "limit": 200 }),
                    )?;
                    let batch = reply
                        .pointer("/cursor/firstBatch")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    (batch, format!("db.{}.find()", coll))
                }
                "aggregate" => {
                    let reply = self.run_command(
                        &db,
                        serde_json::json!({ "aggregate": coll, "pipeline": arg_json, "cursor": {} }),
                    )?;
                    let batch = reply
                        .pointer("/cursor/firstBatch")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    (batch, format!("db.{}.aggregate()", coll))
                }
                "countDocuments" | "count" => {
                    let reply = self.run_command(
                        &db,
                        serde_json::json!({ "count": coll, "query": arg_json }),
                    )?;
                    let n = reply.get("n").and_then(|v| v.as_i64()).unwrap_or(0);
                    (vec![serde_json::json!({ "count": n })], format!("db.{}.count()", coll))
                }
                "insertOne" => {
                    let reply = self.run_command(
                        &db,
                        serde_json::json!({ "insert": coll, "documents": [arg_json] }),
                    )?;
                    (vec![reply], format!("db.{}.insertOne()", coll))
                }
                "deleteMany" | "deleteOne" => {
                    let lim = if method == "deleteOne" { 1 } else { 0 };
                    let reply = self.run_command(
                        &db,
                        serde_json::json!({ "delete": coll, "deletes": [{ "q": arg_json, "limit": lim }] }),
                    )?;
                    (vec![reply], format!("db.{}.{}()", coll, method))
                }
                other => {
                    return Err(format!(
                        "Unsupported Mongo method '{}'. Supported: find, aggregate, countDocuments, insertOne, deleteOne, deleteMany, or SQL SELECT.",
                        other
                    ));
                }
            };

            return Ok(documents_to_query_result(
                &docs,
                &[],
                started.elapsed().as_millis() as u64,
                raw_input.to_string(),
                Some(db),
                Some(coll),
                Some(note),
            ));
        }

        // 3. Raw MongoDB command JSON (`{ "ping": 1 }`, `{ "$db": "analytics", "find": "orders", "filter": {} }`)
        if trimmed.starts_with('{') {
            let mut cmd: Value = serde_json::from_str(&trimmed)
                .map_err(|e| format!("Invalid MongoDB command JSON: {}", e))?;
            let mut target_db = db.clone();
            let mut coll_hint: Option<String> = None;
            if let Some(obj) = cmd.as_object_mut() {
                if let Some(explicit_db) = obj
                    .remove("$db")
                    .and_then(|v| v.as_str().map(str::to_string))
                {
                    if !explicit_db.trim().is_empty() {
                        target_db = explicit_db;
                    }
                }
                coll_hint = obj
                    .get("find")
                    .or_else(|| obj.get("aggregate"))
                    .or_else(|| obj.get("count"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
            }
            let reply = self.run_command(&target_db, cmd)?;
            let docs = reply
                .pointer("/cursor/firstBatch")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_else(|| vec![reply]);
            let msg = if let Some(ref c) = coll_hint {
                format!("Mongo find `{}.{}`", target_db, c)
            } else {
                format!("Mongo command on `{}`", target_db)
            };
            return Ok(documents_to_query_result(
                &docs,
                &[],
                started.elapsed().as_millis() as u64,
                raw_input.to_string(),
                Some(target_db),
                coll_hint,
                Some(msg),
            ));
        }

        Err("Enter a SQL query (`SELECT * FROM collection WHERE ...`), a Mongo shell call (`db.collection.find({})`), or a Mongo JSON command.".into())
    }
}

pub fn parse_mongo_shell_call(s: &str) -> Option<(String, String, String)> {
    let rest = s.strip_prefix("db.")?;
    let open_paren = rest.find('(')?;
    let close_paren = rest.rfind(')')?;
    if close_paren <= open_paren {
        return None;
    }
    let head = &rest[..open_paren];
    let dot = head.rfind('.')?;
    let coll = head[..dot].trim().to_string();
    let method = head[dot + 1..].trim().to_string();
    let args = rest[open_paren + 1..close_paren].to_string();
    Some((coll, method, args))
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = <HmacSha256 as KeyInit>::new_from_slice(key).expect("hmac key");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

pub fn pbkdf2_hmac_sha256(password: &[u8], salt: &[u8], iterations: u32) -> Vec<u8> {
    let mut salt_block = Vec::with_capacity(salt.len() + 4);
    salt_block.extend_from_slice(salt);
    salt_block.extend_from_slice(&1_u32.to_be_bytes());

    let mut u = hmac_sha256(password, &salt_block);
    let mut out = u.clone();
    for _ in 1..iterations {
        u = hmac_sha256(password, &u);
        for (o, b) in out.iter_mut().zip(u.iter()) {
            *o ^= *b;
        }
    }
    out
}

// ==================== PURE-RUST BSON ENCODER / DECODER ====================

/// Encodes a MongoDB command document ensuring the primary command verb is emitted
/// FIRST (required by MongoDB / DocumentDB wire protocol) and `$db` is emitted LAST.
fn encode_bson_command_with_db(val: &Value, db: &str) -> Result<Vec<u8>, String> {
    let Value::Object(map) = val else {
        return Err("MongoDB command must be a JSON object.".into());
    };
    const CMD_VERBS: &[&str] = &[
        "hello",
        "isMaster",
        "ping",
        "authenticate",
        "saslStart",
        "saslContinue",
        "buildInfo",
        "listDatabases",
        "listCollections",
        "listIndexes",
        "getMore",
        "find",
        "aggregate",
        "count",
        "insert",
        "update",
        "delete",
        "explain",
        "collStats",
        "dbStats",
        "currentOp",
        "killOp",
        "create",
        "drop",
        "createIndexes",
        "dropIndexes",
        "usersInfo",
        "createUser",
        "updateUser",
        "grantRolesToUser",
        "dropUser",
    ];

    let primary_key = CMD_VERBS
        .iter()
        .copied()
        .find(|k| map.contains_key(*k))
        .or_else(|| map.keys().find(|k| !k.starts_with('$')).map(String::as_str));

    let mut body = Vec::new();
    if let Some(pk) = primary_key {
        if let Some(pv) = map.get(pk) {
            encode_bson_element(&mut body, pk, pv)?;
        }
    }
    for (k, v) in map {
        if Some(k.as_str()) == primary_key || k == "$db" {
            continue;
        }
        encode_bson_element(&mut body, k, v)?;
    }
    encode_bson_element(&mut body, "$db", &Value::String(db.to_string()))?;
    body.push(0); // null terminator

    let total_len = (4 + body.len()) as i32;
    let mut out = Vec::with_capacity(total_len as usize);
    out.extend_from_slice(&total_len.to_le_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

pub fn encode_bson_document(val: &Value) -> Result<Vec<u8>, String> {
    let Value::Object(map) = val else {
        return Err("BSON root must be a JSON object.".into());
    };
    const NESTED_VERBS: &[&str] = &["find", "aggregate", "count", "insert", "update", "delete"];
    let first_key = NESTED_VERBS
        .iter()
        .copied()
        .find(|k| map.contains_key(*k));

    let mut body = Vec::new();
    if let Some(fk) = first_key {
        if let Some(fv) = map.get(fk) {
            encode_bson_element(&mut body, fk, fv)?;
        }
    }
    for (k, v) in map {
        if Some(k.as_str()) == first_key {
            continue;
        }
        encode_bson_element(&mut body, k, v)?;
    }
    body.push(0); // null terminator
    let total_len = (4 + body.len()) as i32;
    let mut out = Vec::with_capacity(total_len as usize);
    out.extend_from_slice(&total_len.to_le_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

fn encode_bson_element(out: &mut Vec<u8>, key: &str, val: &Value) -> Result<(), String> {
    match val {
        Value::Null => {
            out.push(0x0A);
            write_cstring(out, key);
        }
        Value::Bool(b) => {
            out.push(0x08);
            write_cstring(out, key);
            out.push(if *b { 1 } else { 0 });
        }
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                if let Ok(i32_v) = i32::try_from(i) {
                    out.push(0x10);
                    write_cstring(out, key);
                    out.extend_from_slice(&i32_v.to_le_bytes());
                } else {
                    out.push(0x12);
                    write_cstring(out, key);
                    out.extend_from_slice(&i.to_le_bytes());
                }
            } else if let Some(f) = n.as_f64() {
                out.push(0x01);
                write_cstring(out, key);
                out.extend_from_slice(&f.to_le_bytes());
            }
        }
        Value::String(s) => {
            out.push(0x02);
            write_cstring(out, key);
            let bytes = s.as_bytes();
            out.extend_from_slice(&((bytes.len() + 1) as i32).to_le_bytes());
            out.extend_from_slice(bytes);
            out.push(0);
        }
        Value::Array(arr) => {
            out.push(0x04);
            write_cstring(out, key);
            let mut arr_obj = Map::new();
            for (idx, item) in arr.iter().enumerate() {
                arr_obj.insert(idx.to_string(), item.clone());
            }
            let encoded = encode_bson_document(&Value::Object(arr_obj))?;
            out.extend_from_slice(&encoded);
        }
        Value::Object(map) => {
            // Special internal binary wrapper for SCRAM payloads
            if map.len() == 1 {
                if let Some(Value::String(b64)) = map.get("$binary_raw") {
                    let bytes = base64::engine::general_purpose::STANDARD
                        .decode(b64)
                        .map_err(|e| format!("Invalid binary base64: {}", e))?;
                    out.push(0x05);
                    write_cstring(out, key);
                    out.extend_from_slice(&(bytes.len() as i32).to_le_bytes());
                    out.push(0x00); // generic subtype
                    out.extend_from_slice(&bytes);
                    return Ok(());
                }
            }
            out.push(0x03);
            write_cstring(out, key);
            let encoded = encode_bson_document(val)?;
            out.extend_from_slice(&encoded);
        }
    }
    Ok(())
}

fn write_cstring(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(s.as_bytes());
    out.push(0);
}

pub fn decode_bson_document(data: &[u8]) -> Result<(Value, usize), String> {
    if data.len() < 5 {
        return Err("Truncated BSON document.".into());
    }
    let len = i32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;
    if len < 5 || len > data.len() {
        return Err(format!("Invalid BSON length {} (available {})", len, data.len()));
    }

    let mut pos = 4;
    let mut map = Map::new();
    while pos < len - 1 {
        let tag = data[pos];
        pos += 1;
        if tag == 0 {
            break;
        }
        let (key, next_pos) = read_cstring(data, pos)?;
        pos = next_pos;
        let (val, new_pos) = decode_bson_value(data, pos, tag)?;
        pos = new_pos;
        map.insert(key, val);
    }
    Ok((Value::Object(map), len))
}

fn read_cstring(data: &[u8], start: usize) -> Result<(String, usize), String> {
    let nul = data[start..]
        .iter()
        .position(|&b| b == 0)
        .ok_or_else(|| "Unterminated BSON cstring".to_string())?;
    let s = String::from_utf8_lossy(&data[start..start + nul]).to_string();
    Ok((s, start + nul + 1))
}

fn decode_bson_value(data: &[u8], pos: usize, tag: u8) -> Result<(Value, usize), String> {
    match tag {
        0x01 => {
            // Double
            let f = f64::from_le_bytes(data[pos..pos + 8].try_into().map_err(|_| "BSON f64")?);
            let v = serde_json::Number::from_f64(f)
                .map(Value::Number)
                .unwrap_or(Value::Null);
            Ok((v, pos + 8))
        }
        0x02 | 0x0D | 0x0E => {
            // UTF-8 String / JS / Symbol
            let slen = i32::from_le_bytes(data[pos..pos + 4].try_into().map_err(|_| "BSON str len")?) as usize;
            let s = String::from_utf8_lossy(&data[pos + 4..pos + 4 + slen.saturating_sub(1)]).to_string();
            Ok((Value::String(s), pos + 4 + slen))
        }
        0x03 => {
            // Embedded Document
            let (doc, dlen) = decode_bson_document(&data[pos..])?;
            Ok((doc, pos + dlen))
        }
        0x04 => {
            // Array (encoded as document with "0", "1", ... keys)
            let (doc, dlen) = decode_bson_document(&data[pos..])?;
            let arr = if let Value::Object(map) = doc {
                let mut pairs: Vec<(usize, Value)> = map
                    .into_iter()
                    .map(|(k, v)| (k.parse::<usize>().unwrap_or(0), v))
                    .collect();
                pairs.sort_by_key(|(i, _)| *i);
                pairs.into_iter().map(|(_, v)| v).collect()
            } else {
                Vec::new()
            };
            Ok((Value::Array(arr), pos + dlen))
        }
        0x05 => {
            // Binary -> Base64 string
            let blen = i32::from_le_bytes(data[pos..pos + 4].try_into().map_err(|_| "BSON bin")?) as usize;
            let bytes = &data[pos + 5..pos + 5 + blen];
            let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
            Ok((Value::String(b64), pos + 5 + blen))
        }
        0x06 | 0x0A | 0xFF | 0x7F => Ok((Value::Null, pos)),
        0x07 => {
            // ObjectId (12 bytes -> 24 hex chars)
            let mut hex = String::with_capacity(24);
            for b in &data[pos..pos + 12] {
                hex.push_str(&format!("{:02x}", b));
            }
            Ok((Value::String(hex), pos + 12))
        }
        0x08 => Ok((Value::Bool(data[pos] != 0), pos + 1)),
        0x09 => {
            // UTC DateTime (ms since epoch)
            let ms = i64::from_le_bytes(data[pos..pos + 8].try_into().map_err(|_| "BSON date")?);
            let ts = chrono::DateTime::from_timestamp_millis(ms)
                .map(|dt| dt.to_rfc3339())
                .unwrap_or_else(|| ms.to_string());
            Ok((Value::String(ts), pos + 8))
        }
        0x0B => {
            // Regex (pattern + options)
            let (pat, p1) = read_cstring(data, pos)?;
            let (opt, p2) = read_cstring(data, p1)?;
            Ok((Value::String(format!("/{}/{}", pat, opt)), p2))
        }
        0x10 => {
            let i = i32::from_le_bytes(data[pos..pos + 4].try_into().map_err(|_| "BSON i32")?);
            Ok((Value::Number(i.into()), pos + 4))
        }
        0x11 | 0x12 => {
            let i = i64::from_le_bytes(data[pos..pos + 8].try_into().map_err(|_| "BSON i64")?);
            Ok((Value::Number(i.into()), pos + 8))
        }
        0x13 => {
            // Decimal128 (16 bytes -> hex fallback)
            let mut hex = String::from("Decimal128(0x");
            for b in &data[pos..pos + 16] {
                hex.push_str(&format!("{:02x}", b));
            }
            hex.push(')');
            Ok((Value::String(hex), pos + 16))
        }
        other => Err(format!("Unsupported BSON type tag 0x{:02X}", other)),
    }
}

fn sha1_digest(data: &[u8]) -> [u8; 20] {
    use sha1::Digest as _;
    let mut h = Sha1::new();
    h.update(data);
    let out = h.finalize();
    let mut arr = [0u8; 20];
    arr.copy_from_slice(&out);
    arr
}

fn hmac_sha1(key: &[u8], data: &[u8]) -> [u8; 20] {
    let mut k_block = [0u8; 64];
    if key.len() > 64 {
        let hashed = sha1_digest(key);
        k_block[..20].copy_from_slice(&hashed);
    } else {
        k_block[..key.len()].copy_from_slice(key);
    }
    let mut i_pad = Vec::with_capacity(64 + data.len());
    for b in k_block {
        i_pad.push(b ^ 0x36);
    }
    i_pad.extend_from_slice(data);
    let inner = sha1_digest(&i_pad);

    let mut o_pad = Vec::with_capacity(64 + 20);
    for b in k_block {
        o_pad.push(b ^ 0x5c);
    }
    o_pad.extend_from_slice(&inner);
    sha1_digest(&o_pad)
}

fn pbkdf2_hmac_sha1(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 20] {
    let mut salt_block = Vec::with_capacity(salt.len() + 4);
    salt_block.extend_from_slice(salt);
    salt_block.extend_from_slice(&1_u32.to_be_bytes());
    let mut u = hmac_sha1(password, &salt_block);
    let mut result = u;
    for _ in 1..iterations {
        u = hmac_sha1(password, &u);
        for (r, b) in result.iter_mut().zip(u.iter()) {
            *r ^= *b;
        }
    }
    result
}

/// Pure-Rust RFC 1321 MD5 (used solely for MongoDB/DocumentDB SCRAM-SHA-1 password digest).
fn md5_hex(input: &[u8]) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5,
        9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10,
        15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];
    let mut msg = input.to_vec();
    let bit_len = (input.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());

    let (mut a0, mut b0, mut c0, mut d0) = (0x67452301u32, 0xefcdab89u32, 0x98badcfeu32, 0x10325476u32);
    for chunk in msg.as_chunks::<64>().0 {
        let mut m = [0u32; 16];
        for (i, w) in m.iter_mut().enumerate() {
            *w = u32::from_le_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | ((!b) & d), i),
                16..=31 => ((d & b) | ((!d) & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | (!d)), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(K[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = String::with_capacity(32);
    for word in [a0, b0, c0, d0] {
        for byte in word.to_le_bytes() {
            out.push_str(&format!("{:02x}", byte));
        }
    }
    out
}

/// Builds a native cross-database MongoDB `find` command JSON string from Studio 3T-style
/// `Filter { }`, `Project { }`, `Sort { }`, and `Limit` inputs.
pub fn build_mongo_find_command(
    schema: &str,
    collection: &str,
    filter_str: &str,
    project_str: &str,
    sort_str: &str,
    limit: usize,
) -> Result<String, String> {
    let parse_opt_obj = |raw: &str, field_name: &str| -> Result<Option<Value>, String> {
        let t = raw.trim();
        if t.is_empty() || t == "{}" {
            return Ok(None);
        }
        let v: Value = serde_json::from_str(t)
            .map_err(|e| format!("Invalid JSON in {} {{ }}: {}", field_name, e))?;
        if !v.is_object() {
            return Err(format!("{} must be a JSON object {{ ... }}", field_name));
        }
        Ok(Some(v))
    };

    let filter = parse_opt_obj(filter_str, "Filter")?.unwrap_or_else(|| serde_json::json!({}));
    let projection = parse_opt_obj(project_str, "Project")?;
    let sort = parse_opt_obj(sort_str, "Sort")?;

    let mut cmd = Map::new();
    if !schema.trim().is_empty() {
        cmd.insert("$db".into(), Value::String(schema.trim().to_string()));
    }
    cmd.insert("find".into(), Value::String(collection.to_string()));
    cmd.insert("filter".into(), filter);
    if let Some(proj) = projection {
        cmd.insert("projection".into(), proj);
    }
    if let Some(s) = sort {
        cmd.insert("sort".into(), s);
    }
    cmd.insert("limit".into(), Value::Number((limit.max(1) as i64).into()));
    serde_json::to_string(&Value::Object(cmd)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_bson_documents_and_parses_mongo_shell() {
        let doc = serde_json::json!({
            "name": "DataAnvil",
            "version": 2,
            "rating": 4.95,
            "active": true,
            "tags": ["sql", "mongodb", "nosql"],
            "meta": { "author": "Sudesh" }
        });
        let encoded = encode_bson_document(&doc).expect("encode bson");
        let (decoded, len) = decode_bson_document(&encoded).expect("decode bson");
        assert_eq!(len, encoded.len());
        assert_eq!(decoded["name"], "DataAnvil");
        assert_eq!(decoded["tags"][1], "mongodb");
        assert_eq!(decoded["meta"]["author"], "Sudesh");

        let (coll, method, args) =
            parse_mongo_shell_call(r#"db.orders.find({"status": "delivered"})"#).expect("shell");
        assert_eq!(coll, "orders");
        assert_eq!(method, "find");
        assert!(args.contains("delivered"));

        // Verify command verb ordering: `getMore` must precede `collection` in BSON wire format
        let gm = serde_json::json!({ "collection": "orders", "getMore": 42 });
        let gm_bytes = encode_bson_command_with_db(&gm, "mydb").expect("encode getMore");
        // First key starts at byte 5 (after 4-byte doc len + 1-byte type tag)
        assert!(gm_bytes[5..].starts_with(b"getMore\0"));

        // Verify Studio 3T query bar command builder
        let q_cmd = build_mongo_find_command(
            "audit_db",
            "audit_logs",
            r#"{"status": "ok"}"#,
            r#"{"_id": 1, "status": 1}"#,
            r#"{"_id": -1}"#,
            100,
        )
        .expect("build mongo find");
        let parsed: Value = serde_json::from_str(&q_cmd).expect("valid json");
        assert_eq!(parsed["$db"], "audit_db");
        assert_eq!(parsed["find"], "audit_logs");
        assert_eq!(parsed["filter"]["status"], "ok");
        assert_eq!(parsed["sort"]["_id"], -1);
        assert_eq!(parsed["limit"], 100);
    }
}
