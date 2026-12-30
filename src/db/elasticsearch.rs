// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::db::auth::build_tls_connector;
use crate::db::sql_to_nosql::{documents_to_query_result, parse_sql_select, to_elasticsearch_body};
use crate::models::{
    AuthMode, ColumnMeta, ConnectionProfile, QueryResult, SchemaGraph, SslMode, TableMeta,
};
use base64::Engine as _;
use serde_json::{Map, Value};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

/// Native pure-Rust Elasticsearch / OpenSearch HTTP/HTTPS REST + SQL-to-DSL client.
pub struct ElasticsearchClient {
    host: String,
    port: u16,
    profile: ConnectionProfile,
    use_tls: bool,
}

impl ElasticsearchClient {
    pub fn connect(
        profile: &ConnectionProfile,
        host_override: Option<&str>,
        port_override: Option<u16>,
    ) -> Result<Self, String> {
        let host = host_override.unwrap_or(&profile.host).trim().to_string();
        let port = port_override.unwrap_or(profile.port);
        let use_tls = matches!(profile.ssl_mode, SslMode::Require | SslMode::VerifyCa)
            || port == 443
            || profile.auth.mode == AuthMode::ClientCertMtls
            || !profile.auth.ca_cert_path.trim().is_empty();

        let client = Self {
            host,
            port,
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
            .map_err(|e| format!("Elasticsearch connect failed ({}): {}", addr, e))?;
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
        let body_str = body.unwrap_or("");
        let mut req = format!(
            "{} {} HTTP/1.1\r\nHost: {}:{}\r\nConnection: close\r\nAccept: application/json\r\n",
            method, full_path, self.host, self.port
        );
        match self.profile.auth.mode {
            AuthMode::None => {}
            AuthMode::ApiKey => {
                let key = if !self.profile.auth.api_key_or_token.trim().is_empty() {
                    self.profile.auth.api_key_or_token.trim()
                } else {
                    self.profile.password.trim()
                };
                if !key.is_empty() {
                    req.push_str(&format!("Authorization: ApiKey {}\r\n", key));
                }
            }
            AuthMode::BearerToken => {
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
                    let creds = format!("{}:{}", self.profile.username, self.profile.password);
                    let b64 = base64::engine::general_purpose::STANDARD.encode(creds.as_bytes());
                    req.push_str(&format!("Authorization: Basic {}\r\n", b64));
                }
            }
        }
        if !body_str.is_empty() {
            req.push_str(&format!(
                "Content-Type: application/json\r\nContent-Length: {}\r\n",
                body_str.len()
            ));
        }
        req.push_str("\r\n");
        req.push_str(body_str);

        let mut raw = Vec::new();
        if self.use_tls {
            let connector = build_tls_connector(&self.profile)?;
            let tls_domain = self.profile.host.trim();
            let mut tls = connector
                .connect(tls_domain, tcp)
                .map_err(|e| format!("Elasticsearch TLS handshake failed ({}): {}", tls_domain, e))?;
            tls.write_all(req.as_bytes())
                .map_err(|e| format!("ES write error: {}", e))?;
            tls.read_to_end(&mut raw)
                .map_err(|e| format!("ES read error: {}", e))?;
        } else {
            let mut stream = tcp;
            stream
                .write_all(req.as_bytes())
                .map_err(|e| format!("ES write error: {}", e))?;
            stream
                .read_to_end(&mut raw)
                .map_err(|e| format!("ES read error: {}", e))?;
        }

        parse_http_json_response(&raw, "Elasticsearch")
    }

    pub fn introspect(&self) -> Result<SchemaGraph, String> {
        let root = self.http_json("GET", "/", None)?;
        let cluster_name = root
            .get("cluster_name")
            .and_then(|v| v.as_str())
            .unwrap_or("elasticsearch")
            .to_string();
        let ver_num = root
            .pointer("/version/number")
            .and_then(|v| v.as_str())
            .unwrap_or("8.x");
        let dist = root
            .pointer("/version/distribution")
            .and_then(|v| v.as_str())
            .unwrap_or("Elasticsearch");

        let indices = self
            .http_json("GET", "/_cat/indices?format=json&bytes=b", None)
            .ok()
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default();

        let mappings = self.http_json("GET", "/_mapping", None).ok();
        let mut tables = Vec::new();

        for idx in indices {
            let Some(name) = idx.get("index").and_then(|v| v.as_str()) else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            let docs_count = idx
                .get("docs.count")
                .and_then(|v| v.as_str())
                .and_then(|s| s.parse::<i64>().ok());
            let store_bytes = idx
                .get("store.size")
                .and_then(|v| v.as_str())
                .and_then(|s| s.parse::<i64>().ok());

            let mut columns = vec![ColumnMeta {
                name: "_id".into(),
                data_type: "keyword".into(),
                nullable: false,
                is_primary_key: true,
                is_foreign_key: false,
                default_value: None,
            }];

            if let Some(props) = mappings
                .as_ref()
                .and_then(|m| m.get(name))
                .and_then(|im| im.pointer("/mappings/properties"))
                .and_then(|p| p.as_object())
            {
                for (fname, fmeta) in props {
                    let ftype = fmeta
                        .get("type")
                        .and_then(|v| v.as_str())
                        .unwrap_or("object")
                        .to_string();
                    columns.push(ColumnMeta {
                        name: fname.clone(),
                        data_type: ftype,
                        nullable: true,
                        is_primary_key: false,
                        is_foreign_key: false,
                        default_value: None,
                    });
                }
            }

            tables.push(TableMeta {
                schema: cluster_name.clone(),
                name: name.to_string(),
                is_view: false,
                row_count_estimate: docs_count,
                size_bytes: store_bytes,
                columns,
                ddl: Some(format!(
                    "// Elasticsearch Index `{}` ({} docs)\n// Run SQL: SELECT * FROM {} LIMIT 50;\n// Or native DSL: GET /{}/_search {{ \"query\": {{ \"match_all\": {{}} }} }}",
                    name,
                    docs_count.unwrap_or(0),
                    name,
                    name
                )),
            });
        }

        Ok(SchemaGraph {
            database_name: cluster_name.clone(),
            server_version: format!("{} {}", dist, ver_num),
            databases: vec![cluster_name],
            schemas: Vec::new(),
            catalog_schemas: Default::default(),
            tables,
            foreign_keys: Vec::new(),
            indexes: Vec::new(),
            triggers: Vec::new(),
        })
    }

    pub fn execute_query(&self, raw_input: &str) -> Result<QueryResult, String> {
        let started = Instant::now();
        let trimmed = raw_input.trim().trim_end_matches(';').trim();

        // 1. SQL-to-Elasticsearch Query DSL!
        if trimmed.to_uppercase().starts_with("SELECT ") {
            let sel = parse_sql_select(trimmed)?;
            let body = to_elasticsearch_body(&sel);
            let body_str = serde_json::to_string(&body).unwrap_or_else(|_| "{}".into());
            let path = format!("/{}/_search", sel.collection);
            let reply = self.http_json("POST", &path, Some(&body_str))?;
            let docs = extract_es_hits(&reply);
            return Ok(documents_to_query_result(
                &docs,
                &sel.projection,
                started.elapsed().as_millis() as u64,
                raw_input.to_string(),
                None,
                Some(sel.collection),
                Some("SQL -> Elasticsearch DSL".into()),
            ));
        }

        // 2. Native REST call: `GET /index/_search\n{ ... }` or `POST /_search\n{ ... }`
        let first_line = trimmed.lines().next().unwrap_or("").trim();
        let first_tok = first_line.split_whitespace().next().unwrap_or("").to_uppercase();
        if matches!(first_tok.as_str(), "GET" | "POST" | "PUT" | "DELETE") {
            let path = first_line
                .split_whitespace()
                .nth(1)
                .unwrap_or("/_search");
            let json_body: String = trimmed.lines().skip(1).collect::<Vec<_>>().join("\n");
            let body_opt = if json_body.trim().is_empty() {
                None
            } else {
                Some(json_body.trim())
            };
            let reply = self.http_json(&first_tok, path, body_opt)?;
            let docs = if reply.pointer("/hits/hits").is_some() {
                extract_es_hits(&reply)
            } else {
                vec![reply]
            };
            return Ok(documents_to_query_result(
                &docs,
                &[],
                started.elapsed().as_millis() as u64,
                raw_input.to_string(),
                None,
                None,
                Some(format!("{} {}", first_tok, path)),
            ));
        }

        // 3. Raw JSON `_search` body across all indices
        if trimmed.starts_with('{') {
            let reply = self.http_json("POST", "/_search", Some(trimmed))?;
            let docs = extract_es_hits(&reply);
            return Ok(documents_to_query_result(
                &docs,
                &[],
                started.elapsed().as_millis() as u64,
                raw_input.to_string(),
                None,
                None,
                Some("POST /_search".into()),
            ));
        }

        Err("Enter SQL (`SELECT * FROM my_index WHERE ...`), `GET /index/_search`, or a JSON query body.".into())
    }
}

fn extract_es_hits(reply: &Value) -> Vec<Value> {
    reply
        .pointer("/hits/hits")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|hit| {
                    let mut obj = hit
                        .get("_source")
                        .and_then(|v| v.as_object())
                        .cloned()
                        .unwrap_or_else(Map::new);
                    if let Some(id) = hit.get("_id") {
                        obj.insert("_id".into(), id.clone());
                    }
                    Value::Object(obj)
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_http_json_response(raw: &[u8], engine_name: &str) -> Result<Value, String> {
    let sep = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| format!("Malformed {} HTTP response.", engine_name))?;
    let header = String::from_utf8_lossy(&raw[..sep]);
    let status: u16 = header
        .lines()
        .next()
        .unwrap_or("")
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(500);
    let is_chunked = header
        .lines()
        .any(|l| l.to_ascii_lowercase().starts_with("transfer-encoding:") && l.to_ascii_lowercase().contains("chunked"));

    let body_bytes = if is_chunked {
        decode_chunked(&raw[sep + 4..])
    } else {
        raw[sep + 4..].to_vec()
    };
    let text = String::from_utf8_lossy(&body_bytes).to_string();

    if !(200..300).contains(&status) {
        return Err(format!("{} HTTP {}: {}", engine_name, status, text.trim()));
    }
    serde_json::from_str(&text)
        .map_err(|e| format!("Invalid {} JSON: {} ({})", engine_name, e, text.trim()))
}

fn decode_chunked(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < raw.len() {
        let Some(crlf) = raw[pos..].windows(2).position(|w| w == b"\r\n") else {
            break;
        };
        let len_s = String::from_utf8_lossy(&raw[pos..pos + crlf]);
        let Ok(n) = usize::from_str_radix(len_s.split(';').next().unwrap_or("").trim(), 16) else {
            break;
        };
        pos += crlf + 2;
        if n == 0 || pos + n > raw.len() {
            break;
        }
        out.extend_from_slice(&raw[pos..pos + n]);
        pos += n + 2;
    }
    out
}
