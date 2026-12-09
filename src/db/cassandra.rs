// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::models::{
    CellValue, ColumnMeta, ConnectionProfile, IndexMeta, QueryResult, SchemaGraph, SslMode,
    TableMeta,
};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

enum CqlStream {
    Plain(TcpStream),
    Tls(Box<native_tls::TlsStream<TcpStream>>),
}

impl CqlStream {
    fn write_all(&mut self, buf: &[u8]) -> Result<(), String> {
        match self {
            CqlStream::Plain(s) => s.write_all(buf).map_err(|e| format!("CQL write error: {}", e)),
            CqlStream::Tls(s) => s.write_all(buf).map_err(|e| format!("CQL TLS write error: {}", e)),
        }
    }

    fn read_exact(&mut self, buf: &mut [u8]) -> Result<(), String> {
        match self {
            CqlStream::Plain(s) => s.read_exact(buf).map_err(|e| format!("CQL read error: {}", e)),
            CqlStream::Tls(s) => s.read_exact(buf).map_err(|e| format!("CQL TLS read error: {}", e)),
        }
    }
}

/// Native pure-Rust Apache Cassandra / ScyllaDB CQL Binary Protocol v4 driver.
pub struct CassandraClient {
    stream: CqlStream,
    keyspace: String,
    stream_id: i16,
}

impl CassandraClient {
    pub fn connect(
        profile: &ConnectionProfile,
        host_override: Option<&str>,
        port_override: Option<u16>,
    ) -> Result<Self, String> {
        let host = host_override.unwrap_or(&profile.host).trim();
        let port = port_override.unwrap_or(profile.port);
        let addr = format!("{}:{}", host, port);

        let sock = addr
            .to_socket_addrs()
            .map_err(|e| format!("DNS error ({}): {}", addr, e))?
            .next()
            .ok_or_else(|| format!("Could not resolve {}", addr))?;

        let tcp = TcpStream::connect_timeout(&sock, Duration::from_secs(8))
            .map_err(|e| format!("Cassandra/ScyllaDB connect failed ({}): {}", addr, e))?;
        let _ = tcp.set_read_timeout(Some(Duration::from_secs(15)));
        let _ = tcp.set_write_timeout(Some(Duration::from_secs(10)));

        let use_tls = matches!(profile.ssl_mode, SslMode::Require | SslMode::VerifyCa)
            || !profile.auth.ca_cert_path.trim().is_empty()
            || !profile.auth.client_cert_path.trim().is_empty();
        let stream = if use_tls {
            let connector = crate::db::auth::build_tls_connector(profile)?;
            let tls_domain = profile.host.trim();
            let tls = connector
                .connect(tls_domain, tcp)
                .map_err(|e| format!("CQL TLS handshake failed ({}): {}", tls_domain, e))?;
            CqlStream::Tls(Box::new(tls))
        } else {
            CqlStream::Plain(tcp)
        };

        let mut client = Self {
            stream,
            keyspace: profile.database.trim().to_string(),
            stream_id: 1,
        };

        // STARTUP (opcode 0x01) with CQL_VERSION = 3.0.0
        let mut body = Vec::new();
        body.extend_from_slice(&1_u16.to_be_bytes());
        write_cql_string(&mut body, "CQL_VERSION");
        write_cql_string(&mut body, "3.0.0");

        let (op, reply) = client.roundtrip(0x01, &body)?;
        if op == 0x03 {
            // AUTHENTICATE -> send AUTH_RESPONSE (0x0F) with SASL PLAIN `\0user\0pass`
            let mut token = Vec::new();
            token.push(0);
            token.extend_from_slice(profile.username.as_bytes());
            token.push(0);
            token.extend_from_slice(profile.password.as_bytes());
            let mut auth_body = Vec::new();
            auth_body.extend_from_slice(&(token.len() as i32).to_be_bytes());
            auth_body.extend_from_slice(&token);
            let (aop, areply) = client.roundtrip(0x0F, &auth_body)?;
            if aop == 0x00 {
                return Err(decode_cql_error(&areply));
            }
        } else if op == 0x00 {
            return Err(decode_cql_error(&reply));
        }

        if !client.keyspace.is_empty() {
            let ks = client.keyspace.clone();
            let _ = client.execute_cql(&format!("USE \"{}\"", ks.replace('"', "\"\"")));
        }

        Ok(client)
    }

    fn roundtrip(&mut self, opcode: u8, body: &[u8]) -> Result<(u8, Vec<u8>), String> {
        let sid = self.stream_id;
        self.stream_id = self.stream_id.wrapping_add(1).max(1);

        // CQL v4 9-byte header: version(1)=0x04, flags(1)=0, stream(2), opcode(1), length(4)
        let mut frame = Vec::with_capacity(9 + body.len());
        frame.push(0x04);
        frame.push(0x00);
        frame.extend_from_slice(&sid.to_be_bytes());
        frame.push(opcode);
        frame.extend_from_slice(&(body.len() as u32).to_be_bytes());
        frame.extend_from_slice(body);
        self.stream.write_all(&frame)?;

        let mut hdr = [0u8; 9];
        self.stream.read_exact(&mut hdr)?;
        let resp_op = hdr[4];
        let resp_len = u32::from_be_bytes([hdr[5], hdr[6], hdr[7], hdr[8]]) as usize;
        if resp_len > 64 * 1024 * 1024 {
            return Err(format!("Invalid CQL reply length: {}", resp_len));
        }
        let mut resp_body = vec![0u8; resp_len];
        if resp_len > 0 {
            self.stream.read_exact(&mut resp_body)?;
        }
        Ok((resp_op, resp_body))
    }

    pub fn execute_cql(&mut self, cql: &str) -> Result<QueryResult, String> {
        let started = Instant::now();
        let trimmed = cql.trim().trim_end_matches(';');
        let mut body = Vec::new();
        body.extend_from_slice(&(trimmed.len() as i32).to_be_bytes());
        body.extend_from_slice(trimmed.as_bytes());
        body.extend_from_slice(&0x0001_u16.to_be_bytes()); // Consistency ONE
        body.push(0x00); // query flags

        let (op, reply) = self.roundtrip(0x07, &body)?;
        let elapsed_ms = started.elapsed().as_millis() as u64;
        if op == 0x00 {
            return Err(decode_cql_error(&reply));
        }
        if op != 0x08 {
            return Err(format!("Unexpected CQL opcode 0x{:02X}", op));
        }
        decode_cql_result(&reply, cql, elapsed_ms)
    }

    pub fn introspect(&mut self) -> Result<SchemaGraph, String> {
        let ver = self
            .execute_cql("SELECT release_version FROM system.local")
            .ok()
            .and_then(|r| r.rows.first().and_then(|row| row.first()).map(|c| c.display_text()))
            .unwrap_or_else(|| "4.x".into());

        let ks_filter = if self.keyspace.is_empty() {
            String::new()
        } else {
            format!(" WHERE keyspace_name = '{}'", self.keyspace.replace('\'', "''"))
        };

        let tbl_res = self
            .execute_cql(&format!(
                "SELECT keyspace_name, table_name FROM system_schema.tables{}",
                ks_filter
            ))
            .unwrap_or_else(|_| QueryResult {
                columns: Vec::new(),
                rows: Vec::new(),
                elapsed_ms: 0,
                message: String::new(),
                sql: String::new(),
                source_schema: None,
                source_table: None,
            });

        let col_res = self
            .execute_cql(&format!(
                "SELECT keyspace_name, table_name, column_name, type, kind FROM system_schema.columns{}",
                ks_filter
            ))
            .ok();

        let mut cols_by_tbl: HashMap<(String, String), Vec<ColumnMeta>> = HashMap::new();
        if let Some(cr) = col_res {
            for r in cr.rows {
                if r.len() >= 5 {
                    let ks = r[0].display_text();
                    let tn = r[1].display_text();
                    let kind = r[4].display_text();
                    let is_pk = kind == "partition_key" || kind == "clustering";
                    cols_by_tbl.entry((ks, tn)).or_default().push(ColumnMeta {
                        name: r[2].display_text(),
                        data_type: r[3].display_text(),
                        nullable: !is_pk,
                        is_primary_key: is_pk,
                        is_foreign_key: false,
                        default_value: None,
                    });
                }
            }
        }

        let mut tables = Vec::new();
        for r in tbl_res.rows {
            if r.len() >= 2 {
                let ks = r[0].display_text();
                if ks.starts_with("system") && self.keyspace.is_empty() {
                    continue;
                }
                let tn = r[1].display_text();
                let columns = cols_by_tbl.remove(&(ks.clone(), tn.clone())).unwrap_or_default();
                tables.push(TableMeta {
                    schema: ks,
                    name: tn,
                    is_view: false,
                    row_count_estimate: None,
                    size_bytes: None,
                    columns,
                    ddl: None,
                });
            }
        }

        let mut indexes = Vec::new();
        if let Ok(ix_res) = self.execute_cql(&format!(
            "SELECT keyspace_name, table_name, index_name, kind FROM system_schema.indexes{}",
            ks_filter
        )) {
            for r in ix_res.rows {
                if r.len() >= 4 {
                    indexes.push(IndexMeta {
                        name: r[2].display_text(),
                        table_schema: r[0].display_text(),
                        table_name: r[1].display_text(),
                        columns: Vec::new(),
                        is_primary: false,
                        is_unique: false,
                        method: r[3].display_text(),
                        definition: format!("CREATE INDEX {} ON {}.{}", r[2].display_text(), r[0].display_text(), r[1].display_text()),
                    });
                }
            }
        }

        let databases: Vec<String> = self
            .execute_cql("SELECT keyspace_name FROM system_schema.keyspaces")
            .ok()
            .map(|r| {
                r.rows
                    .into_iter()
                    .filter_map(|row| row.first().map(|c| c.display_text()))
                    .filter(|ks| !self.keyspace.is_empty() || !ks.starts_with("system"))
                    .collect()
            })
            .unwrap_or_default();

        Ok(SchemaGraph {
            database_name: if self.keyspace.is_empty() {
                "cassandra".into()
            } else {
                self.keyspace.clone()
            },
            server_version: format!("Cassandra {}", ver),
            schemas: databases.clone(),
            catalog_schemas: Default::default(),
            databases,
            tables,
            foreign_keys: Vec::new(),
            indexes,
            triggers: Vec::new(),
        })
    }
}

fn write_cql_string(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u16).to_be_bytes());
    out.extend_from_slice(s.as_bytes());
}

fn read_u16(b: &[u8], pos: &mut usize) -> Result<u16, String> {
    if *pos + 2 > b.len() {
        return Err("Truncated CQL u16".into());
    }
    let v = u16::from_be_bytes([b[*pos], b[*pos + 1]]);
    *pos += 2;
    Ok(v)
}

fn read_i32(b: &[u8], pos: &mut usize) -> Result<i32, String> {
    if *pos + 4 > b.len() {
        return Err("Truncated CQL i32".into());
    }
    let v = i32::from_be_bytes([b[*pos], b[*pos + 1], b[*pos + 2], b[*pos + 3]]);
    *pos += 4;
    Ok(v)
}

fn read_cql_string(b: &[u8], pos: &mut usize) -> Result<String, String> {
    let len = read_u16(b, pos)? as usize;
    if *pos + len > b.len() {
        return Err("Truncated CQL string".into());
    }
    let s = String::from_utf8_lossy(&b[*pos..*pos + len]).to_string();
    *pos += len;
    Ok(s)
}

fn decode_cql_error(body: &[u8]) -> String {
    let mut pos = 0;
    let code = read_i32(body, &mut pos).unwrap_or(0);
    let msg = read_cql_string(body, &mut pos).unwrap_or_else(|_| "CQL Error".into());
    format!("CQL Error (0x{:04X}): {}", code, msg)
}

fn skip_cql_type(b: &[u8], pos: &mut usize) -> Result<u16, String> {
    let ty = read_u16(b, pos)?;
    match ty {
        0x0000 => {
            let _ = read_cql_string(b, pos)?;
        }
        0x0020 | 0x0022 => {
            let _ = skip_cql_type(b, pos)?;
        }
        0x0021 => {
            let _ = skip_cql_type(b, pos)?;
            let _ = skip_cql_type(b, pos)?;
        }
        0x0030 => {
            let _ = read_cql_string(b, pos)?;
            let _ = read_cql_string(b, pos)?;
            let n = read_u16(b, pos)?;
            for _ in 0..n {
                let _ = read_cql_string(b, pos)?;
                let _ = skip_cql_type(b, pos)?;
            }
        }
        0x0031 => {
            let n = read_u16(b, pos)?;
            for _ in 0..n {
                let _ = skip_cql_type(b, pos)?;
            }
        }
        _ => {}
    }
    Ok(ty)
}

fn decode_cql_result(body: &[u8], sql: &str, elapsed_ms: u64) -> Result<QueryResult, String> {
    let mut pos = 0;
    let kind = read_i32(body, &mut pos)?;
    if kind != 0x0002 {
        // Void / SetKeyspace / SchemaChange
        return Ok(QueryResult {
            columns: vec!["status".into()],
            rows: vec![vec![CellValue::Text("OK".into())]],
            elapsed_ms,
            message: "CQL statement executed.".into(),
            sql: sql.to_string(),
            source_schema: None,
            source_table: None,
        });
    }

    let flags = read_i32(body, &mut pos)?;
    let col_count = read_i32(body, &mut pos)? as usize;
    if (flags & 0x0002) != 0 {
        let paging_len = read_i32(body, &mut pos)?;
        if paging_len > 0 {
            pos += paging_len as usize;
        }
    }
    let global_spec = (flags & 0x0001) != 0;
    let mut src_schema = None;
    let mut src_table = None;
    if global_spec {
        src_schema = Some(read_cql_string(body, &mut pos)?);
        src_table = Some(read_cql_string(body, &mut pos)?);
    }

    let mut columns = Vec::with_capacity(col_count);
    let mut col_types = Vec::with_capacity(col_count);
    for _ in 0..col_count {
        if !global_spec {
            let _ = read_cql_string(body, &mut pos)?;
            let _ = read_cql_string(body, &mut pos)?;
        }
        columns.push(read_cql_string(body, &mut pos)?);
        col_types.push(skip_cql_type(body, &mut pos)?);
    }

    let row_count = read_i32(body, &mut pos)? as usize;
    let mut rows = Vec::with_capacity(row_count);
    for _ in 0..row_count {
        let mut row = Vec::with_capacity(col_count);
        for &ty in &col_types {
            let blen = read_i32(body, &mut pos)?;
            if blen < 0 {
                row.push(CellValue::Null);
            } else {
                let len = blen as usize;
                let slice = &body[pos..pos + len];
                pos += len;
                row.push(decode_cql_cell(ty, slice));
            }
        }
        rows.push(row);
    }

    let message = format!("{} row(s) returned", rows.len());
    Ok(QueryResult {
        columns,
        rows,
        elapsed_ms,
        message,
        sql: sql.to_string(),
        source_schema: src_schema,
        source_table: src_table,
    })
}

fn decode_cql_cell(ty: u16, b: &[u8]) -> CellValue {
    match ty {
        0x0001 | 0x000A | 0x000D => CellValue::Text(String::from_utf8_lossy(b).to_string()),
        0x0004 if b.len() == 1 => CellValue::Bool(b[0] != 0),
        0x0009 if b.len() == 4 => CellValue::Int(i32::from_be_bytes([b[0], b[1], b[2], b[3]]) as i64),
        0x0002 | 0x0005 if b.len() == 8 => {
            CellValue::Int(i64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
        }
        0x000B if b.len() == 8 => {
            let ms = i64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
            let ts = chrono::DateTime::from_timestamp_millis(ms)
                .map(|dt| dt.to_rfc3339())
                .unwrap_or_else(|| ms.to_string());
            CellValue::Text(ts)
        }
        0x0008 if b.len() == 4 => CellValue::Float(f32::from_be_bytes([b[0], b[1], b[2], b[3]]) as f64),
        0x0007 if b.len() == 8 => {
            CellValue::Float(f64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
        }
        0x000C | 0x000F if b.len() == 16 => {
            let h: String = b.iter().map(|x| format!("{:02x}", x)).collect();
            CellValue::Text(format!(
                "{}-{}-{}-{}-{}",
                &h[0..8],
                &h[8..12],
                &h[12..16],
                &h[16..20],
                &h[20..32]
            ))
        }
        _ => CellValue::Text(String::from_utf8_lossy(b).to_string()),
    }
}
