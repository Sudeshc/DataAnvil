// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::models::{
    CellValue, ColumnMeta, ConnectionProfile, QueryResult, SchemaGraph, SslMode, TableMeta,
};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq)]
pub enum RespValue {
    SimpleString(String),
    Error(String),
    Integer(i64),
    BulkString(Option<Vec<u8>>),
    Array(Option<Vec<RespValue>>),
}

impl RespValue {
    pub fn as_text(&self) -> String {
        match self {
            RespValue::SimpleString(s) => s.clone(),
            RespValue::Error(e) => format!("ERR: {}", e),
            RespValue::Integer(i) => i.to_string(),
            RespValue::BulkString(Some(b)) => String::from_utf8_lossy(b).to_string(),
            RespValue::BulkString(None) => "(nil)".to_string(),
            RespValue::Array(Some(items)) => items
                .iter()
                .map(|v| v.as_text())
                .collect::<Vec<_>>()
                .join(", "),
            RespValue::Array(None) => "(nil)".to_string(),
        }
    }
}

enum RedisStream {
    Plain(BufReader<TcpStream>),
    Tls(Box<BufReader<native_tls::TlsStream<TcpStream>>>),
}

impl RedisStream {
    fn write_all(&mut self, data: &[u8]) -> Result<(), String> {
        match self {
            RedisStream::Plain(r) => r
                .get_mut()
                .write_all(data)
                .map_err(|e| format!("Redis write error: {}", e)),
            RedisStream::Tls(r) => r
                .get_mut()
                .write_all(data)
                .map_err(|e| format!("Redis TLS write error: {}", e)),
        }
    }

    fn read_resp(&mut self) -> Result<RespValue, String> {
        match self {
            RedisStream::Plain(r) => read_resp_value(r),
            RedisStream::Tls(r) => read_resp_value(r),
        }
    }
}

pub struct RedisClient {
    stream: RedisStream,
    db_index: u32,
}

impl RedisClient {
    pub fn connect(
        profile: &ConnectionProfile,
        host_override: Option<&str>,
        port_override: Option<u16>,
    ) -> Result<Self, String> {
        let raw_host = host_override.unwrap_or(&profile.host).trim();
        let default_port = port_override.unwrap_or(profile.port).max(1);
        let mut endpoints: Vec<(String, u16)> = Vec::new();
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
        if endpoints.is_empty() {
            endpoints.push((raw_host.to_string(), default_port));
        }

        let mut connected_stream: Option<RedisStream> = None;
        let mut last_err = String::new();
        for (ep_host, ep_port) in &endpoints {
            let addr = format!("{}:{}", ep_host, ep_port);
            let sock = match addr.parse::<std::net::SocketAddr>().or_else(|_| {
                use std::net::ToSocketAddrs;
                addr.to_socket_addrs()
                    .map_err(|e| format!("DNS error for {}: {}", addr, e))?
                    .next()
                    .ok_or_else(|| format!("Could not resolve {}", addr))
            }) {
                Ok(s) => s,
                Err(e) => {
                    last_err = e;
                    continue;
                }
            };
            let tcp = match TcpStream::connect_timeout(&sock, Duration::from_secs(8)) {
                Ok(t) => t,
                Err(e) => {
                    last_err = format!("Redis connect failed ({}): {}", addr, e);
                    continue;
                }
            };
            let _ = tcp.set_read_timeout(Some(Duration::from_secs(12)));
            let _ = tcp.set_write_timeout(Some(Duration::from_secs(8)));

            let use_tls = matches!(profile.ssl_mode, SslMode::Require | SslMode::VerifyCa)
                || (*ep_port == 6380 && profile.ssl_mode != SslMode::Disable)
                || !profile.auth.ca_cert_path.trim().is_empty()
                || !profile.auth.client_cert_path.trim().is_empty();
            let stream = if use_tls {
                let connector = crate::db::auth::build_tls_connector(profile)?;
                match connector.connect(ep_host.as_str(), tcp) {
                    Ok(tls) => RedisStream::Tls(Box::new(BufReader::new(tls))),
                    Err(e) => {
                        last_err = format!("Redis TLS handshake failed ({}): {}", ep_host, e);
                        continue;
                    }
                }
            } else {
                RedisStream::Plain(BufReader::new(tcp))
            };
            connected_stream = Some(stream);
            break;
        }
        let stream = connected_stream.ok_or(last_err)?;

        let db_index: u32 = profile.database.trim().parse().unwrap_or(0);
        let mut client = Self { stream, db_index };

        // Optional AUTH (supports Redis 6+ ACL user + password or legacy password)
        if !profile.password.is_empty() {
            if !profile.username.trim().is_empty() && profile.username.trim() != "default" {
                let res = client.send_args(&["AUTH", profile.username.trim(), &profile.password])?;
                if let RespValue::Error(e) = res {
                    return Err(format!("Redis AUTH failed: {}", e));
                }
            } else {
                let res = client.send_args(&["AUTH", &profile.password])?;
                if let RespValue::Error(e) = res {
                    return Err(format!("Redis AUTH failed: {}", e));
                }
            }
        }

        if db_index > 0 {
            let idx_s = db_index.to_string();
            let res = client.send_args(&["SELECT", &idx_s])?;
            if let RespValue::Error(e) = res {
                return Err(format!("Redis SELECT {} failed: {}", db_index, e));
            }
        }

        let pong = client.send_args(&["PING"])?;
        if let RespValue::Error(e) = pong {
            return Err(format!("Redis PING failed: {}", e));
        }

        Ok(client)
    }

    pub fn send_args(&mut self, args: &[&str]) -> Result<RespValue, String> {
        let encoded = encode_resp_command(args);
        self.stream.write_all(&encoded)?;
        self.stream.read_resp()
    }

    pub fn introspect(&mut self) -> Result<SchemaGraph, String> {
        let info = self.send_args(&["INFO", "server"]).ok();
        let version = info
            .as_ref()
            .and_then(|v| {
                v.as_text()
                    .lines()
                    .find(|l| l.starts_with("redis_version:") || l.starts_with("valkey_version:"))
                    .map(|l| l.trim().replace(':', " "))
            })
            .unwrap_or_else(|| "Redis".into());

        // Scan up to 250 keys and group by prefix (`prefix:rest` -> prefix group)
        let keys = self.scan_keys("*", 250)?;
        let mut groups: BTreeMap<String, usize> = BTreeMap::new();
        for k in &keys {
            let prefix = k
                .split(':')
                .next()
                .filter(|p| !p.is_empty() && k.contains(':'))
                .unwrap_or("keys")
                .to_string();
            *groups.entry(prefix).or_insert(0) += 1;
        }

        let std_cols = || {
            vec![
                ColumnMeta {
                    name: "key".into(),
                    data_type: "STRING".into(),
                    nullable: false,
                    is_primary_key: true,
                    is_foreign_key: false,
                    default_value: None,
                },
                ColumnMeta {
                    name: "type".into(),
                    data_type: "TYPE".into(),
                    nullable: false,
                    is_primary_key: false,
                    is_foreign_key: false,
                    default_value: None,
                },
                ColumnMeta {
                    name: "ttl_sec".into(),
                    data_type: "INTEGER".into(),
                    nullable: true,
                    is_primary_key: false,
                    is_foreign_key: false,
                    default_value: None,
                },
                ColumnMeta {
                    name: "value".into(),
                    data_type: "VALUE".into(),
                    nullable: true,
                    is_primary_key: false,
                    is_foreign_key: false,
                    default_value: None,
                },
            ]
        };

        let mut tables = vec![TableMeta {
            schema: format!("db{}", self.db_index),
            name: "all_keys".into(),
            is_view: false,
            row_count_estimate: Some(keys.len() as i64),
            size_bytes: None,
            columns: std_cols(),
            ddl: Some(format!("-- Redis db{} keyspace ({} sampled keys)", self.db_index, keys.len())),
        }];

        for (prefix, count) in groups {
            if prefix == "keys" && tables.len() == 1 {
                continue;
            }
            tables.push(TableMeta {
                schema: format!("db{}", self.db_index),
                name: prefix.clone(),
                is_view: false,
                row_count_estimate: Some(count as i64),
                size_bytes: None,
                columns: std_cols(),
                ddl: Some(format!("-- Redis key namespace `{}:*` ({} keys)", prefix, count)),
            });
        }

        Ok(SchemaGraph {
            database_name: format!("db{}", self.db_index),
            server_version: version,
            databases: vec![format!("db{}", self.db_index)],
            schemas: Vec::new(),
            catalog_schemas: Default::default(),
            tables,
            foreign_keys: Vec::new(),
            indexes: Vec::new(),
            triggers: Vec::new(),
        })
    }

    fn scan_keys(&mut self, pattern: &str, max_keys: usize) -> Result<Vec<String>, String> {
        let mut cursor = "0".to_string();
        let mut keys = Vec::new();
        for _ in 0..8 {
            let resp = self.send_args(&["SCAN", &cursor, "MATCH", pattern, "COUNT", "100"])?;
            let RespValue::Array(Some(items)) = resp else {
                break;
            };
            if items.len() < 2 {
                break;
            }
            cursor = items[0].as_text();
            if let RespValue::Array(Some(batch)) = &items[1] {
                for item in batch {
                    keys.push(item.as_text());
                    if keys.len() >= max_keys {
                        return Ok(keys);
                    }
                }
            }
            if cursor == "0" {
                break;
            }
        }
        Ok(keys)
    }

    fn inspect_key_rows(&mut self, pattern: &str, limit: usize) -> Result<Vec<Vec<CellValue>>, String> {
        let keys = self.scan_keys(pattern, limit)?;
        let mut rows = Vec::with_capacity(keys.len());
        for key in keys {
            let ktype = self
                .send_args(&["TYPE", &key])
                .map(|v| v.as_text())
                .unwrap_or_else(|_| "unknown".into());
            let ttl = match self.send_args(&["TTL", &key]) {
                Ok(RespValue::Integer(n)) => CellValue::Int(n),
                _ => CellValue::Null,
            };
            let val = match ktype.as_str() {
                "string" => self
                    .send_args(&["GET", &key])
                    .map(|v| CellValue::Text(v.as_text()))
                    .unwrap_or(CellValue::Null),
                "hash" => self
                    .send_args(&["HGETALL", &key])
                    .map(|v| CellValue::Text(v.as_text()))
                    .unwrap_or(CellValue::Null),
                "list" => self
                    .send_args(&["LRANGE", &key, "0", "25"])
                    .map(|v| CellValue::Text(v.as_text()))
                    .unwrap_or(CellValue::Null),
                "set" => self
                    .send_args(&["SMEMBERS", &key])
                    .map(|v| CellValue::Text(v.as_text()))
                    .unwrap_or(CellValue::Null),
                "zset" => self
                    .send_args(&["ZRANGE", &key, "0", "25", "WITHSCORES"])
                    .map(|v| CellValue::Text(v.as_text()))
                    .unwrap_or(CellValue::Null),
                _ => CellValue::Text(format!("<{}>", ktype)),
            };
            rows.push(vec![
                CellValue::Text(key),
                CellValue::Text(ktype),
                ttl,
                val,
            ]);
        }
        Ok(rows)
    }

    /// Executes either a table-browser pseudo-SELECT (`SELECT * FROM "prefix" LIMIT 200`)
    /// OR any native Redis CLI command (`GET key`, `HGETALL k`, `INFO`, `DBSIZE`, `SET a b`, etc.).
    pub fn execute_command(&mut self, input: &str) -> Result<QueryResult, String> {
        let started = Instant::now();
        let trimmed = input.trim().trim_end_matches(';');
        let up = trimmed.to_uppercase();

        // Support the built-in Table Browser clicking a Redis keyspace group!
        if up.starts_with("SELECT ") && up.contains(" FROM ") {
            let after_from = trimmed[up.find(" FROM ").unwrap_or(0) + 6..].trim();
            let tbl_tok = after_from
                .split_whitespace()
                .next()
                .unwrap_or("all_keys");
            let tbl = tbl_tok
                .rsplit('.')
                .next()
                .unwrap_or(tbl_tok)
                .trim_matches('"')
                .trim_matches('`');
            let pattern = if tbl.eq_ignore_ascii_case("all_keys") || tbl.eq_ignore_ascii_case("keys") {
                "*".to_string()
            } else {
                format!("{}:*", tbl)
            };
            let rows = self.inspect_key_rows(&pattern, 200)?;
            let message = format!("{} key(s) inspected", rows.len());
            return Ok(QueryResult {
                columns: vec!["key".into(), "type".into(), "ttl_sec".into(), "value".into()],
                rows,
                elapsed_ms: started.elapsed().as_millis() as u64,
                message,
                sql: input.to_string(),
                source_schema: Some(format!("db{}", self.db_index)),
                source_table: Some(tbl.to_string()),
            });
        }

        // Otherwise execute as a native Redis command (ignoring leading `--` comment lines)
        let cmd_line = trimmed
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with("--") && !l.starts_with('#'))
            .unwrap_or("PING");

        let tokens = split_redis_tokens(cmd_line);
        let refs: Vec<&str> = tokens.iter().map(String::as_str).collect();
        if refs.is_empty() {
            return Err("Empty Redis command.".into());
        }

        let resp = self.send_args(&refs)?;
        let elapsed_ms = started.elapsed().as_millis() as u64;
        if let RespValue::Error(e) = resp {
            return Err(format!("Redis error: {}", e));
        }

        let rows = match resp {
            RespValue::Array(Some(items)) => items
                .into_iter()
                .enumerate()
                .map(|(i, v)| vec![CellValue::Int(i as i64), CellValue::Text(v.as_text())])
                .collect(),
            other => vec![vec![CellValue::Int(0), CellValue::Text(other.as_text())]],
        };

        let message = format!("{} item(s) returned", rows.len());
        Ok(QueryResult {
            columns: vec!["index".into(), "value".into()],
            rows,
            elapsed_ms,
            message,
            sql: input.to_string(),
            source_schema: None,
            source_table: None,
        })
    }
}

pub fn encode_resp_command(args: &[&str]) -> Vec<u8> {
    let mut out = format!("*{}\r\n", args.len()).into_bytes();
    for a in args {
        out.extend_from_slice(format!("${}\r\n", a.len()).as_bytes());
        out.extend_from_slice(a.as_bytes());
        out.extend_from_slice(b"\r\n");
    }
    out
}

pub fn read_resp_value<R: BufRead + Read>(reader: &mut R) -> Result<RespValue, String> {
    let mut line = String::new();
    let n = reader
        .read_line(&mut line)
        .map_err(|e| format!("Redis read error: {}", e))?;
    if n == 0 {
        return Err("Redis server closed connection.".into());
    }
    let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
    let mut chars = trimmed.chars();
    let prefix = chars.next().ok_or_else(|| "Empty RESP frame.".to_string())?;
    let rest = chars.as_str();

    match prefix {
        '+' => Ok(RespValue::SimpleString(rest.to_string())),
        '-' => Ok(RespValue::Error(rest.to_string())),
        ':' => Ok(RespValue::Integer(rest.parse().unwrap_or(0))),
        '$' => {
            let len: isize = rest.parse().unwrap_or(-1);
            if len < 0 {
                return Ok(RespValue::BulkString(None));
            }
            let mut buf = vec![0u8; len as usize];
            reader
                .read_exact(&mut buf)
                .map_err(|e| format!("Redis bulk read error: {}", e))?;
            let mut crlf = [0u8; 2];
            let _ = reader.read_exact(&mut crlf);
            Ok(RespValue::BulkString(Some(buf)))
        }
        '*' => {
            let count: isize = rest.parse().unwrap_or(-1);
            if count < 0 {
                return Ok(RespValue::Array(None));
            }
            let mut items = Vec::with_capacity(count as usize);
            for _ in 0..count {
                items.push(read_resp_value(reader)?);
            }
            Ok(RespValue::Array(Some(items)))
        }
        other => Err(format!("Unexpected RESP prefix '{}'", other)),
    }
}

fn split_redis_tokens(line: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for ch in line.chars() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => cur.push(ch),
            None if ch == '\'' || ch == '"' => quote = Some(ch),
            None if ch.is_whitespace() => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
            }
            None => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn encodes_and_decodes_resp2_frames() {
        let encoded = encode_resp_command(&["SET", "user:1", "Sudesh"]);
        assert_eq!(
            String::from_utf8(encoded).unwrap(),
            "*3\r\n$3\r\nSET\r\n$6\r\nuser:1\r\n$6\r\nSudesh\r\n"
        );

        let mut wire = Cursor::new(b"*2\r\n$4\r\nname\r\n$9\r\nDataAnvil\r\n");
        let parsed = read_resp_value(&mut wire).expect("resp array");
        assert_eq!(parsed.as_text(), "name, DataAnvil");
    }
}
