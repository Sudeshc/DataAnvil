// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::db::auth::{
    build_tls_connector, fetch_gcp_service_account_token, generate_snowflake_keypair_jwt,
};
use crate::db::elasticsearch::parse_http_json_response;
use crate::db::sql_to_nosql::{documents_to_query_result, json_to_cell, parse_sql_select};
use crate::models::{
    AuthMode, CellValue, ColumnMeta, ConnectionProfile, EngineKind, QueryResult, SchemaGraph,
    SslMode, TableMeta,
};
use base64::Engine as _;
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::process::Command;
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Unified native client covering Trino/Presto, Neo4j (Cypher+SQL), InfluxDB,
/// Snowflake REST v2 (Bearer & Key-Pair JWT), Google BigQuery REST (OAuth & Service Account JSON),
/// Databricks SQL REST, DuckDB CLI JSON, and Oracle ORDS REST / TNS TCP.
pub struct ExtraEngineClient {
    pub engine: EngineKind,
    host: String,
    port: u16,
    database: String,
    username: String,
    password: String,
    file_path: String,
    profile: ConnectionProfile,
    use_tls: bool,
}

impl ExtraEngineClient {
    pub fn connect(
        profile: &ConnectionProfile,
        host_override: Option<&str>,
        port_override: Option<u16>,
    ) -> Result<Self, String> {
        let host = host_override.unwrap_or(&profile.host).trim().to_string();
        let port = port_override.unwrap_or(profile.port);
        let use_tls = matches!(profile.ssl_mode, SslMode::Require | SslMode::VerifyCa)
            || port == 443
            || port == 8443
            || profile.auth.mode == AuthMode::ClientCertMtls
            || !profile.auth.ca_cert_path.trim().is_empty();

        // Resolve enterprise cloud tokens automatically on connect
        let resolved_secret = match (profile.engine, profile.auth.mode) {
            (EngineKind::BigQuery, AuthMode::GcpServiceAccount) => {
                fetch_gcp_service_account_token(profile.auth.service_account_path.trim())?
            }
            (EngineKind::Snowflake, AuthMode::SnowflakeKeyPair) => generate_snowflake_keypair_jwt(
                &profile.host,
                &profile.username,
                profile.auth.service_account_path.trim(),
            )?,
            (_, AuthMode::BearerToken | AuthMode::ApiKey) => {
                if !profile.auth.api_key_or_token.trim().is_empty() {
                    profile.auth.api_key_or_token.trim().to_string()
                } else {
                    profile.password.clone()
                }
            }
            (_, AuthMode::None) => String::new(),
            _ => profile.password.clone(),
        };

        let client = Self {
            engine: profile.engine,
            host,
            port,
            database: profile.database.trim().to_string(),
            username: profile.username.trim().to_string(),
            password: resolved_secret,
            file_path: profile.file_path.trim().to_string(),
            profile: profile.clone(),
            use_tls,
        };

        // Verify connectivity immediately
        match client.engine {
            EngineKind::DuckDb => {
                let _ = client.run_duckdb_query("SELECT version() AS duckdb_version")?;
            }
            EngineKind::Trino => {
                let _ = client.run_trino_query("SELECT 1 AS ok")?;
            }
            EngineKind::Neo4j => {
                let _ = client.run_neo4j_query("RETURN 1 AS ok")?;
            }
            EngineKind::InfluxDb => {
                let _ = client.http_raw("GET", "/ping", &[], None)?;
            }
            EngineKind::Snowflake => {
                let _ = client.run_snowflake_query("SELECT CURRENT_VERSION() AS version")?;
            }
            EngineKind::BigQuery => {
                let _ = client.run_bigquery_query("SELECT 1 AS ok")?;
            }
            EngineKind::Databricks => {
                let _ = client.run_databricks_query("SELECT 1 AS ok")?;
            }
            EngineKind::Oracle => {
                if client.port == 1521 {
                    client.tcp_probe("Oracle TNS")?;
                    return Err("Oracle TCP port 1521 is reachable! For native zero-client SQL execution in DataAnvil, connect via Oracle ORDS REST-Enabled SQL (HTTPS port 443 / 8443 / 8080) or enable ORDS on your Oracle instance.".into());
                } else {
                    let _ = client.run_oracle_ords_query("SELECT 1 FROM DUAL")?;
                }
            }
            _ => return Err(format!("Unsupported extra engine {:?}", client.engine)),
        }

        Ok(client)
    }

    pub fn introspect(&self) -> Result<SchemaGraph, String> {
        match self.engine {
            EngineKind::DuckDb => self.introspect_duckdb(),
            EngineKind::Trino => self.introspect_trino(),
            EngineKind::Neo4j => self.introspect_neo4j(),
            EngineKind::InfluxDb => self.introspect_influxdb(),
            EngineKind::Snowflake => self.introspect_snowflake(),
            EngineKind::BigQuery => self.introspect_bigquery(),
            EngineKind::Databricks => self.introspect_databricks(),
            EngineKind::Oracle => self.introspect_oracle_ords(),
            _ => Ok(SchemaGraph::default()),
        }
    }

    pub fn execute_query(&self, sql: &str) -> Result<QueryResult, String> {
        match self.engine {
            EngineKind::DuckDb => self.run_duckdb_query(sql),
            EngineKind::Trino => self.run_trino_query(sql),
            EngineKind::Neo4j => self.run_neo4j_query(sql),
            EngineKind::InfluxDb => self.run_influxdb_query(sql),
            EngineKind::Snowflake => self.run_snowflake_query(sql),
            EngineKind::BigQuery => self.run_bigquery_query(sql),
            EngineKind::Databricks => self.run_databricks_query(sql),
            EngineKind::Oracle => self.run_oracle_ords_query(sql),
            _ => Err("Unsupported engine".into()),
        }
    }

    // ==================== SHARED HTTP/TLS TRANSPORT ====================

    fn tcp_probe(&self, name: &str) -> Result<(), String> {
        let addr = format!("{}:{}", self.host, self.port);
        let sock = addr
            .to_socket_addrs()
            .map_err(|e| format!("DNS error ({}): {}", addr, e))?
            .next()
            .ok_or_else(|| format!("Could not resolve {}", addr))?;
        TcpStream::connect_timeout(&sock, Duration::from_secs(6))
            .map_err(|e| format!("{} connect failed ({}): {}", name, addr, e))?;
        Ok(())
    }

    fn http_raw(
        &self,
        method: &str,
        path: &str,
        extra_headers: &[(&str, String)],
        body: Option<&str>,
    ) -> Result<(u16, String), String> {
        let addr = format!("{}:{}", self.host, self.port);
        let sock = addr
            .to_socket_addrs()
            .map_err(|e| format!("DNS error ({}): {}", addr, e))?
            .next()
            .ok_or_else(|| format!("Could not resolve {}", addr))?;
        let tcp = TcpStream::connect_timeout(&sock, Duration::from_secs(10))
            .map_err(|e| format!("{} connect failed ({}): {}", self.engine.label(), addr, e))?;
        let _ = tcp.set_read_timeout(Some(Duration::from_secs(30)));
        let _ = tcp.set_write_timeout(Some(Duration::from_secs(10)));

        let body_s = body.unwrap_or("");
        let host_hdr = if (self.use_tls && self.port == 443) || (!self.use_tls && self.port == 80) {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        };

        let mut req = format!(
            "{} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nAccept: application/json\r\nUser-Agent: DataAnvil/0.1\r\n",
            method, path, host_hdr
        );
        for (k, v) in extra_headers {
            req.push_str(&format!("{}: {}\r\n", k, v));
        }
        if !body_s.is_empty() {
            req.push_str(&format!("Content-Length: {}\r\n", body_s.len()));
        }
        req.push_str("\r\n");
        req.push_str(body_s);

        let mut raw = Vec::new();
        if self.use_tls {
            let connector = build_tls_connector(&self.profile)?;
            let tls_domain = self.profile.host.trim();
            let mut tls = connector
                .connect(tls_domain, tcp)
                .map_err(|e| format!("TLS handshake failed ({}): {}", tls_domain, e))?;
            tls.write_all(req.as_bytes())
                .map_err(|e| format!("TLS write error: {}", e))?;
            tls.read_to_end(&mut raw)
                .map_err(|e| format!("TLS read error: {}", e))?;
        } else {
            let mut stream = tcp;
            stream
                .write_all(req.as_bytes())
                .map_err(|e| format!("HTTP write error: {}", e))?;
            stream
                .read_to_end(&mut raw)
                .map_err(|e| format!("HTTP read error: {}", e))?;
        }

        let sep = raw
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .ok_or_else(|| format!("Malformed {} HTTP response.", self.engine.label()))?;
        let header = String::from_utf8_lossy(&raw[..sep]);
        let status: u16 = header
            .lines()
            .next()
            .unwrap_or("")
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .unwrap_or(500);
        let text = String::from_utf8_lossy(&raw[sep + 4..]).to_string();
        if !(200..300).contains(&status) {
            return Err(format!("{} HTTP {}: {}", self.engine.label(), status, text.trim()));
        }
        Ok((status, text))
    }

    fn http_json(
        &self,
        method: &str,
        path: &str,
        extra_headers: &[(&str, String)],
        body: Option<&str>,
    ) -> Result<Value, String> {
        let addr = format!("{}:{}", self.host, self.port);
        let sock = addr
            .to_socket_addrs()
            .map_err(|e| format!("DNS error ({}): {}", addr, e))?
            .next()
            .ok_or_else(|| format!("Could not resolve {}", addr))?;
        let tcp = TcpStream::connect_timeout(&sock, Duration::from_secs(10))
            .map_err(|e| format!("{} connect failed ({}): {}", self.engine.label(), addr, e))?;
        let _ = tcp.set_read_timeout(Some(Duration::from_secs(30)));
        let _ = tcp.set_write_timeout(Some(Duration::from_secs(10)));

        let body_s = body.unwrap_or("");
        let host_hdr = if (self.use_tls && self.port == 443) || (!self.use_tls && self.port == 80) {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        };

        let mut req = format!(
            "{} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nAccept: application/json\r\nUser-Agent: DataAnvil/0.1\r\n",
            method, path, host_hdr
        );
        for (k, v) in extra_headers {
            req.push_str(&format!("{}: {}\r\n", k, v));
        }
        if !body_s.is_empty() {
            req.push_str(&format!("Content-Length: {}\r\n", body_s.len()));
        }
        req.push_str("\r\n");
        req.push_str(body_s);

        let mut raw = Vec::new();
        if self.use_tls {
            let connector = build_tls_connector(&self.profile)?;
            let tls_domain = self.profile.host.trim();
            let mut tls = connector
                .connect(tls_domain, tcp)
                .map_err(|e| format!("TLS handshake failed ({}): {}", tls_domain, e))?;
            tls.write_all(req.as_bytes())
                .map_err(|e| format!("TLS write error: {}", e))?;
            tls.read_to_end(&mut raw)
                .map_err(|e| format!("TLS read error: {}", e))?;
        } else {
            let mut stream = tcp;
            stream
                .write_all(req.as_bytes())
                .map_err(|e| format!("HTTP write error: {}", e))?;
            stream
                .read_to_end(&mut raw)
                .map_err(|e| format!("HTTP read error: {}", e))?;
        }

        parse_http_json_response(&raw, self.engine.label())
    }

    fn basic_auth_header(&self) -> Option<(&'static str, String)> {
        if self.username.is_empty() && self.password.is_empty() {
            None
        } else {
            let b64 = base64::engine::general_purpose::STANDARD
                .encode(format!("{}:{}", self.username, self.password).as_bytes());
            Some(("Authorization", format!("Basic {}", b64)))
        }
    }

    // ==================== 1. DUCKDB (EMBEDDED CLI JSON BRIDGE) ====================

    fn run_duckdb_query(&self, sql: &str) -> Result<QueryResult, String> {
        let started = Instant::now();
        let target = if self.file_path.is_empty() {
            ":memory:"
        } else {
            self.file_path.as_str()
        };
        let mut cmd = Command::new("duckdb");
        cmd.args([target, "-json", "-c", sql]);
        #[cfg(windows)]
        {
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let out = cmd.output().map_err(|_| {
            "DuckDB CLI (`duckdb`) was not found in PATH. Install via `winget install DuckDB.cli` to query local `.duckdb` files directly in DataAnvil.".to_string()
        })?;
        let elapsed_ms = started.elapsed().as_millis() as u64;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        let docs: Vec<Value> = if stdout.trim().is_empty() {
            Vec::new()
        } else {
            serde_json::from_str(stdout.trim()).unwrap_or_default()
        };
        Ok(documents_to_query_result(
            &docs,
            &[],
            elapsed_ms,
            sql.to_string(),
            Some("main".into()),
            None,
            None,
        ))
    }

    fn introspect_duckdb(&self) -> Result<SchemaGraph, String> {
        let ver = self
            .run_duckdb_query("SELECT version() AS v")
            .ok()
            .and_then(|r| r.rows.first().and_then(|row| row.first()).map(|c| c.display_text()))
            .unwrap_or_else(|| "DuckDB".into());
        let tbls = self
            .run_duckdb_query("SELECT table_schema, table_name, table_type FROM information_schema.tables WHERE table_schema NOT IN ('information_schema', 'pg_catalog') ORDER BY table_schema, table_name")
            .ok();
        let mut cols_by_tbl: std::collections::HashMap<(String, String), Vec<ColumnMeta>> =
            std::collections::HashMap::new();
        if let Ok(cr) = self.run_duckdb_query(
            "SELECT table_schema, table_name, column_name, data_type, is_nullable FROM information_schema.columns WHERE table_schema NOT IN ('information_schema', 'pg_catalog') ORDER BY table_schema, table_name, ordinal_position",
        ) {
            for c in cr.rows {
                if c.len() >= 5 {
                    cols_by_tbl
                        .entry((c[0].display_text(), c[1].display_text()))
                        .or_default()
                        .push(ColumnMeta {
                            name: c[2].display_text(),
                            data_type: c[3].display_text(),
                            nullable: c[4].display_text().eq_ignore_ascii_case("YES"),
                            is_primary_key: false,
                            is_foreign_key: false,
                            default_value: None,
                        });
                }
            }
        }
        let mut tables = Vec::new();
        if let Some(tr) = tbls {
            for r in tr.rows {
                if r.len() >= 3 {
                    let schema = r[0].display_text();
                    let name = r[1].display_text();
                    let is_view = r[2].display_text().to_uppercase().contains("VIEW");
                    let cols = cols_by_tbl
                        .remove(&(schema.clone(), name.clone()))
                        .unwrap_or_default();
                    tables.push(TableMeta {
                        schema,
                        name,
                        is_view,
                        row_count_estimate: None,
                        size_bytes: None,
                        columns: cols,
                        ddl: None,
                    });
                }
            }
        }
        Ok(SchemaGraph {
            database_name: if self.file_path.is_empty() {
                ":memory:".into()
            } else {
                self.file_path.clone()
            },
            server_version: format!("DuckDB {}", ver),
            databases: vec!["main".into()],
            schemas: vec!["main".into()],
            tables,
            foreign_keys: Vec::new(),
            indexes: Vec::new(),
            triggers: Vec::new(),
        })
    }

    // ==================== 2. TRINO / PRESTO HTTP REST SQL ====================

    fn run_trino_query(&self, sql: &str) -> Result<QueryResult, String> {
        let started = Instant::now();
        let mut headers = vec![
            (
                "X-Trino-User",
                if self.username.is_empty() {
                    "trino".into()
                } else {
                    self.username.clone()
                },
            ),
            ("Content-Type", "text/plain".into()),
        ];
        if let Some((cat, sch)) = self.database.split_once('/') {
            if !cat.is_empty() {
                headers.push(("X-Trino-Catalog", cat.to_string()));
            }
            if !sch.is_empty() {
                headers.push(("X-Trino-Schema", sch.to_string()));
            }
        } else if !self.database.is_empty() {
            headers.push(("X-Trino-Catalog", self.database.clone()));
        }
        if let Some(auth) = self.basic_auth_header() {
            headers.push(auth);
        }

        let mut resp = self.http_json(
            "POST",
            "/v1/statement",
            &headers,
            Some(sql.trim().trim_end_matches(';')),
        )?;
        let mut columns: Vec<String> = Vec::new();
        let mut rows: Vec<Vec<CellValue>> = Vec::new();

        for _ in 0..25 {
            if let Some(err) = resp.get("error") {
                let msg = err
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Trino query failed");
                return Err(format!("Trino error: {}", msg));
            }
            if columns.is_empty() {
                if let Some(cols) = resp.get("columns").and_then(|v| v.as_array()) {
                    columns = cols
                        .iter()
                        .filter_map(|c| c.get("name").and_then(|v| v.as_str()).map(String::from))
                        .collect();
                }
            }
            if let Some(data) = resp.get("data").and_then(|v| v.as_array()) {
                for r in data {
                    if let Some(arr) = r.as_array() {
                        rows.push(arr.iter().map(json_to_cell).collect());
                    }
                }
            }
            let Some(next_uri) = resp.get("nextUri").and_then(|v| v.as_str()) else {
                break;
            };
            let next_path = url::Url::parse(next_uri)
                .map(|u| match u.query() {
                    Some(q) => format!("{}?{}", u.path(), q),
                    None => u.path().to_string(),
                })
                .unwrap_or_else(|_| next_uri.to_string());
            std::thread::sleep(Duration::from_millis(60));
            resp = self.http_json("GET", &next_path, &headers, None)?;
        }

        let message = format!("{} row(s) returned", rows.len());
        Ok(QueryResult {
            columns,
            rows,
            elapsed_ms: started.elapsed().as_millis() as u64,
            message,
            sql: sql.to_string(),
            source_schema: None,
            source_table: None,
        })
    }

    fn introspect_trino(&self) -> Result<SchemaGraph, String> {
        let mut tables = Vec::new();
        let mut databases = Vec::new();

        if let Some((cat, sch)) = self.database.split_once('/') {
            let dot_schema = format!("{}.{}", cat, sch);
            databases.push(dot_schema.clone());
            if let Ok(r) = self.run_trino_query("SHOW TABLES") {
                for row in r.rows {
                    if let Some(first) = row.first() {
                        tables.push(TableMeta {
                            schema: dot_schema.clone(),
                            name: first.display_text(),
                            is_view: false,
                            row_count_estimate: None,
                        size_bytes: None,
                            columns: Vec::new(),
                            ddl: None,
                        });
                    }
                }
            }
        } else {
            let catalogs: Vec<String> = if !self.database.is_empty() {
                vec![self.database.clone()]
            } else {
                self.run_trino_query("SHOW CATALOGS")
                    .ok()
                    .map(|r| {
                        r.rows
                            .into_iter()
                            .filter_map(|row| row.first().map(|c| c.display_text()))
                            .filter(|c| c != "system")
                            .take(10)
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let deadline = Instant::now() + Duration::from_secs(5);
            for cat in catalogs {
                if Instant::now() >= deadline {
                    break;
                }
                if let Ok(sch_res) =
                    self.run_trino_query(&format!("SHOW SCHEMAS FROM \"{}\"", cat.replace('"', "\"\"")))
                {
                    for srow in sch_res.rows.into_iter().take(15) {
                        if Instant::now() >= deadline {
                            break;
                        }
                        let Some(sch_cell) = srow.first() else {
                            continue;
                        };
                        let sch = sch_cell.display_text();
                        if sch == "information_schema" {
                            continue;
                        }
                        let dot_schema = format!("{}.{}", cat, sch);
                        databases.push(dot_schema.clone());
                        if let Ok(tres) = self.run_trino_query(&format!(
                            "SHOW TABLES FROM \"{}\".\"{}\"",
                            cat.replace('"', "\"\""),
                            sch.replace('"', "\"\"")
                        )) {
                            for trow in tres.rows {
                                if let Some(tcell) = trow.first() {
                                    tables.push(TableMeta {
                                        schema: dot_schema.clone(),
                                        name: tcell.display_text(),
                                        is_view: false,
                                        row_count_estimate: None,
                        size_bytes: None,
                                        columns: Vec::new(),
                                        ddl: None,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }

        Ok(SchemaGraph {
            database_name: if self.database.is_empty() {
                "trino".into()
            } else {
                self.database.clone()
            },
            server_version: "Trino / Presto SQL".into(),
            schemas: databases.clone(),
            databases,
            tables,
            foreign_keys: Vec::new(),
            indexes: Vec::new(),
            triggers: Vec::new(),
        })
    }

    // ==================== 3. NEO4J GRAPH DB (HTTP CYPHER + SQL-TO-CYPHER) ====================

    fn run_neo4j_query(&self, raw: &str) -> Result<QueryResult, String> {
        let started = Instant::now();
        let trimmed = raw.trim().trim_end_matches(';').trim();
        let cypher = if trimmed.to_uppercase().starts_with("SELECT ") {
            if let Ok(sel) = parse_sql_select(trimmed) {
                let lim = sel.limit.unwrap_or(100);
                format!("MATCH (n:`{}`) RETURN n LIMIT {}", sel.collection, lim)
            } else {
                trimmed.to_string()
            }
        } else {
            trimmed.to_string()
        };

        let db = if self.database.is_empty() {
            "neo4j"
        } else {
            &self.database
        };
        let path = format!("/db/{}/tx/commit", db);
        let mut headers = vec![("Content-Type", "application/json".into())];
        if let Some(auth) = self.basic_auth_header() {
            headers.push(auth);
        }
        let body = serde_json::json!({
            "statements": [{ "statement": cypher }]
        })
        .to_string();

        let reply = self.http_json("POST", &path, &headers, Some(&body))?;
        if let Some(errs) = reply.get("errors").and_then(|v| v.as_array()) {
            if let Some(first) = errs.first() {
                let msg = first
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Neo4j Cypher error");
                return Err(format!("Neo4j error: {}", msg));
            }
        }

        let res0 = reply
            .pointer("/results/0")
            .cloned()
            .unwrap_or(Value::Null);
        let columns: Vec<String> = res0
            .get("columns")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        let rows: Vec<Vec<CellValue>> = res0
            .get("data")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|d| d.get("row").and_then(|v| v.as_array()))
                    .map(|r| r.iter().map(json_to_cell).collect())
                    .collect()
            })
            .unwrap_or_default();

        let message = format!("{} record(s) · Cypher", rows.len());
        Ok(QueryResult {
            columns,
            rows,
            elapsed_ms: started.elapsed().as_millis() as u64,
            message,
            sql: raw.to_string(),
            source_schema: Some(db.to_string()),
            source_table: None,
        })
    }

    fn introspect_neo4j(&self) -> Result<SchemaGraph, String> {
        let labels = self.run_neo4j_query("CALL db.labels()").ok();
        let mut tables = Vec::new();
        if let Some(lr) = labels {
            for r in lr.rows {
                if let Some(lbl) = r.first() {
                    tables.push(TableMeta {
                        schema: self.database.clone(),
                        name: lbl.display_text(),
                        is_view: false,
                        row_count_estimate: None,
                        size_bytes: None,
                        columns: vec![ColumnMeta {
                            name: "n".into(),
                            data_type: "Node".into(),
                            nullable: false,
                            is_primary_key: false,
                            is_foreign_key: false,
                            default_value: None,
                        }],
                        ddl: Some(format!(
                            "// Neo4j Node Label `{}`\nMATCH (n:`{}`) RETURN n LIMIT 50;",
                            lbl.display_text(),
                            lbl.display_text()
                        )),
                    });
                }
            }
        }
        Ok(SchemaGraph {
            database_name: self.database.clone(),
            server_version: "Neo4j Graph DB".into(),
            databases: vec![if self.database.is_empty() {
                "neo4j".into()
            } else {
                self.database.clone()
            }],
            schemas: Vec::new(),
            tables,
            foreign_keys: Vec::new(),
            indexes: Vec::new(),
            triggers: Vec::new(),
        })
    }

    // ==================== 4. INFLUXDB (HTTP INFLUXQL / FLUX) ====================

    fn run_influxdb_query_on_db(&self, db_override: Option<&str>, raw: &str) -> Result<QueryResult, String> {
        let started = Instant::now();
        let mut headers = Vec::new();
        if self.profile.auth.mode == AuthMode::BearerToken && !self.password.is_empty() {
            headers.push(("Authorization", format!("Bearer {}", self.password)));
        } else if !self.password.is_empty() && (self.username.is_empty() || self.profile.auth.mode == AuthMode::ApiKey) {
            headers.push(("Authorization", format!("Token {}", self.password)));
        } else if let Some(auth) = self.basic_auth_header() {
            headers.push(auth);
        }

        // Support qualified `SELECT * FROM "db"."measurement" ...` generated by Table Browser
        let mut effective_db = db_override.unwrap_or(&self.database).to_string();
        let mut effective_sql = raw.trim().trim_end_matches(';').to_string();
        if effective_sql.to_uppercase().starts_with("SELECT ") {
            if let Ok(sel) = parse_sql_select(&effective_sql) {
                if let Some(sch) = sel.schema {
                    effective_db = sch.clone();
                    let quoted_prefix = format!("\"{}\".", sch);
                    let plain_prefix = format!("{}.", sch);
                    effective_sql = effective_sql
                        .replacen(&quoted_prefix, "", 1)
                        .replacen(&plain_prefix, "", 1);
                }
            }
        }

        let mut ser = url::form_urlencoded::Serializer::new(String::new());
        if !effective_db.is_empty() {
            ser.append_pair("db", &effective_db);
        }
        ser.append_pair("q", &effective_sql);
        let path = format!("/query?{}", ser.finish());
        let reply = self.http_json("GET", &path, &headers, None)?;
        let series = reply
            .pointer("/results/0/series/0")
            .cloned()
            .unwrap_or(Value::Null);
        let columns: Vec<String> = series
            .get("columns")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
            .unwrap_or_default();
        let rows: Vec<Vec<CellValue>> = series
            .get("values")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|r| r.as_array())
                    .map(|r| r.iter().map(json_to_cell).collect())
                    .collect()
            })
            .unwrap_or_default();
        let message = format!("{} point(s) returned", rows.len());
        Ok(QueryResult {
            columns,
            rows,
            elapsed_ms: started.elapsed().as_millis() as u64,
            message,
            sql: raw.to_string(),
            source_schema: Some(effective_db),
            source_table: None,
        })
    }

    fn run_influxdb_query(&self, raw: &str) -> Result<QueryResult, String> {
        self.run_influxdb_query_on_db(None, raw)
    }

    fn introspect_influxdb(&self) -> Result<SchemaGraph, String> {
        let dbs: Vec<String> = if !self.database.is_empty() {
            vec![self.database.clone()]
        } else {
            self.run_influxdb_query_on_db(Some(""), "SHOW DATABASES")
                .ok()
                .map(|r| {
                    r.rows
                        .into_iter()
                        .filter_map(|row| row.first().map(|c| c.display_text()))
                        .filter(|d| d != "_internal")
                        .collect()
                })
                .unwrap_or_default()
        };

        let mut tables = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        for db in &dbs {
            if Instant::now() >= deadline {
                break;
            }
            if let Ok(r) = self.run_influxdb_query_on_db(Some(db), "SHOW MEASUREMENTS") {
                for row in r.rows {
                    if let Some(m) = row.first() {
                        tables.push(TableMeta {
                            schema: db.clone(),
                            name: m.display_text(),
                            is_view: false,
                            row_count_estimate: None,
                        size_bytes: None,
                            columns: Vec::new(),
                            ddl: None,
                        });
                    }
                }
            }
        }
        Ok(SchemaGraph {
            database_name: if self.database.is_empty() {
                "influxdb".into()
            } else {
                self.database.clone()
            },
            server_version: "InfluxDB".into(),
            schemas: dbs.clone(),
            databases: dbs,
            tables,
            foreign_keys: Vec::new(),
            indexes: Vec::new(),
            triggers: Vec::new(),
        })
    }

    // ==================== 5. SNOWFLAKE SQL REST API V2 ====================

    fn run_snowflake_query(&self, sql: &str) -> Result<QueryResult, String> {
        let started = Instant::now();
        let token_type = match self.profile.auth.mode {
            AuthMode::SnowflakeKeyPair => "KEYPAIR_JWT",
            _ => "OAUTH",
        };
        let headers = vec![
            ("Content-Type", "application/json".into()),
            ("Authorization", format!("Bearer {}", self.password)),
            ("X-Snowflake-Authorization-Token-Type", token_type.into()),
        ];
        let mut body_map = serde_json::Map::new();
        body_map.insert(
            "statement".into(),
            Value::String(sql.trim().trim_end_matches(';').to_string()),
        );
        if !self.database.is_empty() {
            body_map.insert("database".into(), Value::String(self.database.clone()));
        }
        body_map.insert("timeout".into(), Value::Number(30.into()));
        let body = Value::Object(body_map).to_string();
        let reply = self.http_json("POST", "/api/v2/statements", &headers, Some(&body))?;
        let columns: Vec<String> = reply
            .pointer("/resultSetMetaData/rowType")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|c| c.get("name").and_then(|v| v.as_str()).map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        let rows: Vec<Vec<CellValue>> = reply
            .get("data")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|r| r.as_array())
                    .map(|r| r.iter().map(json_to_cell).collect())
                    .collect()
            })
            .unwrap_or_default();
        let message = format!("{} row(s) returned", rows.len());
        Ok(QueryResult {
            columns,
            rows,
            elapsed_ms: started.elapsed().as_millis() as u64,
            message,
            sql: sql.to_string(),
            source_schema: Some(self.database.clone()),
            source_table: None,
        })
    }

    // ==================== 6. GOOGLE BIGQUERY REST API V2 ====================

    fn run_bigquery_query(&self, sql: &str) -> Result<QueryResult, String> {
        let started = Instant::now();
        let project = self.database.split('/').next().unwrap_or(&self.database);
        if project.is_empty() {
            return Err("Enter your GCP Project ID (or `project/dataset`) in the Project / Dataset field.".into());
        }
        let headers = vec![
            ("Content-Type", "application/json".into()),
            ("Authorization", format!("Bearer {}", self.password)),
        ];
        let path = format!("/bigquery/v2/projects/{}/queries", project);
        let body = serde_json::json!({
            "query": sql,
            "useLegacySql": false
        })
        .to_string();
        let reply = self.http_json("POST", &path, &headers, Some(&body))?;
        let columns: Vec<String> = reply
            .pointer("/schema/fields")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|f| f.get("name").and_then(|v| v.as_str()).map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        let rows: Vec<Vec<CellValue>> = reply
            .get("rows")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|r| r.get("f").and_then(|v| v.as_array()))
                    .map(|cells| {
                        cells
                            .iter()
                            .map(|c| c.get("v").map(json_to_cell).unwrap_or(CellValue::Null))
                            .collect()
                    })
                    .collect()
            })
            .unwrap_or_default();
        let message = format!("{} row(s) returned", rows.len());
        Ok(QueryResult {
            columns,
            rows,
            elapsed_ms: started.elapsed().as_millis() as u64,
            message,
            sql: sql.to_string(),
            source_schema: Some(project.to_string()),
            source_table: None,
        })
    }

    fn introspect_bigquery(&self) -> Result<SchemaGraph, String> {
        let (project, explicit_dataset) = match self.database.split_once('/') {
            Some((p, d)) if !d.trim().is_empty() => (p.trim(), Some(d.trim().to_string())),
            _ => (self.database.trim(), None),
        };
        let headers = vec![("Authorization", format!("Bearer {}", self.password))];

        let datasets: Vec<String> = if let Some(ds) = explicit_dataset {
            vec![ds]
        } else if !project.is_empty() {
            let path = format!("/bigquery/v2/projects/{}/datasets?maxResults=50", project);
            self.http_json("GET", &path, &headers, None)
                .ok()
                .and_then(|v| v.get("datasets").and_then(|a| a.as_array()).cloned())
                .unwrap_or_default()
                .into_iter()
                .filter_map(|d| {
                    d.pointer("/datasetReference/datasetId")
                        .and_then(|v| v.as_str())
                        .map(String::from)
                })
                .collect()
        } else {
            Vec::new()
        };

        let mut tables = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        for ds in datasets.iter().take(20) {
            if Instant::now() >= deadline {
                break;
            }
            let path = format!(
                "/bigquery/v2/projects/{}/datasets/{}/tables?maxResults=100",
                project, ds
            );
            if let Ok(resp) = self.http_json("GET", &path, &headers, None) {
                if let Some(arr) = resp.get("tables").and_then(|v| v.as_array()) {
                    for t in arr {
                        let Some(tid) = t
                            .pointer("/tableReference/tableId")
                            .and_then(|v| v.as_str())
                        else {
                            continue;
                        };
                        let ttype = t.get("type").and_then(|v| v.as_str()).unwrap_or("TABLE");
                        tables.push(TableMeta {
                            schema: ds.clone(),
                            name: tid.to_string(),
                            is_view: ttype.to_uppercase().contains("VIEW"),
                            row_count_estimate: None,
                        size_bytes: None,
                            columns: Vec::new(),
                            ddl: None,
                        });
                    }
                }
            }
        }

        Ok(SchemaGraph {
            database_name: self.database.clone(),
            server_version: "Google BigQuery API v2".into(),
            schemas: datasets.clone(),
            databases: datasets,
            tables,
            foreign_keys: Vec::new(),
            indexes: Vec::new(),
            triggers: Vec::new(),
        })
    }

    // ==================== 7. DATABRICKS SQL STATEMENT EXECUTION API ====================

    fn run_databricks_query(&self, sql: &str) -> Result<QueryResult, String> {
        let started = Instant::now();
        let headers = vec![
            ("Content-Type", "application/json".into()),
            ("Authorization", format!("Bearer {}", self.password)),
        ];
        let body = serde_json::json!({
            "warehouse_id": self.database,
            "statement": sql.trim().trim_end_matches(';'),
            "wait_timeout": "25s"
        })
        .to_string();
        let reply = self.http_json("POST", "/api/2.0/sql/statements", &headers, Some(&body))?;
        let columns: Vec<String> = reply
            .pointer("/manifest/schema/columns")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|c| c.get("name").and_then(|v| v.as_str()).map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        let rows: Vec<Vec<CellValue>> = reply
            .pointer("/result/data_array")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|r| r.as_array())
                    .map(|r| r.iter().map(json_to_cell).collect())
                    .collect()
            })
            .unwrap_or_default();
        let message = format!("{} row(s) returned", rows.len());
        Ok(QueryResult {
            columns,
            rows,
            elapsed_ms: started.elapsed().as_millis() as u64,
            message,
            sql: sql.to_string(),
            source_schema: Some(self.database.clone()),
            source_table: None,
        })
    }

    // ==================== 8. ORACLE ORDS REST-ENABLED SQL ====================

    fn run_oracle_ords_query(&self, sql: &str) -> Result<QueryResult, String> {
        let started = Instant::now();
        let schema = if self.username.is_empty() {
            "hr".to_string()
        } else {
            self.username.to_lowercase()
        };
        let path = format!("/ords/{}/_/sql", schema);
        let mut headers = vec![("Content-Type", "application/sql".into())];
        if let Some(auth) = self.basic_auth_header() {
            headers.push(auth);
        }
        let reply = self.http_json("POST", &path, &headers, Some(sql))?;
        let item0 = reply.pointer("/items/0").cloned().unwrap_or(Value::Null);
        let rs0 = item0
            .pointer("/resultSet")
            .cloned()
            .unwrap_or(Value::Null);
        let docs: Vec<Value> = rs0
            .get("items")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(documents_to_query_result(
            &docs,
            &[],
            started.elapsed().as_millis() as u64,
            sql.to_string(),
            Some(schema),
            None,
            Some("Oracle ORDS REST SQL".into()),
        ))
    }

    fn introspect_oracle_ords(&self) -> Result<SchemaGraph, String> {
        let owner = self.username.to_uppercase();
        let mut tables = Vec::new();
        let mut cols_by_tbl: std::collections::HashMap<String, Vec<ColumnMeta>> =
            std::collections::HashMap::new();

        if let Ok(cr) = self.run_oracle_ords_query(
            "SELECT table_name, column_name, data_type, nullable FROM user_tab_columns ORDER BY table_name, column_id",
        ) {
            for row in cr.rows {
                if row.len() >= 4 {
                    cols_by_tbl
                        .entry(row[0].display_text())
                        .or_default()
                        .push(ColumnMeta {
                            name: row[1].display_text(),
                            data_type: row[2].display_text(),
                            nullable: row[3].display_text().eq_ignore_ascii_case("Y"),
                            is_primary_key: false,
                            is_foreign_key: false,
                            default_value: None,
                        });
                }
            }
        }

        if let Ok(r) =
            self.run_oracle_ords_query("SELECT table_name FROM user_tables ORDER BY table_name")
        {
            for row in r.rows {
                if let Some(t) = row.first() {
                    let tname = t.display_text();
                    let columns = cols_by_tbl.remove(&tname).unwrap_or_default();
                    tables.push(TableMeta {
                        schema: owner.clone(),
                        name: tname,
                        is_view: false,
                        row_count_estimate: None,
                        size_bytes: None,
                        columns,
                        ddl: None,
                    });
                }
            }
        }
        if let Ok(vr) =
            self.run_oracle_ords_query("SELECT view_name FROM user_views ORDER BY view_name")
        {
            for row in vr.rows {
                if let Some(v) = row.first() {
                    let vname = v.display_text();
                    let columns = cols_by_tbl.remove(&vname).unwrap_or_default();
                    tables.push(TableMeta {
                        schema: owner.clone(),
                        name: vname,
                        is_view: true,
                        row_count_estimate: None,
                        size_bytes: None,
                        columns,
                        ddl: None,
                    });
                }
            }
        }
        Ok(SchemaGraph {
            database_name: self.database.clone(),
            server_version: "Oracle Database (ORDS)".into(),
            schemas: vec![owner.clone()],
            databases: vec![owner],
            tables,
            foreign_keys: Vec::new(),
            indexes: Vec::new(),
            triggers: Vec::new(),
        })
    }

    fn introspect_snowflake(&self) -> Result<SchemaGraph, String> {
        let databases: Vec<String> = self
            .run_snowflake_query("SHOW DATABASES")
            .ok()
            .map(|r| {
                r.rows
                    .into_iter()
                    .filter_map(|row| row.get(1).or_else(|| row.first()).map(|c| c.display_text()))
                    .collect()
            })
            .unwrap_or_default();

        let show_sql = if self.database.is_empty() {
            "SHOW TABLES IN ACCOUNT"
        } else {
            "SHOW TABLES"
        };
        let mut tables = Vec::new();
        if let Ok(r) = self.run_snowflake_query(show_sql) {
            for row in r.rows {
                if let Some(name) = row.get(1).or_else(|| row.first()) {
                    let db_col = row.get(2).map(|c| c.display_text()).unwrap_or_default();
                    let sch_col = row.get(3).map(|c| c.display_text()).unwrap_or_default();
                    let schema = if !db_col.is_empty() && !sch_col.is_empty() {
                        format!("{}.{}", db_col, sch_col)
                    } else if !sch_col.is_empty() {
                        sch_col
                    } else {
                        self.database.clone()
                    };
                    tables.push(TableMeta {
                        schema,
                        name: name.display_text(),
                        is_view: false,
                        row_count_estimate: None,
                        size_bytes: None,
                        columns: Vec::new(),
                        ddl: None,
                    });
                }
            }
        }
        Ok(SchemaGraph {
            database_name: self.database.clone(),
            server_version: "Snowflake".into(),
            schemas: Vec::new(),
            databases,
            tables,
            foreign_keys: Vec::new(),
            indexes: Vec::new(),
            triggers: Vec::new(),
        })
    }

    fn introspect_databricks(&self) -> Result<SchemaGraph, String> {
        let databases: Vec<String> = self
            .run_databricks_query("SHOW SCHEMAS")
            .ok()
            .map(|r| {
                r.rows
                    .into_iter()
                    .filter_map(|row| row.first().map(|c| c.display_text()))
                    .filter(|s| s != "information_schema")
                    .collect()
            })
            .unwrap_or_default();

        let mut tables = Vec::new();
        if let Ok(r) = self.run_databricks_query("SHOW TABLES") {
            for row in r.rows {
                if row.len() >= 2 {
                    tables.push(TableMeta {
                        schema: row[0].display_text(),
                        name: row[1].display_text(),
                        is_view: false,
                        row_count_estimate: None,
                        size_bytes: None,
                        columns: Vec::new(),
                        ddl: None,
                    });
                } else if let Some(name) = row.first() {
                    tables.push(TableMeta {
                        schema: "default".into(),
                        name: name.display_text(),
                        is_view: false,
                        row_count_estimate: None,
                        size_bytes: None,
                        columns: Vec::new(),
                        ddl: None,
                    });
                }
            }
        }
        Ok(SchemaGraph {
            database_name: self.database.clone(),
            server_version: "Databricks SQL".into(),
            schemas: Vec::new(),
            databases,
            tables,
            foreign_keys: Vec::new(),
            indexes: Vec::new(),
            triggers: Vec::new(),
        })
    }
}
