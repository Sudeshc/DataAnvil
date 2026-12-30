// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::db::auth::resolve_azure_entra_token;
use crate::models::{
    AuthMode, CellValue, ColumnMeta, ConnectionProfile, ForeignKeyMeta, IndexMeta, QueryResult,
    SchemaGraph, SslMode, TableMeta, TriggerMeta,
};
use std::collections::{BTreeMap, HashSet};
use std::time::Instant;
use tiberius::{AuthMethod, Client, ColumnData, Config, EncryptionLevel};
use tokio::net::TcpStream;
use tokio_util::compat::{Compat, TokioAsyncWriteCompatExt};

pub type MssqlClient = Client<Compat<TcpStream>>;

/// Resolves a SQL Server named instance port via the SQL Server Browser UDP 1434 protocol (`CLNT_UCAST_INST`).
fn resolve_mssql_instance_port(host: &str, instance_name: &str) -> Option<u16> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    let _ = sock.set_read_timeout(Some(std::time::Duration::from_secs(2)));
    let _ = sock.set_write_timeout(Some(std::time::Duration::from_secs(2)));
    let mut req = Vec::with_capacity(instance_name.len() + 2);
    req.push(0x04); // CLNT_UCAST_INST
    req.extend_from_slice(instance_name.trim().as_bytes());
    req.push(0x00);
    let target = format!("{}:1434", host.trim());
    sock.send_to(&req, &target).ok()?;
    let mut buf = [0u8; 4096];
    let (n, _) = sock.recv_from(&mut buf).ok()?;
    if n <= 3 {
        return None;
    }
    let body = String::from_utf8_lossy(&buf[3..n]);
    let parts: Vec<&str> = body.split(';').collect();
    for pair in parts.chunks(2) {
        if pair.len() == 2 && pair[0].eq_ignore_ascii_case("tcp") {
            if let Ok(port) = pair[1].trim().parse::<u16>() {
                return Some(port);
            }
        }
    }
    None
}

pub async fn connect_mssql(
    profile: &ConnectionProfile,
    host_override: Option<&str>,
    port_override: Option<u16>,
) -> Result<MssqlClient, String> {
    let raw_host = host_override.unwrap_or(&profile.host).trim();
    let (resolved_host, instance_from_host) = if let Some((h, inst)) = raw_host.split_once('\\') {
        (h.trim().to_string(), Some(inst.trim().to_string()))
    } else {
        (raw_host.to_string(), None)
    };
    let explicit_instance = if !profile.auth.instance_name.trim().is_empty() {
        Some(profile.auth.instance_name.trim().to_string())
    } else {
        instance_from_host
    };
    let mut resolved_port = port_override.unwrap_or(profile.port);
    if host_override.is_none() {
        if let Some(inst) = &explicit_instance {
            if resolved_port == 0 || resolved_port == 1433 {
                if let Some(p) = resolve_mssql_instance_port(&resolved_host, inst) {
                    resolved_port = p;
                }
            }
        }
    }
    if resolved_port == 0 {
        resolved_port = 1433;
    }

    let build_config = |enc: EncryptionLevel| -> Result<Config, String> {
        let mut config = Config::new();
        config.host(&resolved_host);
        config.port(resolved_port);
        if let Some(inst) = &explicit_instance {
            config.instance_name(inst);
        }
        if !profile.database.is_empty() {
            config.database(&profile.database);
        }
        let app_name = if profile.auth.application_name.trim().is_empty() {
            "DataAnvil"
        } else {
            profile.auth.application_name.trim()
        };
        config.application_name(app_name);
        if profile
            .auth
            .driver_properties
            .get("ApplicationIntent")
            .map(|v| v.eq_ignore_ascii_case("ReadOnly"))
            .unwrap_or(false)
        {
            config.readonly(true);
        }

        match profile.auth.mode {
            AuthMode::WindowsIntegrated => {
                #[cfg(windows)]
                {
                    if profile.username.trim().is_empty() {
                        config.authentication(AuthMethod::Integrated);
                    } else {
                        let full_user = if profile.username.contains('\\')
                            || profile.auth.windows_domain.trim().is_empty()
                        {
                            profile.username.trim().to_string()
                        } else {
                            format!(
                                "{}\\{}",
                                profile.auth.windows_domain.trim(),
                                profile.username.trim()
                            )
                        };
                        config.authentication(AuthMethod::windows(full_user, profile.password.clone()));
                    }
                }
                #[cfg(not(windows))]
                {
                    return Err(
                        "Windows Integrated SSPI/NTLM authentication is only supported on Windows. Use SQL Server Login or Microsoft Entra ID on macOS/Linux."
                            .into(),
                    );
                }
            }
            AuthMode::AzureEntraToken => {
                let token = resolve_azure_entra_token(profile)?;
                config.authentication(AuthMethod::aad_token(token));
            }
            _ => {
                config.authentication(AuthMethod::sql_server(
                    profile.username.as_str(),
                    profile.password.as_str(),
                ));
            }
        }

        config.encryption(enc);
        let ca_path = profile.auth.ca_cert_path.trim();
        if !ca_path.is_empty() {
            config.trust_cert_ca(ca_path);
        } else if enc != EncryptionLevel::NotSupported
            && profile.trust_server_cert
            && profile.ssl_mode != SslMode::VerifyCa
        {
            config.trust_cert();
        }
        Ok(config)
    };

    let primary_enc = match profile.ssl_mode {
        SslMode::Disable => EncryptionLevel::NotSupported,
        SslMode::Prefer => EncryptionLevel::On,
        SslMode::Require | SslMode::VerifyCa => EncryptionLevel::Required,
    };

    let connect_once = |enc: EncryptionLevel| async move {
        let config = build_config(enc)?;
        let addr = config.get_addr();
        let tcp = tokio::time::timeout(
            std::time::Duration::from_secs(profile.query_timeout_secs.clamp(8, 20)),
            TcpStream::connect(addr),
        )
        .await
        .map_err(|_| "MSSQL connection timed out".to_string())?
        .map_err(|e| format!("MSSQL TCP connect error: {}", e))?;
        tcp.set_nodelay(true).ok();

        tokio::time::timeout(
            std::time::Duration::from_secs(14),
            Client::connect(config, tcp.compat_write()),
        )
        .await
        .map_err(|_| "MSSQL TLS/login handshake timed out".to_string())?
        .map_err(|e| format!("MSSQL login error: {}", e))
    };

    match connect_once(primary_enc).await {
        Ok(client) => Ok(client),
        Err(first_err)
            if profile.ssl_mode == SslMode::Prefer
                && profile.trust_server_cert
                && !first_err.to_lowercase().contains("login failed") =>
        {
            // Legacy SQL Server 2008 R2 / 2012 / 2014 TLS 1.0/1.1 fallback when Prefer is selected
            connect_once(EncryptionLevel::NotSupported)
                .await
                .map_err(|_| first_err)
        }
        Err(e) => Err(e),
    }
}

pub async fn introspect_mssql(
    client: &mut MssqlClient,
    db_name: &str,
) -> Result<SchemaGraph, String> {
    let version = if let Ok(stream) = client
        .simple_query("SELECT CAST(SERVERPROPERTY('ProductVersion') AS NVARCHAR(128))")
        .await
    {
        stream
            .into_row()
            .await
            .ok()
            .flatten()
            .and_then(|r| r.get::<&str, _>(0).map(|v| format!("SQL Server {}", v)))
            .unwrap_or_else(|| "SQL Server".into())
    } else {
        "SQL Server".into()
    };

    // Foreign keys
    let mut foreign_keys = Vec::new();
    let mut fk_set: HashSet<(String, String, String)> = HashSet::new();
    if let Ok(stream) = client
        .simple_query(
            "SELECT
                fk.name,
                ps.name AS from_schema,
                pt.name AS from_table,
                pc.name AS from_column,
                rs.name AS to_schema,
                rt.name AS to_table,
                rc.name AS to_column
             FROM sys.foreign_keys fk
             JOIN sys.foreign_key_columns fkc ON fk.object_id = fkc.constraint_object_id
             JOIN sys.tables pt ON fkc.parent_object_id = pt.object_id
             JOIN sys.schemas ps ON pt.schema_id = ps.schema_id
             JOIN sys.columns pc ON fkc.parent_object_id = pc.object_id AND fkc.parent_column_id = pc.column_id
             JOIN sys.tables rt ON fkc.referenced_object_id = rt.object_id
             JOIN sys.schemas rs ON rt.schema_id = rs.schema_id
             JOIN sys.columns rc ON fkc.referenced_object_id = rc.object_id AND fkc.referenced_column_id = rc.column_id",
        )
        .await
    {
        if let Ok(rows) = stream.into_first_result().await {
            for r in rows {
                let name = r.get::<&str, _>(0).unwrap_or_default().to_string();
                let fs = r.get::<&str, _>(1).unwrap_or_default().to_string();
                let ft = r.get::<&str, _>(2).unwrap_or_default().to_string();
                let fc = r.get::<&str, _>(3).unwrap_or_default().to_string();
                let ts = r.get::<&str, _>(4).unwrap_or_default().to_string();
                let tt = r.get::<&str, _>(5).unwrap_or_default().to_string();
                let tc = r.get::<&str, _>(6).unwrap_or_default().to_string();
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
        }
    }

    // Primary keys
    let mut pk_set: HashSet<(String, String, String)> = HashSet::new();
    if let Ok(stream) = client
        .simple_query(
            "SELECT ku.TABLE_SCHEMA, ku.TABLE_NAME, ku.COLUMN_NAME
             FROM INFORMATION_SCHEMA.TABLE_CONSTRAINTS tc
             JOIN INFORMATION_SCHEMA.KEY_COLUMN_USAGE ku
               ON tc.CONSTRAINT_NAME = ku.CONSTRAINT_NAME AND tc.TABLE_SCHEMA = ku.TABLE_SCHEMA
             WHERE tc.CONSTRAINT_TYPE = 'PRIMARY KEY'",
        )
        .await
    {
        if let Ok(rows) = stream.into_first_result().await {
            for r in rows {
                pk_set.insert((
                    r.get::<&str, _>(0).unwrap_or_default().to_string(),
                    r.get::<&str, _>(1).unwrap_or_default().to_string(),
                    r.get::<&str, _>(2).unwrap_or_default().to_string(),
                ));
            }
        }
    }

    // Tables & Views
    let tbl_stream = client
        .simple_query(
            "SELECT TABLE_SCHEMA, TABLE_NAME, TABLE_TYPE
             FROM INFORMATION_SCHEMA.TABLES
             ORDER BY TABLE_SCHEMA, TABLE_NAME",
        )
        .await
        .map_err(|e| format!("MSSQL table introspection error: {}", e))?;
    let tbl_rows = tbl_stream
        .into_first_result()
        .await
        .map_err(|e| format!("MSSQL table read error: {}", e))?;

    let mut table_map: BTreeMap<(String, String), TableMeta> = BTreeMap::new();
    for r in tbl_rows {
        let schema = r.get::<&str, _>(0).unwrap_or("dbo").to_string();
        let name = r.get::<&str, _>(1).unwrap_or_default().to_string();
        let ttype = r.get::<&str, _>(2).unwrap_or_default();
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

    // O(1) DMV catalog stats (exact partition row counts + total allocated bytes, pre-aggregating
    // sys.allocation_units by container_id so LOB/NVARCHAR(MAX) allocation units never fan out p.rows!)
    if let Ok(stat_stream) = client
        .simple_query(
            "SELECT s.name, t.name,
                    CAST(SUM(CASE WHEN p.index_id IN (0, 1) THEN p.rows ELSE 0 END) AS BIGINT),
                    CAST(COALESCE(SUM(au.total_pages), 0) * 8192 AS BIGINT)
             FROM sys.tables t
             JOIN sys.schemas s ON t.schema_id = s.schema_id
             JOIN sys.partitions p ON t.object_id = p.object_id
             LEFT JOIN (
                 SELECT container_id, SUM(total_pages) AS total_pages
                 FROM sys.allocation_units
                 GROUP BY container_id
             ) au ON p.partition_id = au.container_id
             GROUP BY s.name, t.name",
        )
        .await
    {
        if let Ok(stat_rows) = stat_stream.into_first_result().await {
            for r in stat_rows {
                let s = r.get::<&str, _>(0).unwrap_or("dbo").to_string();
                let t = r.get::<&str, _>(1).unwrap_or_default().to_string();
                let est = r.get::<i64, _>(2);
                let sz = r.get::<i64, _>(3);
                if let Some(tbl) = table_map.get_mut(&(s, t)) {
                    tbl.row_count_estimate = est;
                    tbl.size_bytes = sz;
                }
            }
        }
    }

    // Columns
    if let Ok(col_stream) = client
        .simple_query(
            "SELECT TABLE_SCHEMA, TABLE_NAME, COLUMN_NAME, DATA_TYPE, IS_NULLABLE, COLUMN_DEFAULT
             FROM INFORMATION_SCHEMA.COLUMNS
             ORDER BY TABLE_SCHEMA, TABLE_NAME, ORDINAL_POSITION",
        )
        .await
    {
        if let Ok(col_rows) = col_stream.into_first_result().await {
            for r in col_rows {
                let schema = r.get::<&str, _>(0).unwrap_or("dbo").to_string();
                let table = r.get::<&str, _>(1).unwrap_or_default().to_string();
                let col_name = r.get::<&str, _>(2).unwrap_or_default().to_string();
                let data_type = r.get::<&str, _>(3).unwrap_or_default().to_string();
                let is_null = r.get::<&str, _>(4).unwrap_or("YES");
                let default_val = r.get::<&str, _>(5).map(String::from);

                if let Some(tbl) = table_map.get_mut(&(schema.clone(), table.clone())) {
                    let key = (schema, table, col_name.clone());
                    tbl.columns.push(ColumnMeta {
                        name: col_name,
                        data_type,
                        nullable: is_null.eq_ignore_ascii_case("YES"),
                        is_primary_key: pk_set.contains(&key),
                        is_foreign_key: fk_set.contains(&key),
                        default_value: default_val,
                    });
                }
            }
        }
    }

    // Indexes via sys.indexes + sys.index_columns
    let mut idx_map: BTreeMap<(String, String, String), IndexMeta> = BTreeMap::new();
    if let Ok(idx_stream) = client
        .simple_query(
            "SELECT
                s.name AS table_schema,
                t.name AS table_name,
                i.name AS index_name,
                i.is_primary_key,
                i.is_unique,
                i.type_desc,
                c.name AS col_name
             FROM sys.indexes i
             JOIN sys.tables t ON i.object_id = t.object_id
             JOIN sys.schemas s ON t.schema_id = s.schema_id
             JOIN sys.index_columns ic ON i.object_id = ic.object_id AND i.index_id = ic.index_id
             JOIN sys.columns c ON ic.object_id = c.object_id AND ic.column_id = c.column_id
             WHERE i.name IS NOT NULL AND ic.is_included_column = 0
             ORDER BY s.name, t.name, i.is_primary_key DESC, i.name, ic.key_ordinal",
        )
        .await
    {
        if let Ok(idx_rows) = idx_stream.into_first_result().await {
            for r in idx_rows {
                let schema = r.get::<&str, _>(0).unwrap_or("dbo").to_string();
                let table = r.get::<&str, _>(1).unwrap_or_default().to_string();
                let name = r.get::<&str, _>(2).unwrap_or_default().to_string();
                let is_primary = r.get::<bool, _>(3).unwrap_or(false);
                let is_unique = r.get::<bool, _>(4).unwrap_or(false);
                let method = r.get::<&str, _>(5).unwrap_or("NONCLUSTERED").to_string();
                let col_name = r.get::<&str, _>(6).unwrap_or_default().to_string();

                let entry = idx_map
                    .entry((schema.clone(), table.clone(), name.clone()))
                    .or_insert_with(|| IndexMeta {
                        name,
                        table_schema: schema,
                        table_name: table,
                        columns: Vec::new(),
                        is_primary,
                        is_unique,
                        method,
                        definition: String::new(),
                    });
                if !col_name.is_empty() {
                    entry.columns.push(col_name);
                }
            }
        }
    }
    let indexes: Vec<IndexMeta> = idx_map
        .into_values()
        .map(|mut ix| {
            ix.definition = if ix.is_primary {
                format!("PRIMARY KEY {} ({})", ix.method, ix.columns.join(", "))
            } else {
                format!(
                    "CREATE {}{} INDEX [{}] ON [{}].[{}] ({})",
                    if ix.is_unique { "UNIQUE " } else { "" },
                    ix.method,
                    ix.name,
                    ix.table_schema,
                    ix.table_name,
                    ix.columns.join(", ")
                )
            };
            ix
        })
        .collect();

    // Triggers
    let mut triggers = Vec::new();
    if let Ok(trig_stream) = client
        .simple_query(
            "SELECT tr.name, t.name
             FROM sys.triggers tr
             JOIN sys.tables t ON tr.parent_id = t.object_id
             ORDER BY t.name, tr.name",
        )
        .await
    {
        if let Ok(rows) = trig_stream.into_first_result().await {
            for r in rows {
                triggers.push(TriggerMeta {
                    name: r.get::<&str, _>(0).unwrap_or_default().to_string(),
                    table_name: r.get::<&str, _>(1).unwrap_or_default().to_string(),
                    timing_event: "TRIGGER".into(),
                });
            }
        }
    }

    let active_db_name = if let Ok(stream) = client.simple_query("SELECT DB_NAME()").await {
        stream
            .into_row()
            .await
            .ok()
            .flatten()
            .and_then(|r| r.get::<&str, _>(0).map(|s| s.to_string()))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| db_name.to_string())
    } else {
        db_name.to_string()
    };

    let mut schemas: Vec<String> = Vec::new();
    if let Ok(sch_stream) = client
        .simple_query(
            "SELECT name FROM sys.schemas
             WHERE schema_id < 16384
               AND name NOT IN ('guest', 'INFORMATION_SCHEMA', 'sys')
             ORDER BY name",
        )
        .await
    {
        if let Ok(rows) = sch_stream.into_first_result().await {
            for r in rows {
                if let Some(n) = r.get::<&str, _>(0) {
                    schemas.push(n.to_string());
                }
            }
        }
    }

    let mut databases = Vec::new();
    if let Ok(db_stream) = client
        .simple_query("SELECT name FROM sys.databases WHERE database_id > 4 ORDER BY name")
        .await
    {
        if let Ok(rows) = db_stream.into_first_result().await {
            for r in rows {
                if let Some(n) = r.get::<&str, _>(0) {
                    databases.push(n.to_string());
                }
            }
        }
    }
    if !active_db_name.is_empty() && !databases.iter().any(|d| d.eq_ignore_ascii_case(&active_db_name)) {
        databases.insert(0, active_db_name.clone());
    }

    let tables: Vec<TableMeta> = table_map.into_values().collect();
    for t in &tables {
        if !t.schema.is_empty() && !schemas.iter().any(|s| s.eq_ignore_ascii_case(&t.schema)) {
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

pub async fn execute_mssql_query(
    client: &mut MssqlClient,
    sql: &str,
    source_schema: Option<String>,
    source_table: Option<String>,
) -> Result<QueryResult, String> {
    let started = Instant::now();
    let stream = client
        .simple_query(sql.trim())
        .await
        .map_err(|e| format!("MSSQL query error: {}", e))?;

    let results = stream
        .into_results()
        .await
        .map_err(|e| format!("MSSQL result error: {}", e))?;

    let elapsed_ms = started.elapsed().as_millis() as u64;
    if results.is_empty() || results[0].is_empty() {
        return Ok(QueryResult {
            columns: vec!["Result".into()],
            rows: vec![vec![CellValue::Text("Command completed successfully".into())]],
            elapsed_ms,
            message: format!("Completed in {} ms", elapsed_ms),
            source_schema: None,
            source_table: None,
            sql: sql.to_string(),
        });
    }

    let first_set = &results[0];
    let columns: Vec<String> = first_set[0]
        .columns()
        .iter()
        .map(|c| c.name().to_string())
        .collect();

    let mut rows = Vec::with_capacity(first_set.len());
    for row in first_set {
        let mut cells = Vec::with_capacity(columns.len());
        for (idx, col_data) in row.cells().enumerate() {
            let cell = match col_data.1 {
                ColumnData::U8(Some(v)) => CellValue::Int(*v as i64),
                ColumnData::I16(Some(v)) => CellValue::Int(*v as i64),
                ColumnData::I32(Some(v)) => CellValue::Int(*v as i64),
                ColumnData::I64(Some(v)) => CellValue::Int(*v),
                ColumnData::F32(Some(v)) => CellValue::Float(*v as f64),
                ColumnData::F64(Some(v)) => CellValue::Float(*v),
                ColumnData::Bit(Some(v)) => CellValue::Bool(*v),
                ColumnData::String(Some(s)) => CellValue::Text(s.to_string()),
                ColumnData::Binary(Some(b)) => CellValue::Bytes(b.to_vec()),
                ColumnData::Numeric(Some(n)) => {
                    let s = n.to_string();
                    if let Ok(f) = s.parse::<f64>() {
                        CellValue::Float(f)
                    } else {
                        CellValue::Text(s)
                    }
                }
                ColumnData::Guid(Some(g)) => CellValue::Text(g.to_string()),
                ColumnData::Xml(Some(x)) => CellValue::Text(x.to_string()),
                ColumnData::Date(Some(_)) => row
                    .try_get::<chrono::NaiveDate, _>(idx)
                    .ok()
                    .flatten()
                    .map(|d| CellValue::Text(d.to_string()))
                    .unwrap_or(CellValue::Null),
                ColumnData::DateTime(Some(_))
                | ColumnData::DateTime2(Some(_))
                | ColumnData::SmallDateTime(Some(_)) => row
                    .try_get::<chrono::NaiveDateTime, _>(idx)
                    .ok()
                    .flatten()
                    .map(|dt| CellValue::Text(dt.format("%Y-%m-%d %H:%M:%S").to_string()))
                    .unwrap_or(CellValue::Null),
                ColumnData::DateTimeOffset(Some(_)) => row
                    .try_get::<chrono::DateTime<chrono::FixedOffset>, _>(idx)
                    .ok()
                    .flatten()
                    .map(|dt| CellValue::Text(dt.to_rfc3339()))
                    .unwrap_or(CellValue::Null),
                ColumnData::Time(Some(_)) => row
                    .try_get::<chrono::NaiveTime, _>(idx)
                    .ok()
                    .flatten()
                    .map(|t| CellValue::Text(t.to_string()))
                    .unwrap_or(CellValue::Null),
                _ => CellValue::Null,
            };
            cells.push(cell);
        }
        rows.push(cells);
    }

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
