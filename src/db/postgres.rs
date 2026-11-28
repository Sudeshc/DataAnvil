// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::models::{
    CellValue, ColumnMeta, ConnectionProfile, ForeignKeyMeta, QueryResult, SchemaGraph, SslMode,
    TableMeta,
};
use postgres_native_tls::MakeTlsConnector;
use std::collections::{BTreeMap, HashSet};
use std::time::Instant;
use tokio_postgres::{types::Type, Client, Config, NoTls};

pub async fn connect_postgres(
    profile: &ConnectionProfile,
    host_override: Option<&str>,
    port_override: Option<u16>,
) -> Result<Client, String> {
    let mut cfg = Config::new();
    cfg.host(host_override.unwrap_or(&profile.host));
    cfg.port(port_override.unwrap_or(profile.port));
    if !profile.username.is_empty() {
        cfg.user(&profile.username);
    }
    if !profile.password.is_empty() {
        cfg.password(&profile.password);
    }
    if !profile.database.is_empty() {
        cfg.dbname(&profile.database);
    }
    cfg.connect_timeout(std::time::Duration::from_secs(10));

    match profile.ssl_mode {
        SslMode::Disable => {
            let (client, connection) = cfg
                .connect(NoTls)
                .await
                .map_err(|e| format!("PostgreSQL connection error: {}", e))?;
            tokio::spawn(async move {
                let _ = connection.await;
            });
            Ok(client)
        }
        SslMode::Prefer | SslMode::Require | SslMode::VerifyCa => {
            let mut tls_builder = native_tls::TlsConnector::builder();
            if profile.trust_server_cert && profile.ssl_mode != SslMode::VerifyCa {
                tls_builder.danger_accept_invalid_certs(true);
            }
            let connector = tls_builder
                .build()
                .map_err(|e| format!("TLS setup error: {}", e))?;
            let tls = MakeTlsConnector::new(connector);

            match cfg.connect(tls).await {
                Ok((client, connection)) => {
                    tokio::spawn(async move {
                        let _ = connection.await;
                    });
                    Ok(client)
                }
                Err(tls_err) if profile.ssl_mode == SslMode::Prefer => {
                    let (client, connection) = cfg
                        .connect(NoTls)
                        .await
                        .map_err(|e| format!("PostgreSQL connection error (TLS failed: {}): {}", tls_err, e))?;
                    tokio::spawn(async move {
                        let _ = connection.await;
                    });
                    Ok(client)
                }
                Err(e) => Err(format!("PostgreSQL TLS connection error: {}", e)),
            }
        }
    }
}

pub async fn introspect_postgres(client: &Client, db_name: &str) -> Result<SchemaGraph, String> {
    let version = client
        .query_one("SELECT version()", &[])
        .await
        .ok()
        .and_then(|r| r.try_get::<_, String>(0).ok())
        .map(|s| s.split(',').next().unwrap_or(&s).to_string())
        .unwrap_or_else(|| "PostgreSQL".into());

    // Foreign keys
    let fk_rows = client
        .query(
            "SELECT
                tc.constraint_name,
                tc.table_schema,
                tc.table_name,
                kcu.column_name,
                ccu.table_schema AS foreign_schema,
                ccu.table_name AS foreign_table,
                ccu.column_name AS foreign_column
             FROM information_schema.table_constraints AS tc
             JOIN information_schema.key_column_usage AS kcu
               ON tc.constraint_name = kcu.constraint_name AND tc.table_schema = kcu.table_schema
             JOIN information_schema.constraint_column_usage AS ccu
               ON ccu.constraint_name = tc.constraint_name AND ccu.table_schema = tc.table_schema
             WHERE tc.constraint_type = 'FOREIGN KEY'
               AND tc.table_schema NOT IN ('pg_catalog', 'information_schema')",
            &[],
        )
        .await
        .unwrap_or_default();

    let mut foreign_keys = Vec::new();
    let mut fk_set: HashSet<(String, String, String)> = HashSet::new();
    for r in fk_rows {
        let name: String = r.get(0);
        let from_schema: String = r.get(1);
        let from_table: String = r.get(2);
        let from_column: String = r.get(3);
        let to_schema: String = r.get(4);
        let to_table: String = r.get(5);
        let to_column: String = r.get(6);
        fk_set.insert((from_schema.clone(), from_table.clone(), from_column.clone()));
        foreign_keys.push(ForeignKeyMeta {
            name,
            from_schema,
            from_table,
            from_column,
            to_schema,
            to_table,
            to_column,
        });
    }

    // Primary keys
    let pk_rows = client
        .query(
            "SELECT tc.table_schema, tc.table_name, kcu.column_name
             FROM information_schema.table_constraints tc
             JOIN information_schema.key_column_usage kcu
               ON tc.constraint_name = kcu.constraint_name AND tc.table_schema = kcu.table_schema
             WHERE tc.constraint_type = 'PRIMARY KEY'
               AND tc.table_schema NOT IN ('pg_catalog', 'information_schema')",
            &[],
        )
        .await
        .unwrap_or_default();
    let pk_set: HashSet<(String, String, String)> = pk_rows
        .into_iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();

    // Tables & Views
    let tbl_rows = client
        .query(
            "SELECT table_schema, table_name, table_type
             FROM information_schema.tables
             WHERE table_schema NOT IN ('pg_catalog', 'information_schema')
             ORDER BY table_schema, table_name",
            &[],
        )
        .await
        .map_err(|e| format!("PostgreSQL table introspection error: {}", e))?;

    let mut table_map: BTreeMap<(String, String), TableMeta> = BTreeMap::new();
    for r in tbl_rows {
        let schema: String = r.get(0);
        let name: String = r.get(1);
        let ttype: String = r.get(2);
        table_map.insert(
            (schema.clone(), name.clone()),
            TableMeta {
                schema,
                name,
                is_view: ttype.to_uppercase().contains("VIEW"),
                row_count_estimate: None,
                columns: Vec::new(),
            },
        );
    }

    // Columns
    let col_rows = client
        .query(
            "SELECT table_schema, table_name, column_name, data_type, is_nullable, column_default
             FROM information_schema.columns
             WHERE table_schema NOT IN ('pg_catalog', 'information_schema')
             ORDER BY table_schema, table_name, ordinal_position",
            &[],
        )
        .await
        .unwrap_or_default();

    for r in col_rows {
        let schema: String = r.get(0);
        let table: String = r.get(1);
        let col_name: String = r.get(2);
        let data_type: String = r.get(3);
        let nullable: String = r.get(4);
        let default_val: Option<String> = r.get(5);

        if let Some(tbl) = table_map.get_mut(&(schema.clone(), table.clone())) {
            let key = (schema, table, col_name.clone());
            tbl.columns.push(ColumnMeta {
                name: col_name,
                data_type,
                nullable: nullable.eq_ignore_ascii_case("YES"),
                is_primary_key: pk_set.contains(&key),
                is_foreign_key: fk_set.contains(&key),
                default_value: default_val,
            });
        }
    }

    Ok(SchemaGraph {
        database_name: db_name.to_string(),
        server_version: version,
        tables: table_map.into_values().collect(),
        foreign_keys,
    })
}

pub async fn execute_postgres_query(
    client: &Client,
    sql: &str,
    source_schema: Option<String>,
    source_table: Option<String>,
) -> Result<QueryResult, String> {
    let started = Instant::now();
    let trimmed = sql.trim();

    // Use `simple_query` when no rows are expected or multi-statement script,
    // and prepared `query` when returning typed result rows.
    let stmt_res = client.prepare(trimmed).await;
    match stmt_res {
        Ok(stmt) => {
            if stmt.columns().is_empty() {
                let affected = client
                    .execute(&stmt, &[])
                    .await
                    .map_err(|e| format!("PostgreSQL execute error: {}", e))?;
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

            let columns: Vec<String> = stmt.columns().iter().map(|c| c.name().to_string()).collect();
            let raw_rows = client
                .query(&stmt, &[])
                .await
                .map_err(|e| format!("PostgreSQL query error: {}", e))?;

            let mut rows = Vec::with_capacity(raw_rows.len());
            for row in &raw_rows {
                let mut cells = Vec::with_capacity(columns.len());
                for (idx, col) in stmt.columns().iter().enumerate() {
                    cells.push(decode_pg_cell(row, idx, col.type_()));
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
        Err(_) => {
            // Fallback to `simple_query` (supports multi-statement scripts and utility commands)
            let messages = client
                .simple_query(trimmed)
                .await
                .map_err(|e| format!("PostgreSQL error: {}", e))?;
            let mut columns: Vec<String> = Vec::new();
            let mut rows: Vec<Vec<CellValue>> = Vec::new();
            let mut affected = 0u64;

            for msg in messages {
                match msg {
                    tokio_postgres::SimpleQueryMessage::Row(r) => {
                        if columns.is_empty() {
                            columns = r.columns().iter().map(|c| c.name().to_string()).collect();
                        }
                        let mut cells = Vec::with_capacity(columns.len());
                        for i in 0..columns.len() {
                            match r.get(i) {
                                Some(s) => cells.push(CellValue::Text(s.to_string())),
                                None => cells.push(CellValue::Null),
                            }
                        }
                        rows.push(cells);
                    }
                    tokio_postgres::SimpleQueryMessage::CommandComplete(n) => {
                        affected += n;
                    }
                    _ => {}
                }
            }

            let elapsed_ms = started.elapsed().as_millis() as u64;
            if columns.is_empty() {
                columns = vec!["Result".into(), "Rows Affected".into()];
                rows.push(vec![
                    CellValue::Text("OK".into()),
                    CellValue::Int(affected as i64),
                ]);
            }
            let count = rows.len();
            Ok(QueryResult {
                columns,
                rows,
                elapsed_ms,
                message: format!("{} row(s) in {} ms", count, elapsed_ms),
                source_schema,
                source_table,
                sql: sql.to_string(),
            })
        }
    }
}

fn decode_pg_cell(row: &tokio_postgres::Row, idx: usize, ty: &Type) -> CellValue {
    match *ty {
        Type::BOOL => row
            .try_get::<_, Option<bool>>(idx)
            .ok()
            .flatten()
            .map(CellValue::Bool)
            .unwrap_or(CellValue::Null),
        Type::INT2 => row
            .try_get::<_, Option<i16>>(idx)
            .ok()
            .flatten()
            .map(|v| CellValue::Int(v as i64))
            .unwrap_or(CellValue::Null),
        Type::INT4 => row
            .try_get::<_, Option<i32>>(idx)
            .ok()
            .flatten()
            .map(|v| CellValue::Int(v as i64))
            .unwrap_or(CellValue::Null),
        Type::INT8 => row
            .try_get::<_, Option<i64>>(idx)
            .ok()
            .flatten()
            .map(CellValue::Int)
            .unwrap_or(CellValue::Null),
        Type::FLOAT4 => row
            .try_get::<_, Option<f32>>(idx)
            .ok()
            .flatten()
            .map(|v| CellValue::Float(v as f64))
            .unwrap_or(CellValue::Null),
        Type::FLOAT8 => row
            .try_get::<_, Option<f64>>(idx)
            .ok()
            .flatten()
            .map(CellValue::Float)
            .unwrap_or(CellValue::Null),
        Type::BYTEA => row
            .try_get::<_, Option<Vec<u8>>>(idx)
            .ok()
            .flatten()
            .map(CellValue::Bytes)
            .unwrap_or(CellValue::Null),
        Type::TIMESTAMP => row
            .try_get::<_, Option<chrono::NaiveDateTime>>(idx)
            .ok()
            .flatten()
            .map(|v| CellValue::Text(v.format("%Y-%m-%d %H:%M:%S").to_string()))
            .unwrap_or(CellValue::Null),
        Type::TIMESTAMPTZ => row
            .try_get::<_, Option<chrono::DateTime<chrono::Utc>>>(idx)
            .ok()
            .flatten()
            .map(|v| CellValue::Text(v.to_rfc3339()))
            .unwrap_or(CellValue::Null),
        Type::DATE => row
            .try_get::<_, Option<chrono::NaiveDate>>(idx)
            .ok()
            .flatten()
            .map(|v| CellValue::Text(v.to_string()))
            .unwrap_or(CellValue::Null),
        _ => row
            .try_get::<_, Option<String>>(idx)
            .ok()
            .flatten()
            .map(CellValue::Text)
            .unwrap_or(CellValue::Null),
    }
}
