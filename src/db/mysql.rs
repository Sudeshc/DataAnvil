// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::models::{
    CellValue, ColumnMeta, ConnectionProfile, ForeignKeyMeta, QueryResult, SchemaGraph, SslMode,
    TableMeta,
};
use mysql::prelude::Queryable;
use mysql::{Conn, OptsBuilder, SslOpts, Value};
use std::collections::{BTreeMap, HashSet};
use std::time::Instant;

pub fn connect_mysql(
    profile: &ConnectionProfile,
    host_override: Option<&str>,
    port_override: Option<u16>,
) -> Result<Conn, String> {
    let opts = OptsBuilder::new()
        .ip_or_hostname(Some(host_override.unwrap_or(&profile.host)))
        .tcp_port(port_override.unwrap_or(profile.port))
        .user(if profile.username.is_empty() {
            None
        } else {
            Some(profile.username.as_str())
        })
        .pass(if profile.password.is_empty() {
            None
        } else {
            Some(profile.password.as_str())
        })
        .db_name(if profile.database.is_empty() {
            None
        } else {
            Some(profile.database.as_str())
        })
        .tcp_connect_timeout(Some(std::time::Duration::from_secs(10)));

    match profile.ssl_mode {
        SslMode::Disable => {
            Conn::new(opts).map_err(|e| format!("MySQL connection error: {}", e))
        }
        SslMode::Prefer => {
            let mut ssl = SslOpts::default();
            if profile.trust_server_cert {
                ssl = ssl.with_danger_accept_invalid_certs(true);
            }
            let opts_tls = opts.clone().ssl_opts(ssl);
            match Conn::new(opts_tls) {
                Ok(c) => Ok(c),
                Err(_) => Conn::new(opts).map_err(|e| format!("MySQL connection error: {}", e)),
            }
        }
        SslMode::Require | SslMode::VerifyCa => {
            let mut ssl = SslOpts::default();
            if profile.trust_server_cert && profile.ssl_mode != SslMode::VerifyCa {
                ssl = ssl.with_danger_accept_invalid_certs(true);
            }
            Conn::new(opts.ssl_opts(ssl)).map_err(|e| format!("MySQL TLS connection error: {}", e))
        }
    }
}

pub fn introspect_mysql(conn: &mut Conn, db_name: &str) -> Result<SchemaGraph, String> {
    let version: String = conn
        .query_first("SELECT VERSION()")
        .ok()
        .flatten()
        .unwrap_or_else(|| "MySQL".into());

    let schema_filter = if db_name.trim().is_empty() {
        "TABLE_SCHEMA NOT IN ('information_schema', 'mysql', 'performance_schema', 'sys')".to_string()
    } else {
        format!("TABLE_SCHEMA = '{}'", db_name.replace('\'', "''"))
    };

    // Foreign keys
    let fk_sql = format!(
        "SELECT CONSTRAINT_NAME, TABLE_SCHEMA, TABLE_NAME, COLUMN_NAME,
                REFERENCED_TABLE_SCHEMA, REFERENCED_TABLE_NAME, REFERENCED_COLUMN_NAME
         FROM information_schema.KEY_COLUMN_USAGE
         WHERE {} AND REFERENCED_TABLE_NAME IS NOT NULL",
        schema_filter
    );
    let fk_rows: Vec<(String, String, String, String, String, String, String)> =
        conn.query(fk_sql).unwrap_or_default();

    let mut foreign_keys = Vec::new();
    let mut fk_set: HashSet<(String, String, String)> = HashSet::new();
    for (name, fs, ft, fc, ts, tt, tc) in fk_rows {
        fk_set.insert((fs.clone(), ft.clone(), fc.clone()));
        foreign_keys.push(ForeignKeyMeta {
            name,
            from_schema: fs,
            from_table: ft,
            from_column: fc,
            to_schema: ts,
            to_table: tt,
            to_column: tc,
        });
    }

    // Tables
    let tbl_sql = format!(
        "SELECT TABLE_SCHEMA, TABLE_NAME, TABLE_TYPE, COALESCE(TABLE_ROWS, 0)
         FROM information_schema.TABLES
         WHERE {}
         ORDER BY TABLE_SCHEMA, TABLE_NAME",
        schema_filter
    );
    let tbl_rows: Vec<(String, String, String, i64)> = conn
        .query(tbl_sql)
        .map_err(|e| format!("MySQL table introspection error: {}", e))?;

    let mut table_map: BTreeMap<(String, String), TableMeta> = BTreeMap::new();
    for (schema, name, ttype, est_rows) in tbl_rows {
        let is_view = ttype.to_uppercase().contains("VIEW");
        table_map.insert(
            (schema.clone(), name.clone()),
            TableMeta {
                schema,
                name,
                is_view,
                row_count_estimate: if is_view { None } else { Some(est_rows) },
                columns: Vec::new(),
            },
        );
    }

    // Columns
    let col_sql = format!(
        "SELECT TABLE_SCHEMA, TABLE_NAME, COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, COLUMN_KEY, COLUMN_DEFAULT
         FROM information_schema.COLUMNS
         WHERE {}
         ORDER BY TABLE_SCHEMA, TABLE_NAME, ORDINAL_POSITION",
        schema_filter
    );
    type MysqlColRow = (String, String, String, String, String, String, Option<String>);
    let col_rows: Vec<MysqlColRow> =
        conn.query(col_sql).unwrap_or_default();

    for (schema, table, col_name, col_type, is_null, col_key, col_default) in col_rows {
        if let Some(tbl) = table_map.get_mut(&(schema.clone(), table.clone())) {
            let key = (schema, table, col_name.clone());
            tbl.columns.push(ColumnMeta {
                name: col_name,
                data_type: col_type,
                nullable: is_null.eq_ignore_ascii_case("YES"),
                is_primary_key: col_key.eq_ignore_ascii_case("PRI"),
                is_foreign_key: fk_set.contains(&key),
                default_value: col_default,
            });
        }
    }

    Ok(SchemaGraph {
        database_name: db_name.to_string(),
        server_version: format!("MySQL {}", version),
        tables: table_map.into_values().collect(),
        foreign_keys,
    })
}

pub fn execute_mysql_query(
    conn: &mut Conn,
    sql: &str,
    source_schema: Option<String>,
    source_table: Option<String>,
) -> Result<QueryResult, String> {
    let started = Instant::now();
    let result = conn
        .query_iter(sql.trim())
        .map_err(|e| format!("MySQL query error: {}", e))?;

    let columns: Vec<String> = result
        .columns()
        .as_ref()
        .iter()
        .map(|c| c.name_str().to_string())
        .collect();

    if columns.is_empty() {
        let affected = result.affected_rows();
        let elapsed_ms = started.elapsed().as_millis() as u64;
        return Ok(QueryResult {
            columns: vec!["Result".into(), "Rows Affected".into()],
            rows: vec![vec![
                CellValue::Text("OK".into()),
                CellValue::Int(affected as i64),
            ]],
            elapsed_ms,
            message: format!("{} row(s) affected in {} ms", affected, elapsed_ms),
            source_schema: None,
            source_table: None,
            sql: sql.to_string(),
        });
    }

    let mut rows = Vec::new();
    for row_res in result {
        let row = row_res.map_err(|e| format!("MySQL row read error: {}", e))?;
        let mut cells = Vec::with_capacity(columns.len());
        for i in 0..columns.len() {
            let cell = match row.as_ref(i) {
                Some(Value::NULL) | None => CellValue::Null,
                Some(Value::Int(v)) => CellValue::Int(*v),
                Some(Value::UInt(v)) => CellValue::Int(*v as i64),
                Some(Value::Float(v)) => CellValue::Float(*v as f64),
                Some(Value::Double(v)) => CellValue::Float(*v),
                Some(Value::Bytes(b)) => {
                    match std::str::from_utf8(b) {
                        Ok(s) => CellValue::Text(s.to_string()),
                        Err(_) => CellValue::Bytes(b.clone()),
                    }
                }
                Some(Value::Date(y, m, d, hh, mm, ss, _)) => {
                    if *hh == 0 && *mm == 0 && *ss == 0 {
                        CellValue::Text(format!("{:04}-{:02}-{:02}", y, m, d))
                    } else {
                        CellValue::Text(format!(
                            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
                            y, m, d, hh, mm, ss
                        ))
                    }
                }
                Some(Value::Time(neg, d, h, m, s, _)) => {
                    let sign = if *neg { "-" } else { "" };
                    CellValue::Text(format!("{}{:02}:{:02}:{:02}", sign, d * 24 + (*h as u32), m, s))
                }
            };
            cells.push(cell);
        }
        rows.push(cells);
    }

    let elapsed_ms = started.elapsed().as_millis() as u64;
    let count = rows.len();
    Ok(QueryResult {
        columns,
        rows,
        elapsed_ms,
        message: format!("{} row(s) returned in {} ms", count, elapsed_ms),
        source_schema,
        source_table,
        sql: sql.to_string(),
    })
}
