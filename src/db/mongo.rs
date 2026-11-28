// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::db::sql_to_nosql::{documents_to_query_result, parse_sql_select, to_mongo_filter};
use crate::models::{
    ColumnMeta, ConnectionProfile, IndexMeta, QueryResult, SchemaGraph, SslMode, TableMeta,
};
use base64::Engine as _;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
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
}

/// Native pure-Rust MongoDB & AWS DocumentDB client (`OP_MSG` + BSON + SCRAM-SHA-256 + TLS).
pub struct MongoClient {
    stream: MongoStream,
    database: String,
    req_id: i32,
}

impl MongoClient {
    pub fn connect(
        profile: &ConnectionProfile,
        host_override: Option<&str>,
        port_override: Option<u16>,
    ) -> Result<Self, String> {
        let host = host_override.unwrap_or(&profile.host).trim();
        let port = port_override.unwrap_or(profile.port);
        let addr = format!("{}:{}", host, port);

        let sock_addr = addr
            .to_socket_addrs()
            .map_err(|e| format!("DNS lookup failed for {}: {}", addr, e))?
            .next()
            .ok_or_else(|| format!("Could not resolve {}", addr))?;

        let tcp = TcpStream::connect_timeout(&sock_addr, Duration::from_secs(8))
            .map_err(|e| format!("MongoDB/DocumentDB connect failed ({}): {}", addr, e))?;
        let _ = tcp.set_read_timeout(Some(Duration::from_secs(15)));
        let _ = tcp.set_write_timeout(Some(Duration::from_secs(10)));

        let use_tls = matches!(profile.ssl_mode, SslMode::Require | SslMode::VerifyCa);
        let stream = if use_tls {
            let mut builder = native_tls::TlsConnector::builder();
            if profile.trust_server_cert {
                builder.danger_accept_invalid_certs(true);
            }
            let connector = builder
                .build()
                .map_err(|e| format!("MongoDB TLS init error: {}", e))?;
            let tls = connector
                .connect(host, tcp)
                .map_err(|e| format!("MongoDB TLS handshake failed: {}", e))?;
            MongoStream::Tls(Box::new(tls))
        } else {
            MongoStream::Plain(tcp)
        };

        let database = if profile.database.trim().is_empty() {
            "admin".to_string()
        } else {
            profile.database.trim().to_string()
        };

        let mut client = Self {
            stream,
            database: database.clone(),
            req_id: 1,
        };

        // Handshake (`hello`)
        let _ = client.run_command("admin", serde_json::json!({ "hello": 1 }))?;

        // Authenticate via SCRAM-SHA-256 if credentials provided (tries `admin`, then target DB)
        if !profile.username.trim().is_empty() {
            let auth_res = client.authenticate_scram_sha256(
                "admin",
                profile.username.trim(),
                &profile.password,
            );
            if auth_res.is_err() && database != "admin" {
                client.authenticate_scram_sha256(
                    &database,
                    profile.username.trim(),
                    &profile.password,
                )?;
            } else {
                auth_res?;
            }
        }

        Ok(client)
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

    pub fn introspect(&mut self) -> Result<SchemaGraph, String> {
        let db = self.database.clone();
        let ver = self
            .run_command("admin", serde_json::json!({ "buildInfo": 1 }))
            .ok()
            .and_then(|d| {
                d.get("version")
                    .and_then(|v| v.as_str())
                    .map(|s| format!("MongoDB {}", s))
            })
            .unwrap_or_else(|| "MongoDB / DocumentDB".into());

        let list_res = self.run_command(&db, serde_json::json!({ "listCollections": 1 }))?;
        let batches = list_res
            .pointer("/cursor/firstBatch")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        let mut tables = Vec::new();
        let mut indexes = Vec::new();

        for item in batches {
            let Some(name) = item.get("name").and_then(|v| v.as_str()) else {
                continue;
            };
            if name.starts_with("system.") {
                continue;
            }
            let is_view = item.get("type").and_then(|v| v.as_str()) == Some("view");

            // Count documents
            let count = self
                .run_command(&db, serde_json::json!({ "count": name }))
                .ok()
                .and_then(|c| c.get("n").and_then(|v| v.as_i64()));

            // Sample up to 15 documents to infer field schema!
            let mut inferred_cols: BTreeMap<String, String> = BTreeMap::new();
            if let Ok(sample) = self.run_command(
                &db,
                serde_json::json!({ "find": name, "limit": 15 }),
            ) {
                if let Some(docs) = sample.pointer("/cursor/firstBatch").and_then(|v| v.as_array())
                {
                    for d in docs {
                        if let Value::Object(map) = d {
                            for (k, v) in map {
                                inferred_cols
                                    .entry(k.clone())
                                    .or_insert_with(|| infer_json_type(v).to_string());
                            }
                        }
                    }
                }
            }

            let mut columns = Vec::new();
            if let Some(id_ty) = inferred_cols.remove("_id") {
                columns.push(ColumnMeta {
                    name: "_id".into(),
                    data_type: id_ty,
                    nullable: false,
                    is_primary_key: true,
                    is_foreign_key: false,
                    default_value: None,
                });
            }
            for (col_name, col_ty) in inferred_cols {
                columns.push(ColumnMeta {
                    name: col_name,
                    data_type: col_ty,
                    nullable: true,
                    is_primary_key: false,
                    is_foreign_key: false,
                    default_value: None,
                });
            }

            // Real MongoDB indexes (`listIndexes`)
            if !is_view {
                if let Ok(idx_res) =
                    self.run_command(&db, serde_json::json!({ "listIndexes": name }))
                {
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
                                table_schema: db.clone(),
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
            }

            tables.push(TableMeta {
                schema: db.clone(),
                name: name.to_string(),
                is_view,
                row_count_estimate: count,
                columns,
                ddl: Some(format!(
                    "// MongoDB Collection `{}.{}` ({} docs)\n// Run SQL: SELECT * FROM {} LIMIT 50;\n// Or native: db.{}.find({{}})",
                    db,
                    name,
                    count.unwrap_or(0),
                    name,
                    name
                )),
            });
        }

        Ok(SchemaGraph {
            database_name: db,
            server_version: ver,
            tables,
            foreign_keys: Vec::new(),
            indexes,
            triggers: Vec::new(),
        })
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

        // 1. SQL-Based Querying on MongoDB / DocumentDB!
        if trimmed.to_uppercase().starts_with("SELECT ") {
            let sel = parse_sql_select(&trimmed)?;
            let filter = to_mongo_filter(&sel.filters);

            if sel.is_count {
                let res = self.run_command(
                    &db,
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
                    Some(db),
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

            let reply = self.run_command(&db, Value::Object(cmd))?;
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
                Some(db),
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

        // 3. Raw MongoDB command JSON (`{ "ping": 1 }`, `{ "find": "orders", "filter": {} }`)
        if trimmed.starts_with('{') {
            let cmd: Value = serde_json::from_str(&trimmed)
                .map_err(|e| format!("Invalid MongoDB command JSON: {}", e))?;
            let reply = self.run_command(&db, cmd)?;
            let docs = reply
                .pointer("/cursor/firstBatch")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_else(|| vec![reply]);
            return Ok(documents_to_query_result(
                &docs,
                &[],
                started.elapsed().as_millis() as u64,
                raw_input.to_string(),
                Some(db),
                None,
                Some("Raw MongoDB command".into()),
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

fn infer_json_type(v: &Value) -> &'static str {
    match v {
        Value::Null => "Null",
        Value::Bool(_) => "Boolean",
        Value::Number(n) => {
            if n.is_i64() {
                "Int64"
            } else {
                "Double"
            }
        }
        Value::String(s) => {
            if s.len() == 24 && s.chars().all(|c| c.is_ascii_hexdigit()) {
                "ObjectId"
            } else {
                "String"
            }
        }
        Value::Array(_) => "Array",
        Value::Object(_) => "Document",
    }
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
        "saslStart",
        "saslContinue",
        "buildInfo",
        "listDatabases",
        "listCollections",
        "listIndexes",
        "find",
        "aggregate",
        "count",
        "insert",
        "update",
        "delete",
        "explain",
        "collStats",
        "dbStats",
        "create",
        "drop",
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_bson_documents_and_parses_mongo_shell() {
        let doc = serde_json::json!({
            "name": "DataForge",
            "version": 2,
            "rating": 4.95,
            "active": true,
            "tags": ["sql", "mongodb", "nosql"],
            "meta": { "author": "Sudesh" }
        });
        let encoded = encode_bson_document(&doc).expect("encode bson");
        let (decoded, len) = decode_bson_document(&encoded).expect("decode bson");
        assert_eq!(len, encoded.len());
        assert_eq!(decoded["name"], "DataForge");
        assert_eq!(decoded["tags"][1], "mongodb");
        assert_eq!(decoded["meta"]["author"], "Sudesh");

        let (coll, method, args) =
            parse_mongo_shell_call(r#"db.orders.find({"status": "delivered"})"#).expect("shell");
        assert_eq!(coll, "orders");
        assert_eq!(method, "find");
        assert!(args.contains("delivered"));
    }
}
