// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::db::auth::{
    build_tls_connector, generate_aws_rds_iam_token, resolve_aws_credentials,
    resolve_azure_entra_token,
};
use crate::models::{
    AuthMode, CellValue, ColumnMeta, ConnectionProfile, ForeignKeyMeta, IndexMeta, QueryResult,
    SchemaGraph, SslMode, TableMeta, TriggerMeta,
};
use postgres_native_tls::MakeTlsConnector;
use std::collections::{BTreeMap, HashSet};
use std::error::Error;
use std::time::Instant;
use tokio_postgres::{
    types::{FromSql, Type},
    Client, Config, NoTls,
};

/// Decodes arbitrary PostgreSQL binary types (`NUMERIC`, `JSONB`, `JSON`, `UUID`, etc.) cleanly.
struct PgRawValue(String);

impl<'a> FromSql<'a> for PgRawValue {
    fn from_sql(ty: &Type, raw: &'a [u8]) -> Result<Self, Box<dyn Error + Sync + Send>> {
        match *ty {
            Type::NUMERIC => Ok(PgRawValue(decode_pg_numeric(raw))),
            Type::JSONB => {
                let slice = if raw.first() == Some(&1) { &raw[1..] } else { raw };
                Ok(PgRawValue(String::from_utf8_lossy(slice).to_string()))
            }
            Type::JSON => Ok(PgRawValue(String::from_utf8_lossy(raw).to_string())),
            Type::UUID if raw.len() == 16 => {
                let s = format!(
                    "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
                    raw[0], raw[1], raw[2], raw[3],
                    raw[4], raw[5],
                    raw[6], raw[7],
                    raw[8], raw[9],
                    raw[10], raw[11], raw[12], raw[13], raw[14], raw[15]
                );
                Ok(PgRawValue(s))
            }
            _ => Ok(PgRawValue(String::from_utf8_lossy(raw).to_string())),
        }
    }

    fn accepts(_ty: &Type) -> bool {
        true
    }
}

/// Decodes PostgreSQL binary `NUMERIC` format (base-10000 digits) into an exact decimal string.
fn decode_pg_numeric(raw: &[u8]) -> String {
    if raw.len() < 8 {
        return "0".into();
    }
    let ndigits = u16::from_be_bytes([raw[0], raw[1]]) as usize;
    let weight = i16::from_be_bytes([raw[2], raw[3]]);
    let sign = u16::from_be_bytes([raw[4], raw[5]]);
    let dscale = u16::from_be_bytes([raw[6], raw[7]]) as usize;

    if sign == 0xC000 {
        return "NaN".into();
    }
    if sign == 0xD000 {
        return "Infinity".into();
    }
    if sign == 0xF000 {
        return "-Infinity".into();
    }

    let mut digits = Vec::with_capacity(ndigits);
    for i in 0..ndigits {
        let off = 8 + i * 2;
        if off + 1 < raw.len() {
            digits.push(u16::from_be_bytes([raw[off], raw[off + 1]]));
        }
    }

    let mut out = String::new();
    if sign == 0x4000 {
        out.push('-');
    }

    // Integer part
    if weight < 0 || digits.is_empty() {
        out.push('0');
    } else {
        for idx in 0..=(weight as usize) {
            let d = digits.get(idx).copied().unwrap_or(0);
            if idx == 0 {
                out.push_str(&d.to_string());
            } else {
                out.push_str(&format!("{:04}", d));
            }
        }
    }

    // Fractional part
    if dscale > 0 {
        out.push('.');
        let mut frac = String::new();
        let start_frac_group = if weight < -1 {
            let zeros = ((-weight - 1) as usize) * 4;
            frac.push_str(&"0".repeat(zeros.min(dscale)));
            0usize
        } else {
            (weight + 1).max(0) as usize
        };
        let mut idx = start_frac_group;
        while frac.len() < dscale {
            let d = digits.get(idx).copied().unwrap_or(0);
            frac.push_str(&format!("{:04}", d));
            idx += 1;
        }
        frac.truncate(dscale);
        out.push_str(&frac);
    }

    out
}

pub async fn connect_postgres(
    profile: &ConnectionProfile,
    host_override: Option<&str>,
    port_override: Option<u16>,
) -> Result<Client, String> {
    let target_host = host_override.unwrap_or(&profile.host).trim();
    let target_port = port_override.unwrap_or(profile.port);

    let effective_password: Option<String> = match profile.auth.mode {
        AuthMode::None => None,
        AuthMode::AwsIam => {
            let creds = resolve_aws_credentials(profile, None, None)?;
            Some(generate_aws_rds_iam_token(
                &profile.host,
                profile.port,
                &profile.username,
                &creds,
                chrono::Utc::now(),
            ))
        }
        AuthMode::AzureEntraToken => Some(resolve_azure_entra_token(profile)?),
        AuthMode::BearerToken | AuthMode::ApiKey => {
            let tok = if !profile.auth.api_key_or_token.trim().is_empty() {
                profile.auth.api_key_or_token.trim().to_string()
            } else {
                profile.password.clone()
            };
            (!tok.is_empty()).then_some(tok)
        }
        _ => (!profile.password.is_empty()).then(|| profile.password.clone()),
    };

    // Build candidate host list (supports Aurora/Patroni/CockroachDB/YugabyteDB multi-host failover)
    let mut endpoints: Vec<(String, u16)> = Vec::new();
    for part in target_host.split(',') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        if let Some((h, port_s)) = p.rsplit_once(':') {
            let pr = port_s.trim().parse::<u16>().unwrap_or(target_port);
            endpoints.push((h.trim().to_string(), pr));
        } else {
            endpoints.push((p.to_string(), target_port));
        }
    }
    if host_override.is_none() && !profile.auth.multi_hosts.trim().is_empty() {
        for part in profile.auth.multi_hosts.split(',') {
            let p = part.trim();
            if p.is_empty() {
                continue;
            }
            if let Some((h, port_s)) = p.rsplit_once(':') {
                let pr = port_s.trim().parse::<u16>().unwrap_or(target_port);
                endpoints.push((h.trim().to_string(), pr));
            } else {
                endpoints.push((p.to_string(), target_port));
            }
        }
    }
    if endpoints.is_empty() {
        endpoints.push((target_host.to_string(), target_port));
    }

    // Engine-appropriate default maintenance DB when left blank (avoids failing on CockroachDB/Redshift/QuestDB/Yugabyte)
    let mut candidate_dbs: Vec<String> = Vec::new();
    if !profile.database.trim().is_empty() {
        candidate_dbs.push(profile.database.trim().to_string());
    } else {
        let primary_def = match profile.engine {
            crate::models::EngineKind::CockroachDb => "defaultdb",
            crate::models::EngineKind::YugabyteDb => "yugabyte",
            crate::models::EngineKind::QuestDb => "qdb",
            crate::models::EngineKind::Redshift => "dev",
            _ => "postgres",
        };
        candidate_dbs.push(primary_def.to_string());
        if !profile.username.trim().is_empty()
            && !profile.username.trim().eq_ignore_ascii_case(primary_def)
        {
            candidate_dbs.push(profile.username.trim().to_string());
        }
        if primary_def != "postgres" {
            candidate_dbs.push("postgres".to_string());
        }
    }

    let app_name = if profile.auth.application_name.trim().is_empty() {
        "DataAnvil"
    } else {
        profile.auth.application_name.trim()
    };

    let force_tls = matches!(
        profile.auth.mode,
        AuthMode::AwsIam | AuthMode::AzureEntraToken | AuthMode::ClientCertMtls
    ) || !profile.auth.ca_cert_path.trim().is_empty()
        || !profile.auth.client_cert_path.trim().is_empty();

    let effective_ssl = if force_tls && profile.ssl_mode == SslMode::Disable {
        SslMode::Require
    } else {
        profile.ssl_mode
    };

    let mut last_err = String::new();
    for (ep_host, ep_port) in &endpoints {
        for db_cand in &candidate_dbs {
            let mut cfg = Config::new();
            cfg.host(ep_host);
            cfg.port(*ep_port);
            if !profile.username.is_empty() {
                cfg.user(&profile.username);
            }
            if let Some(pwd) = &effective_password {
                cfg.password(pwd);
            }
            cfg.dbname(db_cand);
            cfg.application_name(app_name);
            cfg.connect_timeout(std::time::Duration::from_secs(
                profile.query_timeout_secs.clamp(8, 30),
            ));
            if let Some(opts) = profile.auth.driver_properties.get("options") {
                if !opts.trim().is_empty() {
                    cfg.options(opts.trim());
                }
            }

            let attempt = match effective_ssl {
                SslMode::Disable => cfg
                    .connect(NoTls)
                    .await
                    .map(|(client, connection)| {
                        tokio::spawn(async move {
                            let _ = connection.await;
                        });
                        client
                    })
                    .map_err(|e| format!("PostgreSQL connection error: {}", e)),
                SslMode::Prefer | SslMode::Require | SslMode::VerifyCa => {
                    let connector = build_tls_connector(profile)?;
                    let tls = MakeTlsConnector::new(connector);
                    match cfg.connect(tls).await {
                        Ok((client, connection)) => {
                            tokio::spawn(async move {
                                let _ = connection.await;
                            });
                            Ok(client)
                        }
                        Err(tls_err) if effective_ssl == SslMode::Prefer => {
                            let msg = tls_err.to_string();
                            let looks_auth = msg.to_lowercase().contains("password")
                                || msg.to_lowercase().contains("authentication")
                                || msg.to_lowercase().contains("does not exist");
                            if looks_auth {
                                Err(format!("PostgreSQL connection error: {}", msg))
                            } else {
                                cfg.connect(NoTls)
                                    .await
                                    .map(|(client, connection)| {
                                        tokio::spawn(async move {
                                            let _ = connection.await;
                                        });
                                        client
                                    })
                                    .map_err(|e| {
                                        format!(
                                            "PostgreSQL connection error (TLS failed: {}): {}",
                                            tls_err, e
                                        )
                                    })
                            }
                        }
                        Err(e) => Err(format!("PostgreSQL TLS connection error: {}", e)),
                    }
                }
            };

            match attempt {
                Ok(client) => return Ok(client),
                Err(e) => {
                    let db_missing = e.to_lowercase().contains("database")
                        && e.to_lowercase().contains("does not exist");
                    last_err = e;
                    // Only try fallback maintenance DBs if this DB genuinely does not exist
                    if !db_missing {
                        break;
                    }
                }
            }
        }
    }

    Err(last_err)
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

    let active_db_name = client
        .query_one("SELECT current_database()", &[])
        .await
        .ok()
        .and_then(|r| r.try_get::<_, String>(0).ok())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| db_name.to_string());

    // Discover available databases on the server (best-effort; some wire-compat engines like QuestDB omit pg_database)
    let databases: Vec<String> = client
        .query(
            "SELECT datname FROM pg_database WHERE datistemplate = false ORDER BY datname",
            &[],
        )
        .await
        .ok()
        .map(|rows| rows.into_iter().filter_map(|r| r.try_get::<_, String>(0).ok()).collect())
        .unwrap_or_default();

    // Discover ALL user schemas in the current database (including empty schemas!)
    let mut schemas: Vec<String> = client
        .query(
            "SELECT nspname FROM pg_namespace
             WHERE nspname NOT IN ('pg_catalog', 'information_schema')
               AND nspname NOT LIKE 'pg_%'
             ORDER BY nspname",
            &[],
        )
        .await
        .ok()
        .map(|rows| rows.into_iter().filter_map(|r| r.try_get::<_, String>(0).ok()).collect())
        .unwrap_or_default();

    // Tables & Views (with QuestDB `tables()` fallback if information_schema.tables is unsupported)
    let tbl_rows_res = client
        .query(
            "SELECT table_schema, table_name, table_type
             FROM information_schema.tables
             WHERE table_schema NOT IN ('pg_catalog', 'information_schema')
             ORDER BY table_schema, table_name",
            &[],
        )
        .await;

    let mut table_map: BTreeMap<(String, String), TableMeta> = BTreeMap::new();
    match tbl_rows_res {
        Ok(tbl_rows) => {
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
                        size_bytes: None,
                        columns: Vec::new(),
                        ddl: None,
                    },
                );
            }
            // O(1) catalog stats (estimated rows + total relation size) using pg_stat_user_tables fallback before ANALYZE!
            if let Ok(stat_rows) = client
                .query(
                    "SELECT n.nspname, c.relname,
                            GREATEST(COALESCE(s.n_live_tup, 0), GREATEST(c.reltuples, 0)::bigint),
                            pg_total_relation_size(c.oid)::bigint
                     FROM pg_class c
                     JOIN pg_namespace n ON n.oid = c.relnamespace
                     LEFT JOIN pg_stat_user_tables s ON s.relid = c.oid
                     WHERE c.relkind IN ('r', 'p', 'm')
                       AND n.nspname NOT IN ('pg_catalog', 'information_schema')
                       AND n.nspname NOT LIKE 'pg_%'",
                    &[],
                )
                .await
            {
                for sr in stat_rows {
                    let s: String = sr.get(0);
                    let t: String = sr.get(1);
                    let est: i64 = sr.get(2);
                    let sz: i64 = sr.get(3);
                    if let Some(tbl) = table_map.get_mut(&(s, t)) {
                        tbl.row_count_estimate = Some(est);
                        tbl.size_bytes = Some(sz);
                    }
                }
            }
        }
        Err(info_err) => {
            // Fallback for QuestDB or restricted Postgres-wire engines
            if let Ok(qdb_rows) = client.query("SELECT table_name FROM tables()", &[]).await {
                for r in qdb_rows {
                    if let Ok(name) = r.try_get::<_, String>(0) {
                        let mut cols = Vec::new();
                        if let Ok(crows) = client
                            .query(
                                &format!(
                                    "SELECT column, type FROM table_columns('{}')",
                                    name.replace('\'', "''")
                                ),
                                &[],
                            )
                            .await
                        {
                            for cr in crows {
                                if let (Ok(cn), Ok(ct)) =
                                    (cr.try_get::<_, String>(0), cr.try_get::<_, String>(1))
                                {
                                    cols.push(ColumnMeta {
                                        name: cn,
                                        data_type: ct,
                                        nullable: true,
                                        is_primary_key: false,
                                        is_foreign_key: false,
                                        default_value: None,
                                    });
                                }
                            }
                        }
                        table_map.insert(
                            ("public".into(), name.clone()),
                            TableMeta {
                                schema: "public".into(),
                                name,
                                is_view: false,
                                row_count_estimate: None,
                                size_bytes: None,
                                columns: cols,
                                ddl: None,
                            },
                        );
                    }
                }
            } else {
                return Err(format!("PostgreSQL table introspection error: {}", info_err));
            }
        }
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

    // Indexes via pg_indexes + pg_index
    let idx_rows = client
        .query(
            "SELECT
                n.nspname AS table_schema,
                t.relname AS table_name,
                i.relname AS index_name,
                ix.indisprimary,
                ix.indisunique,
                am.amname AS method,
                pg_get_indexdef(i.oid) AS definition,
                COALESCE(string_agg(a.attname, ', ' ORDER BY ord.n), '') AS cols
             FROM pg_index ix
             JOIN pg_class i ON i.oid = ix.indexrelid
             JOIN pg_class t ON t.oid = ix.indrelid
             JOIN pg_namespace n ON n.oid = t.relnamespace
             JOIN pg_am am ON am.oid = i.relam
             LEFT JOIN LATERAL unnest(ix.indkey) WITH ORDINALITY AS ord(attnum, n) ON TRUE
             LEFT JOIN pg_attribute a ON a.attrelid = t.oid AND a.attnum = ord.attnum
             WHERE n.nspname NOT IN ('pg_catalog', 'information_schema')
               AND n.nspname NOT LIKE 'pg_%'
             GROUP BY n.nspname, t.relname, i.relname, ix.indisprimary, ix.indisunique, am.amname, i.oid
             ORDER BY n.nspname, t.relname, ix.indisprimary DESC, i.relname",
            &[],
        )
        .await
        .unwrap_or_default();

    let mut indexes = Vec::new();
    for r in idx_rows {
        let cols_csv: String = r.get(7);
        let cols: Vec<String> = cols_csv
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        indexes.push(IndexMeta {
            table_schema: r.get(0),
            table_name: r.get(1),
            name: r.get(2),
            is_primary: r.get(3),
            is_unique: r.get(4),
            method: r.get(5),
            definition: r.get(6),
            columns: cols,
        });
    }

    // Triggers
    let trig_rows = client
        .query(
            "SELECT trigger_name, event_object_table, action_timing || ' ' || event_manipulation
             FROM information_schema.triggers
             WHERE trigger_schema NOT IN ('pg_catalog', 'information_schema')
             ORDER BY event_object_table, trigger_name",
            &[],
        )
        .await
        .unwrap_or_default();
    let triggers: Vec<TriggerMeta> = trig_rows
        .into_iter()
        .map(|r| TriggerMeta {
            name: r.get(0),
            table_name: r.get(1),
            timing_event: r.get(2),
        })
        .collect();

    let tables: Vec<TableMeta> = table_map.into_values().collect();
    for t in &tables {
        if !t.schema.is_empty() && !schemas.iter().any(|s| s == &t.schema) {
            schemas.push(t.schema.clone());
        }
    }
    schemas.sort();
    schemas.dedup();

    Ok(SchemaGraph {
        database_name: active_db_name,
        server_version: version,
        databases,
        schemas,
        catalog_schemas: Default::default(),
        tables,
        foreign_keys,
        indexes,
        triggers,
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
        Type::NUMERIC => row
            .try_get::<_, Option<PgRawValue>>(idx)
            .ok()
            .flatten()
            .map(|v| {
                if let Ok(f) = v.0.parse::<f64>() {
                    CellValue::Float(f)
                } else {
                    CellValue::Text(v.0)
                }
            })
            .unwrap_or(CellValue::Null),
        Type::JSON | Type::JSONB | Type::UUID => row
            .try_get::<_, Option<PgRawValue>>(idx)
            .ok()
            .flatten()
            .map(|v| CellValue::Text(v.0))
            .unwrap_or(CellValue::Null),
        _ => row
            .try_get::<_, Option<String>>(idx)
            .ok()
            .flatten()
            .map(CellValue::Text)
            .or_else(|| {
                row.try_get::<_, Option<PgRawValue>>(idx)
                    .ok()
                    .flatten()
                    .map(|v| CellValue::Text(v.0))
            })
            .unwrap_or(CellValue::Null),
    }
}
