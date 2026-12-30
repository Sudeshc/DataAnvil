// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::db::auth::{
    generate_aws_rds_iam_token, resolve_aws_credentials, resolve_azure_entra_token,
};
use crate::models::{
    AuthMode, CellValue, ColumnMeta, ConnectionProfile, ForeignKeyMeta, IndexMeta, QueryResult,
    SchemaGraph, SslMode, TableMeta, TriggerMeta,
};
use mysql::prelude::Queryable;
use mysql::{ClientIdentity, Conn, OptsBuilder, SslOpts, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::time::Instant;

fn build_mysql_ssl_opts(profile: &ConnectionProfile) -> SslOpts {
    let mut ssl = SslOpts::default();
    if profile.trust_server_cert && profile.ssl_mode != SslMode::VerifyCa {
        ssl = ssl.with_danger_accept_invalid_certs(true);
        if !profile.auth.verify_hostname {
            ssl = ssl.with_danger_skip_domain_validation(true);
        }
    } else if profile.ssl_mode == SslMode::VerifyCa && !profile.auth.verify_hostname {
        ssl = ssl.with_danger_skip_domain_validation(true);
    }
    if !profile.auth.ca_cert_path.trim().is_empty() {
        ssl = ssl.with_root_cert_path(Some(PathBuf::from(profile.auth.ca_cert_path.trim())));
    }
    if !profile.auth.client_cert_path.trim().is_empty() {
        let mut ident = ClientIdentity::new(PathBuf::from(profile.auth.client_cert_path.trim()));
        if !profile.auth.client_key_path.trim().is_empty() {
            ident = ident.with_password(profile.auth.client_key_path.trim().to_string());
        }
        ssl = ssl.with_client_identity(Some(ident));
    }
    ssl
}

pub fn connect_mysql(
    profile: &ConnectionProfile,
    host_override: Option<&str>,
    port_override: Option<u16>,
) -> Result<Conn, String> {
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

    let primary_host = host_override.unwrap_or(&profile.host).trim();
    let primary_port = port_override.unwrap_or(profile.port);
    let mut endpoints: Vec<(String, u16)> = Vec::new();
    for part in primary_host.split(',') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        if let Some((h, ps)) = p.rsplit_once(':') {
            endpoints.push((h.trim().to_string(), ps.trim().parse().unwrap_or(primary_port)));
        } else {
            endpoints.push((p.to_string(), primary_port));
        }
    }
    if host_override.is_none() && !profile.auth.multi_hosts.trim().is_empty() {
        for part in profile.auth.multi_hosts.split(',') {
            let p = part.trim();
            if p.is_empty() {
                continue;
            }
            if let Some((h, ps)) = p.rsplit_once(':') {
                endpoints.push((h.trim().to_string(), ps.trim().parse().unwrap_or(primary_port)));
            } else {
                endpoints.push((p.to_string(), primary_port));
            }
        }
    }
    if endpoints.is_empty() {
        endpoints.push((primary_host.to_string(), primary_port));
    }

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

    let init_sqls: Vec<String> = profile
        .auth
        .driver_properties
        .get("init")
        .map(|s| s.split(';').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect())
        .unwrap_or_default();

    let mut last_err = String::new();
    for (ep_host, ep_port) in endpoints {
        let mut opts = OptsBuilder::new()
            .ip_or_hostname(Some(ep_host.as_str()))
            .tcp_port(ep_port)
            .user(if profile.username.is_empty() {
                None
            } else {
                Some(profile.username.as_str())
            })
            .pass(effective_password.as_deref())
            .db_name(if profile.database.is_empty() {
                None
            } else {
                Some(profile.database.as_str())
            })
            .tcp_connect_timeout(Some(std::time::Duration::from_secs(
                profile.query_timeout_secs.clamp(8, 30),
            )))
            .read_timeout(Some(std::time::Duration::from_secs(20)))
            .write_timeout(Some(std::time::Duration::from_secs(15)));

        if !init_sqls.is_empty() {
            opts = opts.init(init_sqls.clone());
        }
        if let Some(ka) = profile
            .auth
            .driver_properties
            .get("tcp_keepalive_time_ms")
            .and_then(|v| v.parse::<u32>().ok())
        {
            opts = opts.tcp_keepalive_time_ms(Some(ka));
        }

        let res = match effective_ssl {
            SslMode::Disable => {
                Conn::new(opts).map_err(|e| format!("MySQL connection error: {}", e))
            }
            SslMode::Prefer => {
                let ssl = build_mysql_ssl_opts(profile);
                match Conn::new(opts.clone().ssl_opts(ssl)) {
                    Ok(c) => Ok(c),
                    Err(tls_err) => {
                        let emsg = tls_err.to_string().to_lowercase();
                        // Do not mask real authentication failures by retrying plain TCP
                        if emsg.contains("access denied") || emsg.contains("1045") {
                            Err(format!("MySQL authentication error: {}", tls_err))
                        } else {
                            Conn::new(opts).map_err(|e| {
                                format!("MySQL connection error (TLS failed: {}): {}", tls_err, e)
                            })
                        }
                    }
                }
            }
            SslMode::Require | SslMode::VerifyCa => {
                let ssl = build_mysql_ssl_opts(profile);
                Conn::new(opts.ssl_opts(ssl))
                    .map_err(|e| format!("MySQL TLS connection error: {}", e))
            }
        };

        match res {
            Ok(conn) => return Ok(conn),
            Err(e) => last_err = e,
        }
    }

    Err(last_err)
}

pub fn introspect_mysql(conn: &mut Conn, db_name: &str) -> Result<SchemaGraph, String> {
    let version: String = conn
        .query_first("SELECT VERSION()")
        .ok()
        .flatten()
        .unwrap_or_else(|| "MySQL".into());

    let databases: Vec<String> = conn
        .query::<String, _>("SHOW DATABASES")
        .unwrap_or_default()
        .into_iter()
        .filter(|d| !matches!(d.as_str(), "information_schema" | "mysql" | "performance_schema" | "sys"))
        .collect();

    // On large multi-DB MySQL/MariaDB servers (> 5 DBs) when no specific database is set,
    // return the database list immediately (< 150ms) and lazy-load tables when expanded!
    if db_name.trim().is_empty() && databases.len() > 5 {
        return Ok(SchemaGraph {
            database_name: format!("{} databases", databases.len()),
            server_version: format!("MySQL {}", version),
            schemas: databases.clone(),
            catalog_schemas: Default::default(),
            databases,
            tables: Vec::new(),
            foreign_keys: Vec::new(),
            indexes: Vec::new(),
            triggers: Vec::new(),
        });
    }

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

    // Tables (with O(1) InnoDB catalog row estimate + total data/index size in bytes)
    let tbl_sql = format!(
        "SELECT TABLE_SCHEMA, TABLE_NAME, TABLE_TYPE,
                COALESCE(TABLE_ROWS, 0),
                COALESCE(DATA_LENGTH, 0) + COALESCE(INDEX_LENGTH, 0)
         FROM information_schema.TABLES
         WHERE {}
         ORDER BY TABLE_SCHEMA, TABLE_NAME",
        schema_filter
    );
    let tbl_rows: Vec<(String, String, String, i64, i64)> = conn
        .query(tbl_sql)
        .map_err(|e| format!("MySQL table introspection error: {}", e))?;

    let mut table_map: BTreeMap<(String, String), TableMeta> = BTreeMap::new();
    for (schema, name, ttype, est_rows, total_bytes) in tbl_rows {
        let is_view = ttype.to_uppercase().contains("VIEW");
        table_map.insert(
            (schema.clone(), name.clone()),
            TableMeta {
                schema,
                name,
                is_view,
                row_count_estimate: if is_view { None } else { Some(est_rows) },
                size_bytes: if is_view { None } else { Some(total_bytes) },
                columns: Vec::new(),
                ddl: None,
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

    // Indexes via information_schema.STATISTICS
    type MysqlIdxRow = (String, String, String, i64, String, String);
    let idx_sql = format!(
        "SELECT TABLE_SCHEMA, TABLE_NAME, INDEX_NAME, NON_UNIQUE, COLUMN_NAME, INDEX_TYPE
         FROM information_schema.STATISTICS
         WHERE {}
         ORDER BY TABLE_SCHEMA, TABLE_NAME, INDEX_NAME, SEQ_IN_INDEX",
        schema_filter
    );
    let idx_rows: Vec<MysqlIdxRow> = conn.query(idx_sql).unwrap_or_default();
    let mut idx_map: BTreeMap<(String, String, String), IndexMeta> = BTreeMap::new();
    for (schema, table, idx_name, non_unique, col_name, idx_type) in idx_rows {
        let is_primary = idx_name.eq_ignore_ascii_case("PRIMARY");
        let is_unique = non_unique == 0;
        let entry = idx_map
            .entry((schema.clone(), table.clone(), idx_name.clone()))
            .or_insert_with(|| IndexMeta {
                name: idx_name,
                table_schema: schema,
                table_name: table,
                columns: Vec::new(),
                is_primary,
                is_unique,
                method: idx_type,
                definition: String::new(),
            });
        entry.columns.push(col_name);
    }
    let indexes: Vec<IndexMeta> = idx_map
        .into_values()
        .map(|mut ix| {
            ix.definition = if ix.is_primary {
                format!("PRIMARY KEY ({})", ix.columns.join(", "))
            } else {
                format!(
                    "CREATE {}INDEX `{}` ON `{}` ({}) USING {}",
                    if ix.is_unique { "UNIQUE " } else { "" },
                    ix.name,
                    ix.table_name,
                    ix.columns.join(", "),
                    ix.method
                )
            };
            ix
        })
        .collect();

    // Triggers
    let trig_sql = if db_name.trim().is_empty() {
        "SELECT TRIGGER_NAME, EVENT_OBJECT_TABLE, CONCAT(ACTION_TIMING, ' ', EVENT_MANIPULATION)
         FROM information_schema.TRIGGERS
         WHERE TRIGGER_SCHEMA NOT IN ('information_schema', 'mysql', 'performance_schema', 'sys')"
            .to_string()
    } else {
        format!(
            "SELECT TRIGGER_NAME, EVENT_OBJECT_TABLE, CONCAT(ACTION_TIMING, ' ', EVENT_MANIPULATION)
             FROM information_schema.TRIGGERS
             WHERE TRIGGER_SCHEMA = '{}'",
            db_name.replace('\'', "''")
        )
    };
    let trig_rows: Vec<(String, String, String)> = conn.query(trig_sql).unwrap_or_default();
    let triggers: Vec<TriggerMeta> = trig_rows
        .into_iter()
        .map(|(name, table_name, timing_event)| TriggerMeta {
            name,
            table_name,
            timing_event,
        })
        .collect();

    let schemas = if db_name.trim().is_empty() {
        databases.clone()
    } else {
        vec![db_name.trim().to_string()]
    };

    Ok(SchemaGraph {
        database_name: db_name.to_string(),
        server_version: format!("MySQL {}", version),
        databases,
        schemas,
        catalog_schemas: Default::default(),
        tables: table_map.into_values().collect(),
        foreign_keys,
        indexes,
        triggers,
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
