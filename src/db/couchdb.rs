// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::db::auth::build_tls_connector;
use crate::db::elasticsearch::parse_http_json_response;
use crate::db::sql_to_nosql::{documents_to_query_result, parse_sql_select, to_couchdb_mango};
use crate::models::{
    AuthMode, ColumnMeta, ConnectionProfile, IndexMeta, QueryResult, SchemaGraph, SslMode,
    TableMeta,
};
use base64::Engine as _;
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

/// Native pure-Rust Apache CouchDB HTTP/HTTPS + Mango JSON + SQL-to-Mango driver.
pub struct CouchDbClient {
    host: String,
    port: u16,
    default_db: String,
    profile: ConnectionProfile,
    use_tls: bool,
}

impl CouchDbClient {
    pub fn connect(
        profile: &ConnectionProfile,
        host_override: Option<&str>,
        port_override: Option<u16>,
    ) -> Result<Self, String> {
        let host = host_override.unwrap_or(&profile.host).trim().to_string();
        let port = port_override.unwrap_or(profile.port);
        let use_tls = matches!(profile.ssl_mode, SslMode::Require | SslMode::VerifyCa)
            || port == 6984
            || profile.auth.mode == AuthMode::ClientCertMtls
            || !profile.auth.ca_cert_path.trim().is_empty();

        let client = Self {
            host,
            port,
            default_db: profile.database.trim().to_string(),
            profile: profile.clone(),
            use_tls,
        };
        let _ = client.http_json("GET", "/", None)?;
        Ok(client)
    }

    fn http_json(&self, method: &str, path: &str, body: Option<&str>) -> Result<Value, String> {
        let addr = format!("{}:{}", self.host, self.port);
        let sock = addr
            .to_socket_addrs()
            .map_err(|e| format!("DNS error ({}): {}", addr, e))?
            .next()
            .ok_or_else(|| format!("Could not resolve {}", addr))?;

        let tcp = TcpStream::connect_timeout(&sock, Duration::from_secs(8))
            .map_err(|e| format!("CouchDB connect failed ({}): {}", addr, e))?;
        let _ = tcp.set_read_timeout(Some(Duration::from_secs(15)));
        let _ = tcp.set_write_timeout(Some(Duration::from_secs(10)));

        let pfx = self.profile.auth.url_path_prefix.trim().trim_end_matches('/');
        let full_path = if pfx.is_empty() {
            path.to_string()
        } else if pfx.starts_with('/') {
            format!("{}{}", pfx, path)
        } else {
            format!("/{}{}", pfx, path)
        };
        let body_s = body.unwrap_or("");
        let mut req = format!(
            "{} {} HTTP/1.1\r\nHost: {}:{}\r\nConnection: close\r\nAccept: application/json\r\n",
            method, full_path, self.host, self.port
        );
        match self.profile.auth.mode {
            AuthMode::None => {}
            AuthMode::BearerToken | AuthMode::ApiKey => {
                let tok = if !self.profile.auth.api_key_or_token.trim().is_empty() {
                    self.profile.auth.api_key_or_token.trim()
                } else {
                    self.profile.password.trim()
                };
                if !tok.is_empty() {
                    req.push_str(&format!("Authorization: Bearer {}\r\n", tok));
                }
            }
            _ => {
                if !self.profile.username.is_empty() || !self.profile.password.is_empty() {
                    let b64 = base64::engine::general_purpose::STANDARD
                        .encode(format!("{}:{}", self.profile.username, self.profile.password).as_bytes());
                    req.push_str(&format!("Authorization: Basic {}\r\n", b64));
                }
            }
        }
        if !body_s.is_empty() {
            req.push_str(&format!(
                "Content-Type: application/json\r\nContent-Length: {}\r\n",
                body_s.len()
            ));
        }
        req.push_str("\r\n");
        req.push_str(body_s);

        let mut raw = Vec::new();
        if self.use_tls {
            let connector = build_tls_connector(&self.profile)?;
            let tls_domain = self.profile.host.trim();
            let mut tls = connector
                .connect(tls_domain, tcp)
                .map_err(|e| format!("CouchDB TLS handshake failed ({}): {}", tls_domain, e))?;
            tls.write_all(req.as_bytes())
                .map_err(|e| format!("CouchDB write error: {}", e))?;
            tls.read_to_end(&mut raw)
                .map_err(|e| format!("CouchDB read error: {}", e))?;
        } else {
            let mut stream = tcp;
            stream
                .write_all(req.as_bytes())
                .map_err(|e| format!("CouchDB write error: {}", e))?;
            stream
                .read_to_end(&mut raw)
                .map_err(|e| format!("CouchDB read error: {}", e))?;
        }

        parse_http_json_response(&raw, "CouchDB")
    }

    pub fn introspect(&self) -> Result<SchemaGraph, String> {
        let root = self.http_json("GET", "/", None)?;
        let ver = root
            .get("version")
            .and_then(|v| v.as_str())
            .unwrap_or("3.x");

        let dbs: Vec<String> = self
            .http_json("GET", "/_all_dbs", None)
            .ok()
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|v| v.as_str().map(String::from))
            .filter(|name| !name.starts_with('_'))
            .collect();

        let mut tables = Vec::new();
        let mut indexes = Vec::new();

        let databases = dbs.clone();
        let deadline = Instant::now() + Duration::from_secs(5);
        for db in dbs {
            let within_budget = Instant::now() < deadline;
            let info = if within_budget {
                self.http_json("GET", &format!("/{}", db), None).ok()
            } else {
                None
            };
            let doc_count = info
                .as_ref()
                .and_then(|v| v.get("doc_count"))
                .and_then(|v| v.as_i64());
            let size_bytes = info.as_ref().and_then(|v| {
                v.pointer("/sizes/active")
                    .or_else(|| v.pointer("/sizes/file"))
                    .or_else(|| v.get("disk_size"))
                    .and_then(|s| s.as_i64())
            });

            // Metadata-only: never fetch `_all_docs?include_docs=true` payloads during introspection!
            let columns = vec![
                ColumnMeta {
                    name: "_id".into(),
                    data_type: "String".into(),
                    nullable: false,
                    is_primary_key: true,
                    is_foreign_key: false,
                    default_value: None,
                },
                ColumnMeta {
                    name: "_rev".into(),
                    data_type: "String".into(),
                    nullable: true,
                    is_primary_key: false,
                    is_foreign_key: false,
                    default_value: None,
                },
            ];

            if Instant::now() < deadline {
                if let Ok(ix_res) = self.http_json("GET", &format!("/{}/_index", db), None) {
                    if let Some(arr) = ix_res.get("indexes").and_then(|v| v.as_array()) {
                        for ix in arr {
                            let name = ix
                                .get("name")
                                .and_then(|v| v.as_str())
                                .unwrap_or("index")
                                .to_string();
                            let fields: Vec<String> = ix
                                .pointer("/def/fields")
                                .and_then(|v| v.as_array())
                                .map(|farr| {
                                    farr.iter()
                                        .filter_map(|o| {
                                            o.as_object().and_then(|m| m.keys().next().cloned())
                                        })
                                        .collect()
                                })
                                .unwrap_or_default();
                            indexes.push(IndexMeta {
                                name: name.clone(),
                                table_schema: "couchdb".into(),
                                table_name: db.clone(),
                                columns: fields,
                                is_primary: name == "_all_docs",
                                is_unique: name == "_all_docs",
                                method: ix
                                    .get("type")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("json")
                                    .to_uppercase(),
                                definition: ix.to_string(),
                            });
                        }
                    }
                }
            }

            tables.push(TableMeta {
                schema: "couchdb".into(),
                name: db.clone(),
                is_view: false,
                row_count_estimate: doc_count,
                size_bytes,
                columns,
                ddl: Some(format!(
                    "// CouchDB Database `{}` ({} docs)\n// Run SQL: SELECT * FROM {} LIMIT 50;",
                    db,
                    doc_count.unwrap_or(0),
                    db
                )),
            });
        }

        Ok(SchemaGraph {
            database_name: if self.default_db.is_empty() {
                "couchdb".into()
            } else {
                self.default_db.clone()
            },
            server_version: format!("CouchDB {}", ver),
            schemas: databases.clone(),
            catalog_schemas: Default::default(),
            databases,
            tables,
            foreign_keys: Vec::new(),
            indexes,
            triggers: Vec::new(),
        })
    }

    pub fn execute_query(&self, raw_input: &str) -> Result<QueryResult, String> {
        let started = Instant::now();
        let trimmed = raw_input.trim().trim_end_matches(';').trim();

        // 1. SQL -> CouchDB Mango `_find`!
        if trimmed.to_uppercase().starts_with("SELECT ") {
            let sel = parse_sql_select(trimmed)?;
            let mango = to_couchdb_mango(&sel);
            let body = serde_json::to_string(&mango).unwrap_or_else(|_| "{}".into());
            let reply = self.http_json("POST", &format!("/{}/_find", sel.collection), Some(&body))?;
            let docs = reply
                .get("docs")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            return Ok(documents_to_query_result(
                &docs,
                &sel.projection,
                started.elapsed().as_millis() as u64,
                raw_input.to_string(),
                Some("couchdb".into()),
                Some(sel.collection),
                Some("SQL -> CouchDB Mango _find".into()),
            ));
        }

        // 2. Native Mango JSON query against default DB
        if trimmed.starts_with('{') {
            if self.default_db.is_empty() {
                return Err("Set a default Database in the connection profile or use SQL `SELECT * FROM <db> WHERE ...`.".into());
            }
            let reply = self.http_json("POST", &format!("/{}/_find", self.default_db), Some(trimmed))?;
            let docs = reply
                .get("docs")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_else(|| vec![reply]);
            return Ok(documents_to_query_result(
                &docs,
                &[],
                started.elapsed().as_millis() as u64,
                raw_input.to_string(),
                Some("couchdb".into()),
                Some(self.default_db.clone()),
                Some("CouchDB Mango _find".into()),
            ));
        }

        Err("Enter SQL (`SELECT * FROM my_db WHERE ...`) or a CouchDB Mango JSON selector (`{\"selector\": {}}`).".into())
    }
}
