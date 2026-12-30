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
                // Fast JDBC-style coordinator reachability & auth check (respects user query timeout)
                let probe_timeout = Duration::from_secs(client.profile.query_timeout_secs.max(20));
                let _ = client.run_trino_query_with_timeout("SELECT 1 AS ok", probe_timeout)?;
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

    fn base_prefixed_path(&self, path: &str) -> String {
        let pfx = self.profile.auth.url_path_prefix.trim().trim_end_matches('/');
        if pfx.is_empty() {
            path.to_string()
        } else {
            let norm_pfx = if pfx.starts_with('/') {
                pfx.to_string()
            } else {
                format!("/{}", pfx)
            };
            let norm_path = if path.starts_with('/') {
                path.to_string()
            } else {
                format!("/{}", path)
            };
            if norm_path.starts_with(&norm_pfx) {
                norm_path
            } else {
                format!("{}{}", norm_pfx, norm_path)
            }
        }
    }

    fn http_raw(
        &self,
        method: &str,
        path: &str,
        extra_headers: &[(&str, String)],
        body: Option<&str>,
    ) -> Result<(u16, String), String> {
        let path = &self.base_prefixed_path(path);
        let addr = format!("{}:{}", self.host, self.port);
        let sock = addr
            .to_socket_addrs()
            .map_err(|e| format!("DNS error ({}): {}", addr, e))?
            .next()
            .ok_or_else(|| format!("Could not resolve {}", addr))?;
        let tcp = TcpStream::connect_timeout(&sock, Duration::from_secs(10))
            .map_err(|e| format!("{} connect failed ({}): {}", self.engine.label(), addr, e))?;
        let read_secs = if self.profile.query_timeout_secs == 0 {
            300
        } else {
            self.profile.query_timeout_secs.clamp(15, 300)
        };
        let _ = tcp.set_read_timeout(Some(Duration::from_secs(read_secs)));
        let _ = tcp.set_write_timeout(Some(Duration::from_secs(10)));

        let body_s = body.unwrap_or("");
        let host_hdr = if (self.use_tls && self.port == 443) || (!self.use_tls && self.port == 80) {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        };

        let mut req = format!(
            "{} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nAccept: application/json\r\nAccept-Encoding: identity\r\nUser-Agent: DataAnvil/1.2\r\n",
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
        let path = &self.base_prefixed_path(path);
        let addr = format!("{}:{}", self.host, self.port);
        let sock = addr
            .to_socket_addrs()
            .map_err(|e| format!("DNS error ({}): {}", addr, e))?
            .next()
            .ok_or_else(|| format!("Could not resolve {}", addr))?;
        let tcp = TcpStream::connect_timeout(&sock, Duration::from_secs(10))
            .map_err(|e| format!("{} connect failed ({}): {}", self.engine.label(), addr, e))?;
        let read_secs = if self.profile.query_timeout_secs == 0 {
            300
        } else {
            self.profile.query_timeout_secs.clamp(15, 300)
        };
        let _ = tcp.set_read_timeout(Some(Duration::from_secs(read_secs)));
        let _ = tcp.set_write_timeout(Some(Duration::from_secs(10)));

        let body_s = body.unwrap_or("");
        let host_hdr = if (self.use_tls && self.port == 443) || (!self.use_tls && self.port == 80) {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        };

        let mut req = format!(
            "{} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nAccept: application/json\r\nAccept-Encoding: identity\r\nUser-Agent: DataAnvil/1.2\r\n",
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
        let bin = if !self.profile.auth.cli_binary_path.trim().is_empty() {
            self.profile.auth.cli_binary_path.trim()
        } else {
            "duckdb"
        };
        let mut cmd = Command::new(bin);
        cmd.args([target, "-json", "-c", sql]);
        #[cfg(windows)]
        {
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let out = cmd.output().map_err(|_| {
            format!(
                "DuckDB CLI (`{}`) was not found. Install via `winget install DuckDB.cli` or set its path in Driver & Advanced tab.",
                bin
            )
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
            catalog_schemas: Default::default(),
            tables,
            foreign_keys: Vec::new(),
            indexes: Vec::new(),
            triggers: Vec::new(),
        })
    }

    // ==================== 2. TRINO / PRESTO HTTP REST SQL (JDBC-STYLE LAZY METADATA) ====================

    fn trino_headers(&self) -> Vec<(&'static str, String)> {
        let source_name = if self.profile.auth.application_name.trim().is_empty() {
            "DataAnvil".to_string()
        } else {
            self.profile.auth.application_name.trim().to_string()
        };
        let mut headers = vec![
            (
                "X-Trino-User",
                if self.username.is_empty() {
                    "trino".into()
                } else {
                    self.username.clone()
                },
            ),
            ("X-Trino-Source", source_name),
            ("Content-Type", "text/plain".into()),
        ];
        if let Some((cat, sch)) = self
            .database
            .split_once('/')
            .or_else(|| self.database.split_once('.'))
        {
            if !cat.trim().is_empty() {
                headers.push(("X-Trino-Catalog", cat.trim().to_string()));
            }
            if !sch.trim().is_empty() {
                headers.push(("X-Trino-Schema", sch.trim().to_string()));
            }
        } else if !self.database.trim().is_empty() {
            headers.push(("X-Trino-Catalog", self.database.trim().to_string()));
        }
        match self.profile.auth.mode {
            AuthMode::BearerToken | AuthMode::ApiKey => {
                if !self.password.is_empty() {
                    headers.push(("Authorization", format!("Bearer {}", self.password)));
                }
            }
            _ => {
                if let Some(auth) = self.basic_auth_header() {
                    headers.push(auth);
                }
            }
        }
        headers
    }

    fn trino_server_version(&self) -> String {
        let headers = self.trino_headers();
        if let Ok(info) = self.http_json("GET", "/v1/info", &headers, None) {
            if let Some(ver) = info.pointer("/nodeVersion/version").and_then(|v| v.as_str()) {
                return format!("Trino {}", ver);
            }
        }
        "Trino / Presto SQL".into()
    }

    fn run_trino_query(&self, sql: &str) -> Result<QueryResult, String> {
        let secs = if self.profile.query_timeout_secs == 0 {
            120
        } else {
            self.profile.query_timeout_secs.max(15)
        };
        self.run_trino_query_with_timeout(sql, Duration::from_secs(secs))
    }

    /// Full Trino HTTP statement client (matches `io.trino:trino-jdbc` `StatementClientV1`):
    /// polls `nextUri` with adaptive backoff up to `timeout` and sends `DELETE nextUri` on timeout
    /// so zero zombie queries leak on the coordinator.
    fn run_trino_query_with_timeout(
        &self,
        sql: &str,
        timeout: Duration,
    ) -> Result<QueryResult, String> {
        let started = Instant::now();
        let deadline = started + timeout;
        let headers = self.trino_headers();

        let mut resp = self.http_json(
            "POST",
            "/v1/statement",
            &headers,
            Some(sql.trim().trim_end_matches(';')),
        )?;
        let mut columns: Vec<String> = Vec::new();
        let mut rows: Vec<Vec<CellValue>> = Vec::new();
        let mut empty_polls = 0u32;

        loop {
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
            let mut got_data = false;
            if let Some(data) = resp.get("data").and_then(|v| v.as_array()) {
                if !data.is_empty() {
                    got_data = true;
                }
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

            if Instant::now() >= deadline {
                // Cancel in-flight query cleanly on coordinator just like trino-jdbc
                let _ = self.http_raw("DELETE", &next_path, &headers, None);
                return Err(format!(
                    "Trino query timed out after {}s (cancelled cleanly on coordinator).",
                    timeout.as_secs()
                ));
            }

            if got_data {
                empty_polls = 0;
                std::thread::sleep(Duration::from_millis(15));
            } else {
                empty_polls = empty_polls.saturating_add(1);
                let delay_ms = match empty_polls {
                    1..=3 => 40,
                    4..=10 => 100,
                    _ => 220,
                };
                std::thread::sleep(Duration::from_millis(delay_ms));
            }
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

    /// JDBC-style instant Trino introspection: ONLY fetches top-level catalogs (`SHOW CATALOGS`) on connect!
    /// Schemas, tables, and columns are lazy-loaded on expand so 10 catalogs & 5,000+ tables connect in < 300ms.
    fn introspect_trino(&self) -> Result<SchemaGraph, String> {
        let server_version = self.trino_server_version();
        let mut catalog_schemas = std::collections::BTreeMap::new();
        let mut tables = Vec::new();
        let databases: Vec<String>;

        if let Some((cat, sch)) = self
            .database
            .split_once('/')
            .or_else(|| self.database.split_once('.'))
        {
            let cat = cat.trim().to_string();
            let sch = sch.trim().to_string();
            databases = vec![cat.clone()];
            if !sch.is_empty() {
                catalog_schemas.insert(cat.clone(), vec![sch.clone()]);
                if let Ok(tbls) = self.list_trino_schema_tables(&cat, &sch) {
                    tables = tbls;
                }
            }
        } else if !self.database.trim().is_empty() {
            databases = vec![self.database.trim().to_string()];
        } else {
            // Single lightweight query (JDBC DatabaseMetaData.getCatalogs) — zero schema/table scan on connect!
            let cat_timeout = Duration::from_secs(self.profile.query_timeout_secs.max(25));
            databases = self
                .run_trino_query_with_timeout("SHOW CATALOGS", cat_timeout)?
                .rows
                .into_iter()
                .filter_map(|row| row.first().map(|c| c.display_text()))
                .filter(|c| !c.trim().is_empty() && c != "system")
                .collect();
        }

        let db_label = if !self.database.trim().is_empty() {
            self.database.trim().to_string()
        } else if !databases.is_empty() {
            format!("{} catalogs", databases.len())
        } else {
            "trino".into()
        };

        Ok(SchemaGraph {
            database_name: db_label,
            server_version,
            schemas: Vec::new(),
            catalog_schemas,
            databases,
            tables,
            foreign_keys: Vec::new(),
            indexes: Vec::new(),
            triggers: Vec::new(),
        })
    }

    fn list_trino_schema_tables(&self, cat: &str, sch: &str) -> Result<Vec<TableMeta>, String> {
        let dot_schema = format!("{}.{}", cat, sch);
        let q_cat = cat.replace('"', "\"\"");
        let q_sch_lit = sch.replace('\'', "''");
        let info_sql = format!(
            "SELECT table_name, table_type FROM \"{}\".information_schema.tables WHERE table_schema = '{}' ORDER BY table_name",
            q_cat, q_sch_lit
        );
        let tbl_timeout = Duration::from_secs(self.profile.query_timeout_secs.max(45));
        if let Ok(res) = self.run_trino_query_with_timeout(&info_sql, tbl_timeout) {
            if !res.rows.is_empty() {
                return Ok(res
                    .rows
                    .into_iter()
                    .filter_map(|r| {
                        let name = r.first()?.display_text();
                        let ttype = r.get(1).map(|c| c.display_text()).unwrap_or_default();
                        Some(TableMeta {
                            schema: dot_schema.clone(),
                            name,
                            is_view: ttype.to_uppercase().contains("VIEW"),
                            row_count_estimate: None,
                            size_bytes: None,
                            columns: Vec::new(),
                            ddl: None,
                        })
                    })
                    .collect());
            }
        }

        // Fallback to `SHOW TABLES FROM "cat"."sch"` for connectors without information_schema support
        let show_sql = format!(
            "SHOW TABLES FROM \"{}\".\"{}\"",
            q_cat,
            sch.replace('"', "\"\"")
        );
        let res = self.run_trino_query_with_timeout(&show_sql, tbl_timeout)?;
        Ok(res
            .rows
            .into_iter()
            .filter_map(|r| {
                let name = r.first()?.display_text();
                Some(TableMeta {
                    schema: dot_schema.clone(),
                    name,
                    is_view: false,
                    row_count_estimate: None,
                    size_bytes: None,
                    columns: Vec::new(),
                    ddl: None,
                })
            })
            .collect())
    }

    /// JDBC `DatabaseMetaData.getSchemas(catalog)` — lazy-loads schemas inside a single catalog on expand!
    pub fn list_catalog_schemas(&self, catalog: &str) -> Result<Vec<String>, String> {
        match self.engine {
            EngineKind::Trino => {
                let sql = format!("SHOW SCHEMAS FROM \"{}\"", catalog.replace('"', "\"\""));
                let sch_timeout = Duration::from_secs(self.profile.query_timeout_secs.max(30));
                let res = self.run_trino_query_with_timeout(&sql, sch_timeout)?;
                Ok(res
                    .rows
                    .into_iter()
                    .filter_map(|r| r.first().map(|c| c.display_text()))
                    .filter(|s| !s.trim().is_empty() && s != "information_schema")
                    .collect())
            }
            EngineKind::Snowflake => {
                let sql = format!(
                    "SHOW SCHEMAS IN DATABASE \"{}\"",
                    catalog.replace('"', "\"\"")
                );
                let res = self.run_snowflake_query(&sql)?;
                Ok(res
                    .rows
                    .into_iter()
                    .filter_map(|r| r.get(1).or_else(|| r.first()).map(|c| c.display_text()))
                    .filter(|s| !s.eq_ignore_ascii_case("INFORMATION_SCHEMA"))
                    .collect())
            }
            EngineKind::Databricks => {
                let sql = format!("SHOW SCHEMAS IN `{}`", catalog.replace('`', "``"));
                let res = self.run_databricks_query(&sql)?;
                Ok(res
                    .rows
                    .into_iter()
                    .filter_map(|r| r.first().map(|c| c.display_text()))
                    .filter(|s| !s.eq_ignore_ascii_case("information_schema"))
                    .collect())
            }
            _ => Ok(Vec::new()),
        }
    }

    /// JDBC `DatabaseMetaData.getTables(catalog, schema)` — lazy-loads tables & views for one schema on expand!
    pub fn list_schema_tables(&self, target_key: &str) -> Result<Vec<TableMeta>, String> {
        match self.engine {
            EngineKind::Trino => {
                if let Some((cat, sch)) = target_key.split_once('.') {
                    self.list_trino_schema_tables(cat, sch)
                } else {
                    Err("Trino schema key must be `catalog.schema`.".into())
                }
            }
            EngineKind::Snowflake => {
                let (db, sch) = target_key
                    .split_once('.')
                    .unwrap_or((self.database.as_str(), target_key));
                let sql = format!(
                    "SHOW TABLES IN SCHEMA \"{}\".\"{}\"",
                    db.replace('"', "\"\""),
                    sch.replace('"', "\"\"")
                );
                let res = self.run_snowflake_query(&sql)?;
                Ok(res
                    .rows
                    .into_iter()
                    .filter_map(|r| {
                        let name = r.get(1).or_else(|| r.first())?.display_text();
                        Some(TableMeta {
                            schema: target_key.to_string(),
                            name,
                            is_view: false,
                            row_count_estimate: None,
                            size_bytes: None,
                            columns: Vec::new(),
                            ddl: None,
                        })
                    })
                    .collect())
            }
            EngineKind::Databricks => {
                let sql = if let Some((cat, sch)) = target_key.split_once('.') {
                    format!(
                        "SHOW TABLES IN `{}`.`{}`",
                        cat.replace('`', "``"),
                        sch.replace('`', "``")
                    )
                } else {
                    format!("SHOW TABLES IN `{}`", target_key.replace('`', "``"))
                };
                let res = self.run_databricks_query(&sql)?;
                Ok(res
                    .rows
                    .into_iter()
                    .filter_map(|r| {
                        let name = if r.len() >= 2 {
                            r[1].display_text()
                        } else {
                            r.first()?.display_text()
                        };
                        Some(TableMeta {
                            schema: target_key.to_string(),
                            name,
                            is_view: false,
                            row_count_estimate: None,
                            size_bytes: None,
                            columns: Vec::new(),
                            ddl: None,
                        })
                    })
                    .collect())
            }
            EngineKind::BigQuery => {
                let project = self.database.split('/').next().unwrap_or("").trim();
                let headers = vec![("Authorization", format!("Bearer {}", self.password))];
                let path = format!(
                    "/bigquery/v2/projects/{}/datasets/{}/tables?maxResults=500",
                    project, target_key
                );
                let resp = self.http_json("GET", &path, &headers, None)?;
                let mut tables = Vec::new();
                if let Some(arr) = resp.get("tables").and_then(|v| v.as_array()) {
                    for t in arr {
                        if let Some(tid) = t
                            .pointer("/tableReference/tableId")
                            .and_then(|v| v.as_str())
                        {
                            let ttype = t.get("type").and_then(|v| v.as_str()).unwrap_or("TABLE");
                            tables.push(TableMeta {
                                schema: target_key.to_string(),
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
                Ok(tables)
            }
            _ => Ok(Vec::new()),
        }
    }

    /// JDBC `DatabaseMetaData.getColumns(catalog, schema, table)` — lazy-loads columns for 1 table on expand!
    pub fn list_table_columns(&self, schema: &str, table: &str) -> Result<Vec<ColumnMeta>, String> {
        let quoted_schema = schema
            .split('.')
            .filter(|s| !s.trim().is_empty())
            .map(|s| self.engine.quote_ident(s.trim()))
            .collect::<Vec<_>>()
            .join(".");
        let qual = if quoted_schema.is_empty() {
            self.engine.quote_ident(table)
        } else {
            format!("{}.{}", quoted_schema, self.engine.quote_ident(table))
        };
        match self.engine {
            EngineKind::Trino => {
                let res = self.run_trino_query_with_timeout(
                    &format!("SHOW COLUMNS FROM {}", qual),
                    Duration::from_secs(15),
                )?;
                Ok(res
                    .rows
                    .into_iter()
                    .filter_map(|r| {
                        let name = r.first()?.display_text();
                        let data_type = r
                            .get(1)
                            .map(|c| c.display_text())
                            .unwrap_or_else(|| "varchar".into());
                        Some(ColumnMeta {
                            name,
                            data_type,
                            nullable: true,
                            is_primary_key: false,
                            is_foreign_key: false,
                            default_value: None,
                        })
                    })
                    .collect())
            }
            EngineKind::Snowflake => {
                let res = self.run_snowflake_query(&format!("DESCRIBE TABLE {}", qual))?;
                Ok(res
                    .rows
                    .into_iter()
                    .filter_map(|r| {
                        let name = r.first()?.display_text();
                        let data_type = r
                            .get(1)
                            .map(|c| c.display_text())
                            .unwrap_or_else(|| "VARCHAR".into());
                        let nullable = r
                            .get(3)
                            .map(|c| c.display_text().eq_ignore_ascii_case("Y"))
                            .unwrap_or(true);
                        let is_pk = r
                            .get(5)
                            .map(|c| c.display_text().eq_ignore_ascii_case("Y"))
                            .unwrap_or(false);
                        Some(ColumnMeta {
                            name,
                            data_type,
                            nullable,
                            is_primary_key: is_pk,
                            is_foreign_key: false,
                            default_value: None,
                        })
                    })
                    .collect())
            }
            EngineKind::Databricks => {
                let res = self.run_databricks_query(&format!("DESCRIBE TABLE {}", qual))?;
                Ok(res
                    .rows
                    .into_iter()
                    .filter_map(|r| {
                        let name = r.first()?.display_text();
                        if name.trim().is_empty() || name.starts_with('#') {
                            return None;
                        }
                        let data_type = r
                            .get(1)
                            .map(|c| c.display_text())
                            .unwrap_or_else(|| "STRING".into());
                        Some(ColumnMeta {
                            name,
                            data_type,
                            nullable: true,
                            is_primary_key: false,
                            is_foreign_key: false,
                            default_value: None,
                        })
                    })
                    .collect())
            }
            _ => Ok(Vec::new()),
        }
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
        if matches!(self.profile.auth.mode, AuthMode::BearerToken | AuthMode::ApiKey)
            && !self.password.is_empty()
        {
            headers.push(("Authorization", format!("Bearer {}", self.password)));
        } else if let Some(auth) = self.basic_auth_header() {
            headers.push(auth);
        }
        let body = serde_json::json!({
            "statements": [{ "statement": cypher }]
        })
        .to_string();

        // Try Neo4j 4.x/5.x endpoint first; fallback to Neo4j 3.x `/db/data/transaction/commit`
        let reply = match self.http_json("POST", &path, &headers, Some(&body)) {
            Ok(v) => v,
            Err(e) if e.contains("HTTP 404") => {
                self.http_json("POST", "/db/data/transaction/commit", &headers, Some(&body))?
            }
            Err(e) => return Err(e),
        };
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
            catalog_schemas: Default::default(),
            tables,
            foreign_keys: Vec::new(),
            indexes: Vec::new(),
            triggers: Vec::new(),
        })
    }

    // ==================== 4. INFLUXDB 1.x (InfluxQL) & 2.x (Flux) ====================

    fn influx_auth_headers(&self) -> Vec<(&'static str, String)> {
        if self.profile.auth.mode == AuthMode::BearerToken && !self.password.is_empty() {
            vec![("Authorization", format!("Bearer {}", self.password))]
        } else if !self.password.is_empty()
            && (self.username.is_empty() || self.profile.auth.mode == AuthMode::ApiKey)
        {
            vec![("Authorization", format!("Token {}", self.password))]
        } else if let Some(auth) = self.basic_auth_header() {
            vec![auth]
        } else {
            Vec::new()
        }
    }

    fn run_influxdb_flux_query(&self, flux: &str) -> Result<QueryResult, String> {
        let started = Instant::now();
        let org = if !self.profile.auth.cloud_schema.trim().is_empty() {
            self.profile.auth.cloud_schema.trim()
        } else if !self.username.trim().is_empty() {
            self.username.trim()
        } else {
            self.database.trim()
        };
        let mut ser = url::form_urlencoded::Serializer::new(String::new());
        if !org.is_empty() {
            ser.append_pair("org", org);
        }
        let qs = ser.finish();
        let path = if qs.is_empty() {
            "/api/v2/query".to_string()
        } else {
            format!("/api/v2/query?{}", qs)
        };
        let mut headers = self.influx_auth_headers();
        headers.push(("Content-Type", "application/json".into()));
        headers.push(("Accept", "application/csv".into()));
        let body = serde_json::json!({
            "query": flux.trim(),
            "type": "flux",
            "dialect": {
                "annotations": ["datatype", "group", "default"],
                "header": true,
                "delimiter": ","
            }
        })
        .to_string();
        let (_status, csv_text) = self.http_raw("POST", &path, &headers, Some(&body))?;
        let (columns, rows) = parse_influx_flux_csv(&csv_text);
        let message = format!("{} point(s) returned · Flux", rows.len());
        Ok(QueryResult {
            columns,
            rows,
            elapsed_ms: started.elapsed().as_millis() as u64,
            message,
            sql: flux.to_string(),
            source_schema: (!org.is_empty()).then(|| org.to_string()),
            source_table: None,
        })
    }

    fn run_influxdb_query_on_db(&self, db_override: Option<&str>, raw: &str) -> Result<QueryResult, String> {
        let trimmed = raw.trim().trim_end_matches(';').trim();
        let lower = trimmed.to_ascii_lowercase();
        // Route native Flux scripts directly to InfluxDB 2.x `/api/v2/query`
        if lower.starts_with("from(") || lower.starts_with("import ") {
            return self.run_influxdb_flux_query(trimmed);
        }

        let started = Instant::now();
        let headers = self.influx_auth_headers();

        // Support qualified `SELECT * FROM "db"."measurement" ...` generated by Table Browser
        let mut effective_db = db_override.unwrap_or(&self.database).to_string();
        let mut effective_sql = trimmed.to_string();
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
        let mut dbs: Vec<String> = Vec::new();
        let mut is_v2 = false;
        let headers = self.influx_auth_headers();

        // Try InfluxDB 2.x `/api/v2/buckets` first when Token/Bearer auth is configured
        if matches!(self.profile.auth.mode, AuthMode::ApiKey | AuthMode::BearerToken) {
            if let Ok(resp) = self.http_json("GET", "/api/v2/buckets?limit=100", &headers, None) {
                if let Some(arr) = resp.get("buckets").and_then(|v| v.as_array()) {
                    for b in arr {
                        if let Some(name) = b.get("name").and_then(|v| v.as_str()) {
                            if !name.starts_with('_') {
                                dbs.push(name.to_string());
                            }
                        }
                    }
                    is_v2 = true;
                }
            }
        }

        if dbs.is_empty() {
            dbs = if !self.database.is_empty() {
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
        }

        let mut tables = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        for db in &dbs {
            if Instant::now() >= deadline {
                break;
            }
            if is_v2 {
                let flux = format!(
                    "import \"influxdata/influxdb/schema\"\nschema.measurements(bucket: \"{}\")",
                    db.replace('"', "")
                );
                if let Ok(r) = self.run_influxdb_flux_query(&flux) {
                    for row in r.rows {
                        if let Some(m) = row.last() {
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
            } else if let Ok(r) = self.run_influxdb_query_on_db(Some(db), "SHOW MEASUREMENTS") {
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
            server_version: if is_v2 { "InfluxDB 2.x (Flux)".into() } else { "InfluxDB 1.x".into() },
            schemas: dbs.clone(),
            catalog_schemas: Default::default(),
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
        if !self.profile.auth.cloud_warehouse.trim().is_empty() {
            body_map.insert(
                "warehouse".into(),
                Value::String(self.profile.auth.cloud_warehouse.trim().to_string()),
            );
        }
        if !self.profile.auth.cloud_role.trim().is_empty() {
            body_map.insert(
                "role".into(),
                Value::String(self.profile.auth.cloud_role.trim().to_string()),
            );
        }
        if !self.profile.auth.cloud_schema.trim().is_empty() {
            body_map.insert(
                "schema".into(),
                Value::String(self.profile.auth.cloud_schema.trim().to_string()),
            );
        }
        body_map.insert("timeout".into(), Value::Number(self.profile.query_timeout_secs.clamp(15, 300).into()));
        let body = Value::Object(body_map).to_string();
        let mut reply = self.http_json("POST", "/api/v2/statements", &headers, Some(&body))?;
        // Poll async statementHandle when Snowflake returns 202 / executing status
        let deadline = Instant::now() + Duration::from_secs(self.profile.query_timeout_secs.clamp(20, 120));
        while reply.get("data").is_none()
            && reply.get("code").and_then(|c| c.as_str()) == Some("333334")
            && Instant::now() < deadline
        {
            if let Some(handle) = reply.get("statementHandle").and_then(|h| h.as_str()) {
                std::thread::sleep(Duration::from_millis(250));
                let poll_path = format!("/api/v2/statements/{}", handle);
                reply = self.http_json("GET", &poll_path, &headers, None)?;
            } else {
                break;
            }
        }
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
        let mut body_obj = serde_json::json!({
            "query": sql,
            "useLegacySql": false
        });
        if !self.profile.auth.cloud_location.trim().is_empty() {
            body_obj["location"] = Value::String(self.profile.auth.cloud_location.trim().to_string());
        }
        let body = body_obj.to_string();
        let mut reply = self.http_json("POST", &path, &headers, Some(&body))?;
        // Poll long-running BigQuery jobs until `jobComplete == true`
        let deadline = Instant::now() + Duration::from_secs(self.profile.query_timeout_secs.clamp(20, 120));
        while reply.get("jobComplete").and_then(|b| b.as_bool()) == Some(false)
            && Instant::now() < deadline
        {
            if let Some(job_id) = reply.pointer("/jobReference/jobId").and_then(|v| v.as_str()) {
                std::thread::sleep(Duration::from_millis(250));
                let loc_q = if !self.profile.auth.cloud_location.trim().is_empty() {
                    format!("?location={}", self.profile.auth.cloud_location.trim())
                } else {
                    String::new()
                };
                let poll_path = format!("/bigquery/v2/projects/{}/queries/{}{}", project, job_id, loc_q);
                reply = self.http_json("GET", &poll_path, &headers, None)?;
            } else {
                break;
            }
        }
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

        // JDBC-style lazy BigQuery discovery: return datasets immediately on connect;
        // tables are loaded on demand when a dataset is expanded (or immediately if 1 dataset chosen).
        let tables = if datasets.len() == 1 {
            self.list_schema_tables(&datasets[0]).unwrap_or_default()
        } else {
            Vec::new()
        };

        Ok(SchemaGraph {
            database_name: self.database.clone(),
            server_version: "Google BigQuery API v2".into(),
            schemas: datasets.clone(),
            catalog_schemas: std::collections::BTreeMap::new(),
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
        // Accept full Databricks HTTP path (`/sql/1.0/warehouses/<id>`) or bare warehouse ID
        let warehouse_id = self
            .database
            .trim()
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or(self.database.trim());
        let mut body_obj = serde_json::json!({
            "warehouse_id": warehouse_id,
            "statement": sql.trim().trim_end_matches(';'),
            "wait_timeout": "25s"
        });
        if !self.profile.auth.cloud_schema.trim().is_empty() {
            body_obj["schema"] = Value::String(self.profile.auth.cloud_schema.trim().to_string());
        }
        let body = body_obj.to_string();
        let mut reply = self.http_json("POST", "/api/2.0/sql/statements", &headers, Some(&body))?;
        let deadline = Instant::now() + Duration::from_secs(self.profile.query_timeout_secs.clamp(25, 180));
        while matches!(
            reply.pointer("/status/state").and_then(|v| v.as_str()),
            Some("PENDING" | "RUNNING")
        ) && Instant::now() < deadline
        {
            if let Some(stmt_id) = reply.get("statement_id").and_then(|v| v.as_str()) {
                std::thread::sleep(Duration::from_millis(300));
                let poll_path = format!("/api/2.0/sql/statements/{}", stmt_id);
                reply = self.http_json("GET", &poll_path, &headers, None)?;
            } else {
                break;
            }
        }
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
        let schema = if !self.profile.auth.cloud_schema.trim().is_empty() {
            self.profile.auth.cloud_schema.trim().to_lowercase()
        } else if self.username.is_empty() {
            "hr".to_string()
        } else {
            self.username.to_lowercase()
        };
        let pfx_lower = self.profile.auth.url_path_prefix.trim().to_ascii_lowercase();
        let path = if pfx_lower.ends_with("/_/sql") {
            String::new()
        } else if pfx_lower.contains("/ords/") && pfx_lower.trim_end_matches('/') != "/ords" {
            "/_/sql".to_string()
        } else {
            format!("/ords/{}/_/sql", schema)
        };
        let mut headers = vec![("Content-Type", "application/sql".into())];
        if matches!(self.profile.auth.mode, AuthMode::BearerToken | AuthMode::ApiKey)
            && !self.password.is_empty()
        {
            headers.push(("Authorization", format!("Bearer {}", self.password)));
        } else if let Some(auth) = self.basic_auth_header() {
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
        let owner = if !self.profile.auth.cloud_schema.trim().is_empty() {
            self.profile.auth.cloud_schema.trim().to_uppercase()
        } else {
            self.username.to_uppercase()
        };
        let mut schemas: Vec<String> = Vec::new();
        if let Ok(ur) = self.run_oracle_ords_query("SELECT username FROM all_users ORDER BY username") {
            for row in ur.rows {
                if let Some(u) = row.first() {
                    let uname = u.display_text();
                    if !uname.trim().is_empty() {
                        schemas.push(uname);
                    }
                }
            }
        }
        if schemas.is_empty() && !owner.is_empty() {
            schemas.push(owner.clone());
        }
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
            schemas,
            catalog_schemas: Default::default(),
            databases: vec![owner],
            tables,
            foreign_keys: Vec::new(),
            indexes: Vec::new(),
            triggers: Vec::new(),
        })
    }

    fn introspect_snowflake(&self) -> Result<SchemaGraph, String> {
        // JDBC-style lazy Snowflake discovery: ONLY list databases on connect (never `SHOW TABLES IN ACCOUNT`!)
        let databases: Vec<String> = if !self.database.trim().is_empty() {
            vec![self.database.trim().to_string()]
        } else {
            self.run_snowflake_query("SHOW DATABASES")
                .ok()
                .map(|r| {
                    r.rows
                        .into_iter()
                        .filter_map(|row| row.get(1).or_else(|| row.first()).map(|c| c.display_text()))
                        .collect()
                })
                .unwrap_or_default()
        };
        Ok(SchemaGraph {
            database_name: if self.database.trim().is_empty() {
                format!("{} databases", databases.len())
            } else {
                self.database.clone()
            },
            server_version: "Snowflake".into(),
            schemas: Vec::new(),
            catalog_schemas: std::collections::BTreeMap::new(),
            databases,
            tables: Vec::new(),
            foreign_keys: Vec::new(),
            indexes: Vec::new(),
            triggers: Vec::new(),
        })
    }

    fn introspect_databricks(&self) -> Result<SchemaGraph, String> {
        // JDBC-style lazy Databricks discovery: list catalogs on connect; lazy-load schemas & tables on expand!
        let databases: Vec<String> = self
            .run_databricks_query("SHOW CATALOGS")
            .ok()
            .map(|r| {
                r.rows
                    .into_iter()
                    .filter_map(|row| row.first().map(|c| c.display_text()))
                    .filter(|s| !s.eq_ignore_ascii_case("system"))
                    .collect()
            })
            .filter(|v: &Vec<String>| !v.is_empty())
            .unwrap_or_else(|| vec!["hive_metastore".into()]);
        Ok(SchemaGraph {
            database_name: if self.database.trim().is_empty() {
                format!("{} catalogs", databases.len())
            } else {
                self.database.clone()
            },
            server_version: "Databricks SQL".into(),
            schemas: Vec::new(),
            catalog_schemas: std::collections::BTreeMap::new(),
            databases,
            tables: Vec::new(),
            foreign_keys: Vec::new(),
            indexes: Vec::new(),
            triggers: Vec::new(),
        })
    }
}

/// Parses an InfluxDB 2.x annotated CSV Flux response into `(columns, rows)`.
fn parse_influx_flux_csv(csv: &str) -> (Vec<String>, Vec<Vec<CellValue>>) {
    let mut columns: Vec<String> = Vec::new();
    let mut rows: Vec<Vec<CellValue>> = Vec::new();
    let mut header_seen = false;

    for raw_line in csv.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() {
            // Multiple tables separated by blank lines
            header_seen = false;
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let fields = split_csv_line(line);
        // Strip leading empty column + `result` + `table` Flux metadata columns
        let start_idx = if fields.len() >= 3 && fields[0].is_empty() && fields[1] == "result" && fields[2] == "table" {
            3
        } else if fields.len() >= 3 && fields[0].is_empty() && !header_seen {
            1
        } else if fields.first().is_some_and(|s| s.is_empty()) && columns.len() + 3 == fields.len() {
            3
        } else if fields.first().is_some_and(|s| s.is_empty()) && columns.len() + 1 == fields.len() {
            1
        } else {
            0
        };
        let slice = if start_idx < fields.len() { &fields[start_idx..] } else { &fields[..] };
        if !header_seen {
            if columns.is_empty() {
                columns = slice.to_vec();
            }
            header_seen = true;
            continue;
        }
        rows.push(
            slice
                .iter()
                .map(|s| {
                    if s.is_empty() {
                        CellValue::Null
                    } else if let Ok(n) = s.parse::<i64>() {
                        CellValue::Int(n)
                    } else if let Ok(f) = s.parse::<f64>() {
                        CellValue::Float(f)
                    } else if s == "true" {
                        CellValue::Bool(true)
                    } else if s == "false" {
                        CellValue::Bool(false)
                    } else {
                        CellValue::Text(s.clone())
                    }
                })
                .collect(),
        );
    }

    (columns, rows)
}

fn split_csv_line(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if in_quotes => {
                if chars.peek() == Some(&'"') {
                    cur.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            }
            '"' => in_quotes = true,
            ',' if !in_quotes => {
                out.push(std::mem::take(&mut cur));
            }
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    #[test]
    fn parses_influxdb_v2_flux_annotated_csv() {
        let sample = "#group,false,false,true,true,false,false\r\n\
#datatype,string,long,dateTime:RFC3339,double,string,string\r\n\
#default,_result,,,,,\r\n\
,result,table,_time,_value,_measurement,host\r\n\
,,0,2026-12-01T00:00:00Z,42.5,cpu,\"web-01,east\"\r\n\
,,0,2026-12-01T00:01:00Z,10,cpu,web-02\r\n";
        let (cols, rows) = parse_influx_flux_csv(sample);
        assert_eq!(cols, vec!["_time", "_value", "_measurement", "host"]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][1], CellValue::Float(42.5));
        assert_eq!(rows[0][3], CellValue::Text("web-01,east".into()));
        assert_eq!(rows[1][1], CellValue::Int(10));
    }

    #[test]
    fn trino_jdbc_lazy_metadata_10_catalogs_5000_tables() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock trino");
        let port = listener.local_addr().expect("addr").port();
        let post_count = Arc::new(AtomicUsize::new(0));
        let post_count_srv = Arc::clone(&post_count);

        let srv = std::thread::spawn(move || {
            // Serve up to 16 requests covering /v1/info + multi-page nextUri polling for:
            // SHOW CATALOGS, SHOW SCHEMAS, information_schema.tables (5,000 tables!), SHOW COLUMNS
            for _ in 0..16 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                let mut buf = [0u8; 8192];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let first_line = req.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("");
                let path = parts.next().unwrap_or("");
                let body = req.split("\r\n\r\n").nth(1).unwrap_or("").trim();

                let json_body = if method == "GET" && path == "/v1/info" {
                    r#"{"nodeVersion":{"version":"451"}}"#.to_string()
                } else if method == "POST" && path == "/v1/statement" {
                    // Verify JDBC Bearer auth & X-Trino-Source headers
                    assert!(
                        req.contains("Authorization: Bearer secret_trino_token"),
                        "Missing Bearer auth header: {}",
                        req
                    );
                    assert!(
                        req.contains("X-Trino-Source: DataAnvil"),
                        "Missing X-Trino-Source header"
                    );
                    post_count_srv.fetch_add(1, Ordering::SeqCst);
                    let tag = if body.eq_ignore_ascii_case("SHOW CATALOGS") {
                        "catalogs"
                    } else if body.starts_with("SHOW SCHEMAS") {
                        "schemas"
                    } else if body.contains("information_schema.tables") {
                        "tables5000"
                    } else if body.starts_with("SHOW COLUMNS") {
                        "columns"
                    } else {
                        "other"
                    };
                    // Simulate realistic Trino QUEUED state with empty data & nextUri
                    format!(
                        r#"{{"id":"q1","stats":{{"state":"QUEUED"}},"nextUri":"http://127.0.0.1:{}/v1/statement/queued/{}/1"}}"#,
                        port, tag
                    )
                } else if method == "GET" && path.ends_with("/1") {
                    // Simulate RUNNING state before results arrive (tests multi-hop nextUri!)
                    let next = path.replace("/1", "/2");
                    format!(
                        r#"{{"id":"q1","stats":{{"state":"RUNNING"}},"nextUri":"http://127.0.0.1:{}{}"}}"#,
                        port, next
                    )
                } else if method == "GET" && path.contains("/catalogs/2") {
                    let cats: Vec<String> = (1..=10)
                        .map(|i| format!(r#"["catalog_{:02}"]"#, i))
                        .collect();
                    format!(
                        r#"{{"id":"q1","columns":[{{"name":"Catalog"}}],"data":[{},["system"]]}}"#,
                        cats.join(",")
                    )
                } else if method == "GET" && path.contains("/schemas/2") {
                    r#"{"id":"q2","columns":[{"name":"Schema"}],"data":[["analytics"],["information_schema"],["raw_events"]]}"#.to_string()
                } else if method == "GET" && path.contains("/tables5000/2") {
                    let mut rows = Vec::with_capacity(5000);
                    for i in 0..4995 {
                        rows.push(format!(r#"["tbl_{:04}","BASE TABLE"]"#, i));
                    }
                    for i in 0..5 {
                        rows.push(format!(r#"["vw_{:02}","VIEW"]"#, i));
                    }
                    format!(
                        r#"{{"id":"q3","columns":[{{"name":"table_name"}},{{"name":"table_type"}}],"data":[{}]}}"#,
                        rows.join(",")
                    )
                } else if method == "GET" && path.contains("/columns/2") {
                    r#"{"id":"q4","columns":[{"name":"Column"},{"name":"Type"},{"name":"Extra"},{"name":"Comment"}],"data":[["event_id","bigint","",""],["payload","varchar","",""]]}"#.to_string()
                } else {
                    r#"{"id":"q0","columns":[],"data":[]}"#.to_string()
                };

                // Use chunked encoding on /tables5000/2 to verify chunked decoding of large responses
                let resp = if path.contains("/tables5000/2") {
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{}\r\n0\r\n\r\n",
                        json_body.len(),
                        json_body
                    )
                } else {
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        json_body.len(),
                        json_body
                    )
                };
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
                if path.contains("/columns/2") {
                    break;
                }
            }
        });

        let mut prof = ConnectionProfile::new_default(EngineKind::Trino);
        prof.host = "127.0.0.1".into();
        prof.port = port;
        prof.username = "data_eng".into();
        prof.auth.mode = AuthMode::BearerToken;
        prof.auth.api_key_or_token = "secret_trino_token".into();

        let client = ExtraEngineClient::connect(&prof, None, None).expect("connect mock trino");

        // Step 1: JDBC-style Connect + Introspect — ONLY 2 lightweight statements (`SELECT 1` + `SHOW CATALOGS`),
        // 10 catalogs discovered, 0 schemas/tables scanned on connect!
        let sg = client.introspect().expect("introspect trino");
        assert_eq!(sg.server_version, "Trino 451");
        assert_eq!(sg.databases.len(), 10, "All 10 catalogs discovered without cap");
        assert!(sg.tables.is_empty(), "Must NOT scan 5,000 tables on connect!");
        assert_eq!(
            post_count.load(Ordering::SeqCst),
            2,
            "Connect + introspect must issue only SELECT 1 + SHOW CATALOGS (zero schema/table scans)"
        );

        // Step 2: Expand 1 catalog -> lazy `SHOW SCHEMAS`
        let schemas = client
            .list_catalog_schemas("catalog_01")
            .expect("list schemas");
        assert_eq!(schemas, vec!["analytics", "raw_events"]);

        // Step 3: Expand 1 schema -> lazy 5,000 tables & views via chunked response
        let tbls = client
            .list_schema_tables("catalog_01.analytics")
            .expect("list 5,000 tables");
        assert_eq!(tbls.len(), 5000);
        assert_eq!(tbls.iter().filter(|t| !t.is_view).count(), 4995);
        assert_eq!(tbls.iter().filter(|t| t.is_view).count(), 5);
        assert_eq!(tbls[0].schema, "catalog_01.analytics");

        // Step 4: Expand 1 table -> lazy `SHOW COLUMNS`
        let cols = client
            .list_table_columns("catalog_01.analytics", "tbl_0000")
            .expect("list columns");
        assert_eq!(cols.len(), 2);
        assert_eq!(cols[0].name, "event_id");
        assert_eq!(cols[0].data_type, "bigint");

        let _ = srv.join();
    }
}
