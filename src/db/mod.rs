// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

pub mod auth;
pub mod backup;
pub mod cassandra;
pub mod clickhouse;
pub mod couchdb;
pub mod datagen;
pub mod designer;
pub mod diff;
pub mod dynamodb;
pub mod elasticsearch;
pub mod extra_engines;
pub mod jdbc;
pub mod mongo;
pub mod monitor;
pub mod mssql;
pub mod mysql;
pub mod oracle;
pub mod postgres;
pub mod redis;
pub mod sql_to_nosql;
pub mod sqlite;
pub mod transfer;
pub mod users;

use crate::connections::{open_ssh_tunnel, ActiveSshTunnel};
use crate::models::{
    ActiveSessionInfo, BackupFormat, BackupReport, BackupSpec, CellValue, ColumnMeta,
    ConnectionProfile, DataDiffReport, DataTransferSpec, DbUserInfo, EngineKind, FileImportSpec,
    MockGenReport, MockGenSpec, QueryResult, RestoreReport, RestoreSpec, SchemaGraph,
    ServerMetric, ServerMonitorSnapshot, ServerVarEntry, TableDesignerDraft, TableMaintenanceOp,
    TableSizeInfo, TransferReport, TransferWriteMode, UserManageOp, UserPrivilegePreset,
};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

type CancelEntry = (Arc<AtomicBool>, Arc<tokio::sync::Notify>);

/// Thread-safe cooperative cancellation hub shared between the UI thread and the DB worker.
/// Calling `cancel(tab_id)` immediately wakes up the worker's `tokio::select!` branch and
/// fires server-side cancellation (e.g. PostgreSQL `CancelToken`) when supported.
#[derive(Clone, Default)]
pub struct QueryCancelHub {
    active: Arc<Mutex<HashMap<u64, CancelEntry>>>,
}

impl QueryCancelHub {
    pub fn register(&self, tab_id: u64) -> (Arc<AtomicBool>, Arc<tokio::sync::Notify>) {
        let flag = Arc::new(AtomicBool::new(false));
        let notify = Arc::new(tokio::sync::Notify::new());
        if let Ok(mut map) = self.active.lock() {
            map.insert(tab_id, (flag.clone(), notify.clone()));
        }
        (flag, notify)
    }

    pub fn cancel(&self, tab_id: u64) -> bool {
        if let Ok(map) = self.active.lock() {
            if let Some((flag, notify)) = map.get(&tab_id) {
                flag.store(true, Ordering::SeqCst);
                notify.notify_waiters();
                return true;
            }
        }
        false
    }

    pub fn clear(&self, tab_id: u64) {
        if let Ok(mut map) = self.active.lock() {
            map.remove(&tab_id);
        }
    }
}

/// Commands sent from the UI thread to the multi-connection background database worker.
#[derive(Debug)]
pub enum DbCommand {
    TestConnection {
        profile: ConnectionProfile,
    },
    Connect {
        profile: ConnectionProfile,
    },
    Disconnect {
        conn_id: String,
    },
    SetReadOnly {
        conn_id: String,
        read_only: bool,
    },
    RefreshSchema {
        conn_id: String,
    },
    LoadDatabaseObjects {
        conn_id: String,
        database: String,
    },
    LoadCatalogSchemas {
        conn_id: String,
        catalog: String,
    },
    LoadTableColumns {
        conn_id: String,
        schema: String,
        table: String,
    },
    SwitchDatabase {
        conn_id: String,
        database: String,
    },
    LoadTableStats {
        conn_id: String,
        schema: String,
        table: String,
    },
    ExecuteQuery {
        conn_id: String,
        tab_id: u64,
        sql: String,
        allow_mutations: bool,
        timeout_secs: Option<u64>,
    },
    ExplainQuery {
        conn_id: String,
        tab_id: u64,
        sql: String,
    },
    CommitSqlBatch {
        conn_id: String,
        tab_id: u64,
        statements: Vec<String>,
        refresh_sql: Option<String>,
    },
    TransferData {
        spec: DataTransferSpec,
    },
    ImportFile {
        spec: FileImportSpec,
    },
    TableMaintenance {
        conn_id: String,
        schema: String,
        table: String,
        op: TableMaintenanceOp,
    },
    ListUsers {
        conn_id: String,
    },
    ManageUser {
        conn_id: String,
        op: UserManageOp,
    },
    CompareData {
        source_conn_id: String,
        source_schema: String,
        source_table: String,
        target_conn_id: String,
        target_schema: String,
        target_table: String,
        key_col_hint: Option<String>,
        row_limit: usize,
    },
    ApplyDesigner {
        draft: TableDesignerDraft,
    },
    LoadServerMonitor {
        conn_id: String,
    },
    KillSession {
        conn_id: String,
        pid: String,
    },
    RunBackup {
        spec: BackupSpec,
    },
    RunRestore {
        spec: RestoreSpec,
    },
    GenerateMockData {
        spec: MockGenSpec,
    },
    StartBrowserOAuth {
        profile: ConnectionProfile,
    },
    LoadServerVariables {
        conn_id: String,
    },
    CreateDatabase {
        conn_id: String,
        db_name: String,
    },
    DropDatabase {
        conn_id: String,
        db_name: String,
    },
    PasteJsonDocuments {
        conn_id: String,
        schema: String,
        table: String,
        json_payload: String,
        tab_id: Option<u64>,
        refresh_sql: Option<String>,
    },
    DownloadJdbcDriver {
        driver_id: String,
    },
}

/// Events emitted from the multi-connection database worker back to the UI thread.
#[derive(Debug)]
pub enum DbEvent {
    TestResult {
        ok: bool,
        message: String,
    },
    Connected {
        profile: Box<ConnectionProfile>,
        schema: SchemaGraph,
        latency_ms: u64,
        warning: Option<String>,
    },
    ConnectionError {
        conn_id: String,
        message: String,
    },
    Disconnected {
        conn_id: String,
    },
    SchemaRefreshed {
        conn_id: String,
        schema: SchemaGraph,
    },
    DatabaseObjectsLoaded {
        conn_id: String,
        database: String,
        tables: Vec<crate::models::TableMeta>,
        indexes: Vec<crate::models::IndexMeta>,
        error: Option<String>,
    },
    CatalogSchemasLoaded {
        conn_id: String,
        catalog: String,
        schemas: Vec<String>,
        error: Option<String>,
    },
    TableColumnsLoaded {
        conn_id: String,
        schema: String,
        table: String,
        columns: Vec<crate::models::ColumnMeta>,
        error: Option<String>,
    },
    DatabaseSwitched {
        conn_id: String,
        database: String,
        schema: Option<SchemaGraph>,
        error: Option<String>,
    },
    TableStatsLoaded {
        conn_id: String,
        schema: String,
        table: String,
        row_count: Option<i64>,
        size_bytes: Option<i64>,
    },
    QueryFinished {
        conn_id: String,
        tab_id: u64,
        result: Result<QueryResult, String>,
    },
    ExplainFinished {
        tab_id: u64,
        result: Result<QueryResult, String>,
    },
    CommitFinished {
        tab_id: u64,
        count: usize,
        error: Option<String>,
    },
    TransferFinished {
        report: TransferReport,
    },
    MaintenanceFinished {
        ok: bool,
        message: String,
    },
    UsersLoaded {
        conn_id: String,
        result: Result<Vec<DbUserInfo>, String>,
    },
    UserManaged {
        ok: bool,
        message: String,
    },
    DataDiffFinished {
        result: Result<DataDiffReport, String>,
    },
    DesignerApplied {
        ok: bool,
        message: String,
    },
    ServerMonitorLoaded {
        conn_id: String,
        result: Result<ServerMonitorSnapshot, String>,
    },
    SessionKilled {
        ok: bool,
        message: String,
    },
    BackupFinished {
        report: BackupReport,
    },
    RestoreFinished {
        report: RestoreReport,
    },
    MockDataFinished {
        report: MockGenReport,
    },
    OAuthTokenReady {
        result: Result<String, String>,
    },
    ServerVariablesLoaded {
        conn_id: String,
        result: Result<Vec<ServerVarEntry>, String>,
    },
    DatabaseManaged {
        conn_id: String,
        ok: bool,
        message: String,
    },
    JdbcDriverDownloaded {
        result: Result<(String, String), String>,
    },
}

enum ActiveBackend {
    Sqlite(rusqlite::Connection),
    Postgres(tokio_postgres::Client),
    MySql(::mysql::Conn),
    MsSql(Box<mssql::MssqlClient>),
    ClickHouse(clickhouse::ClickHouseClient),
    Redis(Box<redis::RedisClient>),
    Mongo(Box<mongo::MongoClient>),
    Elasticsearch(elasticsearch::ElasticsearchClient),
    CouchDb(couchdb::CouchDbClient),
    Cassandra(Box<cassandra::CassandraClient>),
    DynamoDb(dynamodb::DynamoDbClient),
    Oracle(Box<oracle::OracleSession>),
    Jdbc(Box<jdbc::JdbcSession>),
    Extra(extra_engines::ExtraEngineClient),
}

struct LiveSession {
    profile: ConnectionProfile,
    backend: ActiveBackend,
    _tunnel: Option<ActiveSshTunnel>,
}

/// Classifies whether a SQL script performs mutating / DDL / destructive operations.
pub fn is_mutating_sql(sql: &str) -> bool {
    let mut cleaned = String::with_capacity(sql.len());
    for line in sql.lines() {
        let code = line.split("--").next().unwrap_or("");
        cleaned.push_str(code);
        cleaned.push(' ');
    }
    let upper = cleaned.to_uppercase();
    let tokens: Vec<&str> = upper
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|t| !t.is_empty())
        .collect();

    const MUTATING_KEYWORDS: &[&str] = &[
        "INSERT", "UPDATE", "DELETE", "DROP", "ALTER", "TRUNCATE", "CREATE", "REPLACE", "MERGE",
        "GRANT", "REVOKE", "VACUUM", "ATTACH", "DETACH", "FLUSHDB", "FLUSHALL", "DEL", "HSET",
        "LPUSH", "RPUSH", "SADD", "ZADD",
    ];
    tokens.iter().any(|t| MUTATING_KEYWORDS.contains(t))
}

/// Detects simple single-table `SELECT ... FROM <table>` queries so the Data Grid
/// can automatically unlock inline cell editing, row insertion, and row deletion.
pub fn detect_source_table(sql: &str) -> (Option<String>, Option<String>) {
    let upper = sql.to_uppercase();
    if !upper.trim_start().starts_with("SELECT")
        || upper.contains(" JOIN ")
        || upper.contains(" GROUP BY ")
    {
        return (None, None);
    }
    let Some(from_idx) = upper.find("FROM") else {
        return (None, None);
    };
    let after_from = sql[(from_idx + 4)..].trim_start();
    let token = after_from
        .split(|c: char| c.is_whitespace() || c == ';' || c == ',')
        .next()
        .unwrap_or("");
    if token.is_empty() || token.starts_with('(') {
        return (None, None);
    }
    let clean = |s: &str| {
        s.trim()
            .trim_matches('"')
            .trim_matches('`')
            .trim_matches('[')
            .trim_matches(']')
            .to_string()
    };
    if let Some((schema, table)) = token.split_once('.') {
        (Some(clean(schema)), Some(clean(table)))
    } else {
        (None, Some(clean(token)))
    }
}

/// Spawns the multi-connection database worker thread (supports 2-4+ simultaneous live DBs)
/// along with a thread-safe `QueryCancelHub` for instant query cancellation.
pub fn spawn_db_worker(
    ctx: egui::Context,
) -> (Sender<DbCommand>, Receiver<DbEvent>, QueryCancelHub) {
    let (cmd_tx, cmd_rx) = mpsc::channel::<DbCommand>();
    let (evt_tx, evt_rx) = mpsc::channel::<DbEvent>();
    let cancel_hub = QueryCancelHub::default();
    let worker_cancel_hub = cancel_hub.clone();

    thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("tokio runtime");

        let mut sessions: HashMap<String, LiveSession> = HashMap::new();

        while let Ok(cmd) = cmd_rx.recv() {
            match cmd {
                DbCommand::TestConnection { profile } => {
                    let mut steps: Vec<String> = Vec::new();
                    let total_started = Instant::now();

                    // Step 1: SSH Tunnel pre-check (if enabled)
                    if profile.ssh_tunnel.enabled {
                        let ssh_started = Instant::now();
                        match open_ssh_tunnel(&profile) {
                            Ok(tun) => {
                                steps.push(format!(
                                    "[PASS] SSH Tunnel: 127.0.0.1:{} -> {}:{} ({} ms)",
                                    tun.local_port,
                                    profile.host,
                                    profile.port,
                                    ssh_started.elapsed().as_millis()
                                ));
                                drop(tun);
                            }
                            Err(e) => {
                                steps.push(format!("[FAIL] SSH Tunnel: {}", e));
                                let _ = evt_tx.send(DbEvent::TestResult {
                                    ok: false,
                                    message: steps.join("\n"),
                                });
                                ctx.request_repaint();
                                continue;
                            }
                        }
                    } else {
                        steps.push("[SKIP] SSH Tunnel: Direct connection".into());
                    }

                    // Step 2: TLS & Certificate pre-check
                    if !profile.engine.is_file_based()
                        && profile.ssl_mode != crate::models::SslMode::Disable
                    {
                        match auth::build_tls_connector(&profile) {
                            Ok(_) => {
                                let ca_tag = if profile.auth.ca_cert_path.trim().is_empty() {
                                    "OS trust store"
                                } else {
                                    "Custom CA loaded"
                                };
                                let mtls_tag = if profile.auth.client_cert_path.trim().is_empty() {
                                    ""
                                } else {
                                    " + mTLS client cert"
                                };
                                steps.push(format!(
                                    "[PASS] TLS/Cert: {:?} ({}{})",
                                    profile.ssl_mode, ca_tag, mtls_tag
                                ));
                            }
                            Err(e) => {
                                steps.push(format!("[FAIL] TLS/Cert: {}", e));
                                let _ = evt_tx.send(DbEvent::TestResult {
                                    ok: false,
                                    message: steps.join("\n"),
                                });
                                ctx.request_repaint();
                                continue;
                            }
                        }
                    } else {
                        steps.push("[SKIP] TLS/Cert: Disabled or local file".into());
                    }

                    // Step 3 & 4: Authentication + Server Handshake + Schema Introspection (hard timeouts)
                    let open_timeout_secs = if profile.auth.driver_mode == crate::models::DriverMode::Jdbc {
                        45
                    } else if profile.engine == EngineKind::Oracle {
                        30
                    } else {
                        20
                    };
                    let auth_started = Instant::now();
                    let open_res = open_session_with_timeout(rt.handle(), &profile, open_timeout_secs);
                    match open_res {
                        Ok(sess) => {
                            let auth_ms = auth_started.elapsed().as_millis() as u64;
                            steps.push(format!(
                                "[PASS] Auth & Handshake ({}): {} ms",
                                profile.auth.mode.label(),
                                auth_ms
                            ));
                            let ver = match introspect_session_with_timeout(rt.handle(), sess, 15) {
                                Ok((_, Ok(s))) => format!(
                                    "{} ({} dbs, {} tables, {} indexes)",
                                    s.server_version,
                                    s.databases.len(),
                                    s.tables.len(),
                                    s.indexes.len()
                                ),
                                Ok((_, Err(e))) => format!("Connected (introspect note: {})", e),
                                Err(e) => format!("Connected (introspect warning: {})", e),
                            };
                            steps.push(format!(
                                "[PASS] Server: {} · Total {} ms",
                                ver,
                                total_started.elapsed().as_millis()
                            ));
                            let _ = evt_tx.send(DbEvent::TestResult {
                                ok: true,
                                message: steps.join("\n"),
                            });
                        }
                        Err(err) => {
                            steps.push(format!(
                                "[FAIL] Auth & Handshake ({}): {}",
                                profile.auth.mode.label(),
                                err
                            ));
                            let _ = evt_tx.send(DbEvent::TestResult {
                                ok: false,
                                message: steps.join("\n"),
                            });
                        }
                    }
                    ctx.request_repaint();
                }

                DbCommand::Connect { profile } => {
                    let conn_id = profile.id.clone();
                    sessions.remove(&conn_id);
                    let started = Instant::now();
                    let open_timeout_secs = if profile.auth.driver_mode == crate::models::DriverMode::Jdbc {
                        45
                    } else if profile.engine == EngineKind::Oracle {
                        30
                    } else {
                        20
                    };
                    match open_session_with_timeout(rt.handle(), &profile, open_timeout_secs) {
                        Ok(sess) => {
                            let latency_ms = started.elapsed().as_millis() as u64;
                            match introspect_session_with_timeout(rt.handle(), sess, 15) {
                                Ok((sess, Ok(schema))) => {
                                    let p_clone = sess.profile.clone();
                                    sessions.insert(conn_id, sess);
                                    let _ = evt_tx.send(DbEvent::Connected {
                                        profile: Box::new(p_clone),
                                        schema,
                                        latency_ms,
                                        warning: None,
                                    });
                                }
                                Ok((sess, Err(err))) => {
                                    // JDBC-style resilience: keep the valid live connection open even if
                                    // initial metadata discovery was restricted or partially failed!
                                    let p_clone = sess.profile.clone();
                                    let fallback = SchemaGraph {
                                        database_name: p_clone.database.clone(),
                                        server_version: p_clone.engine.label().to_string(),
                                        ..Default::default()
                                    };
                                    sessions.insert(conn_id, sess);
                                    let _ = evt_tx.send(DbEvent::Connected {
                                        profile: Box::new(p_clone),
                                        schema: fallback,
                                        latency_ms,
                                        warning: Some(format!(
                                            "Connected, but initial metadata discovery failed ({}). You can still run SQL or click Refresh.",
                                            err
                                        )),
                                    });
                                }
                                Err(timeout_err) => {
                                    // Re-open a fresh lightweight session without blocking on metadata so the
                                    // user stays connected (just like a JDBC driver!) and can run SQL immediately.
                                    if let Ok(fresh_sess) = open_session_with_timeout(rt.handle(), &profile, 10) {
                                        let p_clone = fresh_sess.profile.clone();
                                        let fallback = SchemaGraph {
                                            database_name: p_clone.database.clone(),
                                            server_version: p_clone.engine.label().to_string(),
                                            ..Default::default()
                                        };
                                        sessions.insert(conn_id, fresh_sess);
                                        let _ = evt_tx.send(DbEvent::Connected {
                                            profile: Box::new(p_clone),
                                            schema: fallback,
                                            latency_ms,
                                            warning: Some(format!(
                                                "{} Kept connection open — run SQL directly or click Refresh.",
                                                timeout_err
                                            )),
                                        });
                                    } else {
                                        let _ = evt_tx.send(DbEvent::ConnectionError {
                                            conn_id,
                                            message: timeout_err,
                                        });
                                    }
                                }
                            }
                        }
                        Err(err) => {
                            let _ = evt_tx.send(DbEvent::ConnectionError {
                                conn_id,
                                message: err,
                            });
                        }
                    }
                    ctx.request_repaint();
                }

                DbCommand::Disconnect { conn_id } => {
                    sessions.remove(&conn_id);
                    let _ = evt_tx.send(DbEvent::Disconnected { conn_id });
                    ctx.request_repaint();
                }

                DbCommand::SetReadOnly { conn_id, read_only } => {
                    if let Some(sess) = sessions.get_mut(&conn_id) {
                        sess.profile.read_only = read_only;
                    }
                }

                DbCommand::RefreshSchema { conn_id } => {
                    if let Some(sess) = sessions.get_mut(&conn_id) {
                        if let Ok(schema) = rt.block_on(introspect_session(sess)) {
                            let _ = evt_tx.send(DbEvent::SchemaRefreshed { conn_id, schema });
                            ctx.request_repaint();
                        }
                    }
                }

                DbCommand::LoadDatabaseObjects { conn_id, database } => {
                    let (tables, indexes, error) = match sessions.get_mut(&conn_id) {
                        None => (
                            Vec::new(),
                            Vec::new(),
                            Some("Connection is not active.".into()),
                        ),
                        Some(sess) => match &mut sess.backend {
                            ActiveBackend::Mongo(client) => match client.introspect_database(&database) {
                                Ok((t, i)) => (t, i, None),
                                Err(e) => (Vec::new(), Vec::new(), Some(e)),
                            },
                            ActiveBackend::MySql(conn) => match mysql::introspect_mysql(conn, &database) {
                                Ok(sg) => (sg.tables, sg.indexes, None),
                                Err(e) => (Vec::new(), Vec::new(), Some(e)),
                            },
                            ActiveBackend::Oracle(client) => {
                                match rt.block_on(client.list_schema_tables(&database)) {
                                    Ok(t) => (t, Vec::new(), None),
                                    Err(e) => (Vec::new(), Vec::new(), Some(e)),
                                }
                            }
                            ActiveBackend::Jdbc(client) => match client.list_schema_tables(&database) {
                                Ok(t) => (t, Vec::new(), None),
                                Err(e) => (Vec::new(), Vec::new(), Some(e)),
                            },
                            ActiveBackend::Extra(client) => match client.list_schema_tables(&database) {
                                Ok(t) => (t, Vec::new(), None),
                                Err(e) => (Vec::new(), Vec::new(), Some(e)),
                            },
                            _ => (Vec::new(), Vec::new(), None),
                        },
                    };
                    let _ = evt_tx.send(DbEvent::DatabaseObjectsLoaded {
                        conn_id,
                        database,
                        tables,
                        indexes,
                        error,
                    });
                    ctx.request_repaint();
                }

                DbCommand::LoadCatalogSchemas { conn_id, catalog } => {
                    let (schemas, error) = match sessions.get_mut(&conn_id) {
                        None => (Vec::new(), Some("Connection is not active.".into())),
                        Some(sess) => match &mut sess.backend {
                            ActiveBackend::Jdbc(client) => match client.list_catalog_schemas(&catalog) {
                                Ok(s) => (s, None),
                                Err(e) => (Vec::new(), Some(e)),
                            },
                            ActiveBackend::Extra(client) => match client.list_catalog_schemas(&catalog) {
                                Ok(s) => (s, None),
                                Err(e) => (Vec::new(), Some(e)),
                            },
                            _ => (Vec::new(), None),
                        },
                    };
                    let _ = evt_tx.send(DbEvent::CatalogSchemasLoaded {
                        conn_id,
                        catalog,
                        schemas,
                        error,
                    });
                    ctx.request_repaint();
                }

                DbCommand::LoadTableColumns {
                    conn_id,
                    schema,
                    table,
                } => {
                    let (columns, error) = match sessions.get_mut(&conn_id) {
                        None => (Vec::new(), Some("Connection is not active.".into())),
                        Some(sess) => match &mut sess.backend {
                            ActiveBackend::Oracle(client) => {
                                match rt.block_on(client.list_table_columns(&schema, &table)) {
                                    Ok((cols, _idxs)) => (cols, None),
                                    Err(e) => (Vec::new(), Some(e)),
                                }
                            }
                            ActiveBackend::Jdbc(client) => {
                                match client.list_table_columns(&schema, &table) {
                                    Ok((cols, _idxs)) => (cols, None),
                                    Err(e) => (Vec::new(), Some(e)),
                                }
                            }
                            ActiveBackend::Extra(client) => {
                                match client.list_table_columns(&schema, &table) {
                                    Ok(cols) => (cols, None),
                                    Err(e) => (Vec::new(), Some(e)),
                                }
                            }
                            _ => (Vec::new(), None),
                        },
                    };
                    let _ = evt_tx.send(DbEvent::TableColumnsLoaded {
                        conn_id,
                        schema,
                        table,
                        columns,
                        error,
                    });
                    ctx.request_repaint();
                }

                DbCommand::SwitchDatabase { conn_id, database } => {
                    let (schema_opt, err_opt) = match sessions.get_mut(&conn_id) {
                        None => (None, Some("Connection is not active.".into())),
                        Some(sess) => match &mut sess.backend {
                            ActiveBackend::Postgres(_) => {
                                let mut next_prof = sess.profile.clone();
                                next_prof.database = database.clone();
                                let host_ov = sess._tunnel.as_ref().map(|_| "127.0.0.1");
                                let port_ov = sess._tunnel.as_ref().map(|t| t.local_port);
                                match rt.block_on(postgres::connect_postgres(
                                    &next_prof,
                                    host_ov,
                                    port_ov,
                                )) {
                                    Ok(new_client) => {
                                        sess.backend = ActiveBackend::Postgres(new_client);
                                        match rt.block_on(introspect_session(sess)) {
                                            Ok(sg) => (Some(sg), None),
                                            Err(e) => (None, Some(e)),
                                        }
                                    }
                                    Err(e) => (None, Some(e)),
                                }
                            }
                            ActiveBackend::MsSql(client) => {
                                let use_sql = format!(
                                    "USE [{}];",
                                    database.replace(']', "]]")
                                );
                                match rt.block_on(async {
                                    let _ = client
                                        .simple_query(&use_sql)
                                        .await
                                        .map_err(|e| format!("USE [{}] failed: {}", database, e))?
                                        .into_results()
                                        .await
                                        .map_err(|e| format!("USE [{}] error: {}", database, e))?;
                                    mssql::introspect_mssql(client, &database).await
                                }) {
                                    Ok(sg) => (Some(sg), None),
                                    Err(e) => (None, Some(e)),
                                }
                            }
                            ActiveBackend::MySql(conn) => {
                                let use_sql = format!("USE `{}`;", database.replace('`', "``"));
                                use ::mysql::prelude::Queryable;
                                let _ = conn.query_drop(&use_sql);
                                match mysql::introspect_mysql(conn, &database) {
                                    Ok(sg) => (Some(sg), None),
                                    Err(e) => (None, Some(e)),
                                }
                            }
                            _ => (None, Some("Switching databases is not supported on this engine.".into())),
                        },
                    };
                    let _ = evt_tx.send(DbEvent::DatabaseSwitched {
                        conn_id,
                        database,
                        schema: schema_opt,
                        error: err_opt,
                    });
                    ctx.request_repaint();
                }

                DbCommand::LoadTableStats {
                    conn_id,
                    schema,
                    table,
                } => {
                    if let Some(sess) = sessions.get_mut(&conn_id) {
                        let (row_count, size_bytes) =
                            rt.block_on(fetch_single_table_stats(sess, &schema, &table));
                        let _ = evt_tx.send(DbEvent::TableStatsLoaded {
                            conn_id,
                            schema,
                            table,
                            row_count,
                            size_bytes,
                        });
                        ctx.request_repaint();
                    }
                }

                DbCommand::ExecuteQuery {
                    conn_id,
                    tab_id,
                    sql,
                    allow_mutations,
                    timeout_secs,
                } => {
                    let result = match sessions.get_mut(&conn_id) {
                        None => Err(
                            "This tab's database connection is disconnected. Click Connect in the left panel."
                                .into(),
                        ),
                        Some(sess) => {
                            if !allow_mutations && sess.profile.read_only && is_mutating_sql(&sql) {
                                Err("Blocked by Read-Only Guard: this connection is set to Read-Only mode. Disable Read-Only in the top bar to run write/DDL statements.".into())
                            } else {
                                let effective_timeout = timeout_secs
                                    .unwrap_or(sess.profile.query_timeout_secs);
                                let (cancel_flag, cancel_notify) =
                                    worker_cancel_hub.register(tab_id);
                                let pg_cancel = if let ActiveBackend::Postgres(c) = &sess.backend {
                                    Some((c.cancel_token(), sess.profile.clone()))
                                } else {
                                    None
                                };
                                let fire_pg_cancel = |pair: Option<(tokio_postgres::CancelToken, ConnectionProfile)>| {
                                    if let Some((tok, prof)) = pair {
                                        tokio::spawn(async move {
                                            if prof.ssl_mode != crate::models::SslMode::Disable {
                                                if let Ok(connector) = auth::build_tls_connector(&prof) {
                                                    let tls = postgres_native_tls::MakeTlsConnector::new(connector);
                                                    if tok.cancel_query(tls).await.is_ok() {
                                                        return;
                                                    }
                                                }
                                            }
                                            let _ = tok.cancel_query(tokio_postgres::NoTls).await;
                                        });
                                    }
                                };
                                let mut was_aborted = false;
                                let res = rt.block_on(async {
                                    let exec_fut = run_script_or_query_on_session_cancellable(
                                        sess,
                                        &sql,
                                        &cancel_flag,
                                    );
                                    if effective_timeout > 0 {
                                        tokio::select! {
                                            r = exec_fut => r,
                                            _ = cancel_notify.notified() => {
                                                was_aborted = true;
                                                fire_pg_cancel(pg_cancel);
                                                Err("Query cancelled by user.".into())
                                            }
                                            _ = tokio::time::sleep(Duration::from_secs(effective_timeout)) => {
                                                was_aborted = true;
                                                cancel_flag.store(true, Ordering::SeqCst);
                                                fire_pg_cancel(pg_cancel);
                                                Err(format!(
                                                    "Query timed out after {}s (adjust timeout in Connection Settings or Toolbar).",
                                                    effective_timeout
                                                ))
                                            }
                                        }
                                    } else {
                                        tokio::select! {
                                            r = exec_fut => r,
                                            _ = cancel_notify.notified() => {
                                                was_aborted = true;
                                                fire_pg_cancel(pg_cancel);
                                                Err("Query cancelled by user.".into())
                                            }
                                        }
                                    }
                                });
                                if was_aborted {
                                    if let ActiveBackend::Oracle(ora) = &sess.backend {
                                        rt.block_on(ora.recover_cancelled());
                                    }
                                }
                                worker_cancel_hub.clear(tab_id);
                                if res.is_ok() && is_ddl_sql(&sql) {
                                    if let Ok(schema) = rt.block_on(introspect_session(sess)) {
                                        let _ = evt_tx.send(DbEvent::SchemaRefreshed {
                                            conn_id: conn_id.clone(),
                                            schema,
                                        });
                                    }
                                }
                                res
                            }
                        }
                    };
                    let _ = evt_tx.send(DbEvent::QueryFinished {
                        conn_id,
                        tab_id,
                        result,
                    });
                    ctx.request_repaint();
                }

                DbCommand::ExplainQuery {
                    conn_id,
                    tab_id,
                    sql,
                } => {
                    let result = match sessions.get_mut(&conn_id) {
                        None => Err("Database connection is not active.".into()),
                        Some(sess) => rt.block_on(run_explain_on_session(sess, &sql)),
                    };
                    let _ = evt_tx.send(DbEvent::ExplainFinished { tab_id, result });
                    ctx.request_repaint();
                }

                DbCommand::CommitSqlBatch {
                    conn_id,
                    tab_id,
                    statements,
                    refresh_sql,
                } => {
                    let count = statements.len();
                    let mut error = None;
                    match sessions.get_mut(&conn_id) {
                        None => error = Some("Database connection is not active.".into()),
                        Some(sess) => {
                            if sess.profile.read_only {
                                error = Some("Blocked by Read-Only Guard.".into());
                            } else {
                                for stmt in &statements {
                                    if let Err(e) = rt.block_on(run_query_on_session(sess, stmt)) {
                                        error = Some(format!("Failed on `{}`: {}", stmt, e));
                                        break;
                                    }
                                }
                                if error.is_none() {
                                    if let Some(ref_sql) = refresh_sql {
                                        let res = rt.block_on(run_query_on_session(sess, &ref_sql));
                                        let _ = evt_tx.send(DbEvent::QueryFinished {
                                            conn_id: conn_id.clone(),
                                            tab_id,
                                            result: res,
                                        });
                                    }
                                    if let Ok(schema) = rt.block_on(introspect_session(sess)) {
                                        let _ = evt_tx.send(DbEvent::SchemaRefreshed {
                                            conn_id: conn_id.clone(),
                                            schema,
                                        });
                                    }
                                }
                            }
                        }
                    }
                    let _ = evt_tx.send(DbEvent::CommitFinished {
                        tab_id,
                        count,
                        error,
                    });
                    ctx.request_repaint();
                }

                DbCommand::TransferData { spec } => {
                    let target_id = spec.target_conn_id.clone();
                    let target_db_hint = spec.target_schema.trim().to_string();
                    let report = rt.block_on(execute_data_transfer(&mut sessions, &spec));
                    if let Some(target_sess) = sessions.get_mut(&target_id) {
                        if let Ok(schema) = rt.block_on(introspect_session(target_sess)) {
                            let _ = evt_tx.send(DbEvent::SchemaRefreshed {
                                conn_id: target_id.clone(),
                                schema,
                            });
                        }
                        if !target_db_hint.is_empty() {
                            let loaded_opt = match &mut target_sess.backend {
                                ActiveBackend::Mongo(client) => {
                                    client.introspect_database(&target_db_hint).ok()
                                }
                                ActiveBackend::MySql(conn) => mysql::introspect_mysql(
                                    conn,
                                    &target_db_hint,
                                )
                                .ok()
                                .map(|sg| (sg.tables, sg.indexes)),
                                ActiveBackend::Oracle(client) => rt
                                    .block_on(client.list_schema_tables(&target_db_hint))
                                    .ok()
                                    .map(|t| (t, Vec::new())),
                                ActiveBackend::Jdbc(client) => client
                                    .list_schema_tables(&target_db_hint)
                                    .ok()
                                    .map(|t| (t, Vec::new())),
                                ActiveBackend::Extra(client) => client
                                    .list_schema_tables(&target_db_hint)
                                    .ok()
                                    .map(|t| (t, Vec::new())),
                                _ => None,
                            };
                            if let Some((tables, indexes)) = loaded_opt {
                                let _ = evt_tx.send(DbEvent::DatabaseObjectsLoaded {
                                    conn_id: target_id.clone(),
                                    database: target_db_hint,
                                    tables,
                                    indexes,
                                    error: None,
                                });
                            }
                        }
                    }
                    let _ = evt_tx.send(DbEvent::TransferFinished { report });
                    ctx.request_repaint();
                }

                DbCommand::ImportFile { spec } => {
                    let target_id = spec.target_conn_id.clone();
                    let report = rt.block_on(execute_file_import(&mut sessions, &spec));
                    if let Some(target_sess) = sessions.get_mut(&target_id) {
                        if let Ok(schema) = rt.block_on(introspect_session(target_sess)) {
                            let _ = evt_tx.send(DbEvent::SchemaRefreshed {
                                conn_id: target_id.clone(),
                                schema,
                            });
                        }
                    }
                    let _ = evt_tx.send(DbEvent::TransferFinished { report });
                    ctx.request_repaint();
                }

                DbCommand::TableMaintenance {
                    conn_id,
                    schema,
                    table,
                    op,
                } => {
                    let res = match sessions.get_mut(&conn_id) {
                        None => Err("Database connection is not active.".into()),
                        Some(sess) => rt.block_on(execute_table_maintenance(sess, &schema, &table, op)),
                    };
                    if res.is_ok() {
                        if let Some(sess) = sessions.get_mut(&conn_id) {
                            if let Ok(new_schema) = rt.block_on(introspect_session(sess)) {
                                let _ = evt_tx.send(DbEvent::SchemaRefreshed {
                                    conn_id: conn_id.clone(),
                                    schema: new_schema,
                                });
                            }
                        }
                    }
                    let (ok, message) = match res {
                        Ok(m) => (true, m),
                        Err(e) => (false, e),
                    };
                    let _ = evt_tx.send(DbEvent::MaintenanceFinished { ok, message });
                    ctx.request_repaint();
                }

                DbCommand::ListUsers { conn_id } => {
                    let result = match sessions.get_mut(&conn_id) {
                        None => Err("Database connection is not active.".into()),
                        Some(sess) => rt.block_on(list_users_on_session(sess)),
                    };
                    let _ = evt_tx.send(DbEvent::UsersLoaded { conn_id, result });
                    ctx.request_repaint();
                }

                DbCommand::ManageUser { conn_id, op } => {
                    let res = match sessions.get_mut(&conn_id) {
                        None => Err("Database connection is not active.".into()),
                        Some(sess) => rt.block_on(manage_user_on_session(sess, &op)),
                    };
                    let (ok, message) = match res {
                        Ok(m) => (true, m),
                        Err(e) => (false, e),
                    };
                    let _ = evt_tx.send(DbEvent::UserManaged { ok, message });
                    if ok {
                        if let Some(sess) = sessions.get_mut(&conn_id) {
                            let refreshed = rt.block_on(list_users_on_session(sess));
                            let _ = evt_tx.send(DbEvent::UsersLoaded {
                                conn_id,
                                result: refreshed,
                            });
                        }
                    }
                    ctx.request_repaint();
                }

                DbCommand::CompareData {
                    source_conn_id,
                    source_schema,
                    source_table,
                    target_conn_id,
                    target_schema,
                    target_table,
                    key_col_hint,
                    row_limit,
                } => {
                    let result = rt.block_on(execute_data_diff(
                        &mut sessions,
                        &source_conn_id,
                        &source_schema,
                        &source_table,
                        &target_conn_id,
                        &target_schema,
                        &target_table,
                        key_col_hint.as_deref(),
                        row_limit,
                    ));
                    let _ = evt_tx.send(DbEvent::DataDiffFinished { result });
                    ctx.request_repaint();
                }

                DbCommand::ApplyDesigner { draft } => {
                    let cid = draft.conn_id.clone();
                    let res = match sessions.get_mut(&cid) {
                        None => Err("Database connection is not active.".into()),
                        Some(sess) => rt.block_on(execute_designer_draft(sess, &draft)),
                    };
                    if res.is_ok() {
                        if let Some(sess) = sessions.get_mut(&cid) {
                            if let Ok(schema) = rt.block_on(introspect_session(sess)) {
                                let _ = evt_tx.send(DbEvent::SchemaRefreshed {
                                    conn_id: cid.clone(),
                                    schema,
                                });
                            }
                        }
                    }
                    let (ok, message) = match res {
                        Ok(m) => (true, m),
                        Err(e) => (false, e),
                    };
                    let _ = evt_tx.send(DbEvent::DesignerApplied { ok, message });
                    ctx.request_repaint();
                }

                DbCommand::LoadServerMonitor { conn_id } => {
                    let result = match sessions.get_mut(&conn_id) {
                        None => Err("Database connection is not active.".into()),
                        Some(sess) => rt.block_on(load_server_monitor(sess)),
                    };
                    let _ = evt_tx.send(DbEvent::ServerMonitorLoaded { conn_id, result });
                    ctx.request_repaint();
                }

                DbCommand::KillSession { conn_id, pid } => {
                    let res = match sessions.get_mut(&conn_id) {
                        None => Err("Database connection is not active.".into()),
                        Some(sess) => rt.block_on(kill_session_on_backend(sess, &pid)),
                    };
                    let (ok, message) = match res {
                        Ok(m) => (true, m),
                        Err(e) => (false, e),
                    };
                    let _ = evt_tx.send(DbEvent::SessionKilled { ok, message });
                    if let Some(sess) = sessions.get_mut(&conn_id) {
                        let snap = rt.block_on(load_server_monitor(sess));
                        let _ = evt_tx.send(DbEvent::ServerMonitorLoaded {
                            conn_id,
                            result: snap,
                        });
                    }
                    ctx.request_repaint();
                }

                DbCommand::RunBackup { spec } => {
                    let report = rt.block_on(execute_backup(&mut sessions, &spec));
                    let _ = evt_tx.send(DbEvent::BackupFinished { report });
                    ctx.request_repaint();
                }

                DbCommand::RunRestore { spec } => {
                    let cid = spec.target_conn_id.clone();
                    let report = rt.block_on(execute_restore(&mut sessions, &spec));
                    if let Some(sess) = sessions.get_mut(&cid) {
                        if let Ok(schema) = rt.block_on(introspect_session(sess)) {
                            let _ = evt_tx.send(DbEvent::SchemaRefreshed {
                                conn_id: cid,
                                schema,
                            });
                        }
                    }
                    let _ = evt_tx.send(DbEvent::RestoreFinished { report });
                    ctx.request_repaint();
                }

                DbCommand::GenerateMockData { spec } => {
                    let cid = spec.conn_id.clone();
                    let report = rt.block_on(execute_mock_data(&mut sessions, &spec));
                    if report.error.is_none() {
                        if let Some(sess) = sessions.get_mut(&cid) {
                            if let Ok(schema) = rt.block_on(introspect_session(sess)) {
                                let _ = evt_tx.send(DbEvent::SchemaRefreshed {
                                    conn_id: cid,
                                    schema,
                                });
                            }
                        }
                    }
                    let _ = evt_tx.send(DbEvent::MockDataFinished { report });
                    ctx.request_repaint();
                }

                DbCommand::StartBrowserOAuth { profile } => {
                    let evt_tx_clone = evt_tx.clone();
                    let ctx_clone = ctx.clone();
                    thread::spawn(move || {
                        let result = auth::run_interactive_browser_oauth(&profile);
                        let _ = evt_tx_clone.send(DbEvent::OAuthTokenReady { result });
                        ctx_clone.request_repaint();
                    });
                }

                DbCommand::LoadServerVariables { conn_id } => {
                    let result = match sessions.get_mut(&conn_id) {
                        None => Err("Database connection is not active.".into()),
                        Some(sess) => rt.block_on(load_server_variables(sess)),
                    };
                    let _ = evt_tx.send(DbEvent::ServerVariablesLoaded { conn_id, result });
                    ctx.request_repaint();
                }

                DbCommand::CreateDatabase { conn_id, db_name } => {
                    let res = match sessions.get_mut(&conn_id) {
                        None => Err("Database connection is not active.".into()),
                        Some(sess) => rt.block_on(create_database_on_session(sess, &db_name)),
                    };
                    if res.is_ok() {
                        if let Some(sess) = sessions.get_mut(&conn_id) {
                            if let Ok(schema) = rt.block_on(introspect_session(sess)) {
                                let _ = evt_tx.send(DbEvent::SchemaRefreshed {
                                    conn_id: conn_id.clone(),
                                    schema,
                                });
                            }
                        }
                    }
                    let (ok, message) = match res {
                        Ok(m) => (true, m),
                        Err(e) => (false, e),
                    };
                    let _ = evt_tx.send(DbEvent::DatabaseManaged {
                        conn_id,
                        ok,
                        message,
                    });
                    ctx.request_repaint();
                }

                DbCommand::DropDatabase { conn_id, db_name } => {
                    let res = match sessions.get_mut(&conn_id) {
                        None => Err("Database connection is not active.".into()),
                        Some(sess) => rt.block_on(drop_database_on_session(sess, &db_name)),
                    };
                    if res.is_ok() {
                        if let Some(sess) = sessions.get_mut(&conn_id) {
                            if let Ok(schema) = rt.block_on(introspect_session(sess)) {
                                let _ = evt_tx.send(DbEvent::SchemaRefreshed {
                                    conn_id: conn_id.clone(),
                                    schema,
                                });
                            }
                        }
                    }
                    let (ok, message) = match res {
                        Ok(m) => (true, m),
                        Err(e) => (false, e),
                    };
                    let _ = evt_tx.send(DbEvent::DatabaseManaged {
                        conn_id,
                        ok,
                        message,
                    });
                    ctx.request_repaint();
                }

                DbCommand::PasteJsonDocuments {
                    conn_id,
                    schema,
                    table,
                    json_payload,
                    tab_id,
                    refresh_sql,
                } => {
                    let res = match sessions.get_mut(&conn_id) {
                        None => Err("Database connection is not active.".into()),
                        Some(sess) => rt.block_on(paste_json_documents_on_session(
                            sess,
                            &schema,
                            &table,
                            &json_payload,
                        )),
                    };
                    let (ok, message) = match res {
                        Ok(m) => (true, m),
                        Err(e) => (false, e),
                    };
                    let _ = evt_tx.send(DbEvent::MaintenanceFinished { ok, message });
                    if ok {
                        if let (Some(tid), Some(rsql)) = (tab_id, refresh_sql) {
                            if let Some(sess) = sessions.get_mut(&conn_id) {
                                let qres = rt.block_on(run_query_on_session(sess, &rsql));
                                let _ = evt_tx.send(DbEvent::QueryFinished {
                                    conn_id,
                                    tab_id: tid,
                                    result: qres,
                                });
                            }
                        }
                    }
                    ctx.request_repaint();
                }

                DbCommand::DownloadJdbcDriver { driver_id } => {
                    let evt_tx_c = evt_tx.clone();
                    let ctx_c = ctx.clone();
                    thread::spawn(move || {
                        let res = match jdbc::KNOWN_JDBC_DRIVERS.iter().find(|d| d.id == driver_id) {
                            Some(spec) => jdbc::download_jdbc_driver(spec)
                                .map(|path| (path.to_string_lossy().to_string(), spec.driver_class.to_string())),
                            None => Err(format!("Unknown JDBC driver id: {}", driver_id)),
                        };
                        let _ = evt_tx_c.send(DbEvent::JdbcDriverDownloaded { result: res });
                        ctx_c.request_repaint();
                    });
                }
            }
        }
    });

    (cmd_tx, evt_rx, cancel_hub)
}

/// Executes either a single query or a multi-statement SQL script sequentially.
#[allow(dead_code)]
async fn run_script_or_query_on_session(
    sess: &mut LiveSession,
    sql: &str,
) -> Result<QueryResult, String> {
    let never = AtomicBool::new(false);
    run_script_or_query_on_session_cancellable(sess, sql, &never).await
}

/// Executes either a single query or a multi-statement SQL script sequentially,
/// checking the cooperative `cancel_flag` between statements.
async fn run_script_or_query_on_session_cancellable(
    sess: &mut LiveSession,
    sql: &str,
    cancel_flag: &AtomicBool,
) -> Result<QueryResult, String> {
    if cancel_flag.load(Ordering::SeqCst) {
        return Err("Query cancelled by user.".into());
    }
    let is_sql_engine = !matches!(
        &sess.backend,
        ActiveBackend::Mongo(_) | ActiveBackend::Redis(_) | ActiveBackend::Elasticsearch(_)
    );
    if is_sql_engine {
        let stmts = backup::split_sql_statements(sql);
        if stmts.len() > 1 {
            let started = Instant::now();
            let total = stmts.len();
            let mut last_res: Option<QueryResult> = None;
            let mut summary_rows: Vec<Vec<CellValue>> = Vec::new();
            for (idx, stmt) in stmts.iter().enumerate() {
                if cancel_flag.load(Ordering::SeqCst) {
                    return Err(format!(
                        "Query cancelled by user after {}/{} statements.",
                        idx, total
                    ));
                }
                match run_query_on_session(sess, stmt).await {
                    Ok(r) => {
                        summary_rows.push(vec![
                            CellValue::Int((idx + 1) as i64),
                            CellValue::Text(stmt.chars().take(72).collect()),
                            CellValue::Text(format!("OK ({} rows)", r.rows.len())),
                            CellValue::Int(r.elapsed_ms as i64),
                        ]);
                        last_res = Some(r);
                    }
                    Err(e) => {
                        return Err(format!(
                            "Statement {}/{} failed (`{}`): {}",
                            idx + 1,
                            total,
                            stmt.chars().take(60).collect::<String>(),
                            e
                        ));
                    }
                }
            }
            let elapsed_ms = started.elapsed().as_millis() as u64;
            if let Some(mut res) = last_res {
                if !res.columns.is_empty() {
                    res.elapsed_ms = elapsed_ms;
                    res.message = format!(
                        "Executed {} statements ({} rows in final result) · {} ms",
                        total,
                        res.rows.len(),
                        elapsed_ms
                    );
                    return Ok(res);
                }
            }
            return Ok(QueryResult {
                columns: vec![
                    "Stmt #".into(),
                    "SQL".into(),
                    "Status".into(),
                    "Time (ms)".into(),
                ],
                rows: summary_rows,
                elapsed_ms,
                message: format!("Executed {} statements successfully · {} ms", total, elapsed_ms),
                source_schema: None,
                source_table: None,
                sql: sql.to_string(),
            });
        }
    }
    run_query_on_session(sess, sql).await
}

#[allow(clippy::too_many_arguments)]
async fn execute_data_diff(
    sessions: &mut HashMap<String, LiveSession>,
    source_conn_id: &str,
    source_schema: &str,
    source_table: &str,
    target_conn_id: &str,
    target_schema: &str,
    target_table: &str,
    key_col_hint: Option<&str>,
    row_limit: usize,
) -> Result<DataDiffReport, String> {
    let started = Instant::now();
    let lim = row_limit.clamp(10, 5000);

    let (src_res, _src_eng) = {
        let src = sessions
            .get_mut(source_conn_id)
            .ok_or_else(|| "Source connection is not active.".to_string())?;
        let eng = src.profile.engine;
        let q = transfer::qualify_table(eng, source_schema, source_table);
        let sql = transfer::build_limited_select_sql(eng, &q, "*", "", lim);
        (run_query_on_session(src, &sql).await?, eng)
    };

    let (dst_res, dst_eng) = {
        let dst = sessions
            .get_mut(target_conn_id)
            .ok_or_else(|| "Target connection is not active.".to_string())?;
        let eng = dst.profile.engine;
        let q = transfer::qualify_table(eng, target_schema, target_table);
        let sql = transfer::build_limited_select_sql(eng, &q, "*", "", lim);
        (run_query_on_session(dst, &sql).await?, eng)
    };

    let elapsed_ms = started.elapsed().as_millis() as u64;
    Ok(diff::compare_table_data(
        target_table,
        target_schema,
        dst_eng,
        key_col_hint,
        &src_res,
        &dst_res,
        elapsed_ms,
    ))
}

async fn execute_designer_draft(
    sess: &mut LiveSession,
    draft: &TableDesignerDraft,
) -> Result<String, String> {
    if sess.profile.read_only {
        return Err("Blocked by Read-Only Guard: disable Read-Only mode first.".into());
    }
    let stmts = designer::build_designer_statements(draft);
    if stmts.is_empty() {
        return Err("No DDL changes to apply.".into());
    }

    if let ActiveBackend::Mongo(client) = &mut sess.backend {
        let db = client.resolve_db(&draft.schema, &sess.profile.database);
        let tbl = draft.table_name.trim();
        if draft.mode == crate::models::DesignerMode::CreateMongoCollection {
            let _ = client.run_command(&db, serde_json::json!({ "create": tbl }))?;
        }
        for ix in &draft.indexes {
            if ix.drop_marked && ix.existing {
                let _ = client.run_command(
                    &db,
                    serde_json::json!({ "dropIndexes": tbl, "index": ix.name }),
                )?;
            } else if !ix.existing && !ix.drop_marked && !ix.columns.trim().is_empty() {
                let mut key_doc = serde_json::Map::new();
                for c in ix.columns.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()) {
                    key_doc.insert(c.to_string(), serde_json::Value::Number(1.into()));
                }
                if !key_doc.is_empty() {
                    let ix_name = if ix.name.trim().is_empty() {
                        format!("idx_{}", ix.columns.replace(',', "_").replace(' ', ""))
                    } else {
                        ix.name.trim().to_string()
                    };
                    let mut idx_obj = serde_json::Map::new();
                    idx_obj.insert("key".into(), serde_json::Value::Object(key_doc));
                    idx_obj.insert("name".into(), serde_json::Value::String(ix_name));
                    if ix.is_unique {
                        idx_obj.insert("unique".into(), serde_json::Value::Bool(true));
                    }
                    let _ = client.run_command(
                        &db,
                        serde_json::json!({
                            "createIndexes": tbl,
                            "indexes": [serde_json::Value::Object(idx_obj)]
                        }),
                    )?;
                }
            }
        }
        return Ok(format!(
            "Applied {} MongoDB collection/index change(s) on `{}`.",
            stmts.len(),
            tbl
        ));
    }

    for stmt in &stmts {
        run_query_on_session(sess, stmt).await?;
    }
    Ok(format!(
        "Applied {} DDL statement(s) on `{}`.",
        stmts.len(),
        draft.table_name
    ))
}

async fn load_server_monitor(sess: &mut LiveSession) -> Result<ServerMonitorSnapshot, String> {
    let eng = sess.profile.engine;
    let captured_at = chrono::Local::now().format("%H:%M:%S").to_string();
    let mut snap = ServerMonitorSnapshot {
        engine_label: format!("{} — {}", eng.label(), sess.profile.name),
        captured_at,
        metrics: Vec::new(),
        sessions: Vec::new(),
        table_sizes: Vec::new(),
        note: None,
    };

    if let ActiveBackend::Sqlite(conn) = &mut sess.backend {
        let page_count: i64 = conn
            .query_row("PRAGMA page_count;", [], |r| r.get(0))
            .unwrap_or(0);
        let page_size: i64 = conn
            .query_row("PRAGMA page_size;", [], |r| r.get(0))
            .unwrap_or(4096);
        let journal: String = conn
            .query_row("PRAGMA journal_mode;", [], |r| r.get(0))
            .unwrap_or_else(|_| "delete".into());
        let db_bytes = page_count.saturating_mul(page_size);

        let schema = sqlite::introspect_sqlite(conn, &sess.profile.database)?;
        let mut total_rows = 0i64;
        for t in schema.tables.iter().filter(|t| !t.is_view) {
            let cnt = t.row_count_estimate.unwrap_or(0);
            total_rows += cnt;
            snap.table_sizes.push(TableSizeInfo {
                name: t.name.clone(),
                rows_est: cnt,
                size_bytes: cnt * 128,
                size_pretty: format!("~{}", monitor::format_bytes_pretty(cnt * 128)),
            });
        }
        snap.metrics = vec![
            ServerMetric {
                label: "Engine".into(),
                value: "SQLite (Embedded)".into(),
                accent: false,
            },
            ServerMetric {
                label: "Database File Size".into(),
                value: monitor::format_bytes_pretty(db_bytes),
                accent: true,
            },
            ServerMetric {
                label: "Journal Mode".into(),
                value: journal.to_uppercase(),
                accent: false,
            },
            ServerMetric {
                label: "Total Rows".into(),
                value: total_rows.to_string(),
                accent: false,
            },
        ];
        snap.sessions.push(ActiveSessionInfo {
            pid: "local".into(),
            user: "embedded".into(),
            database: sess.profile.summary_endpoint(),
            state: "active".into(),
            duration_sec: "0s".into(),
            wait_or_client: "in-process".into(),
            query: "Embedded SQLite connection (single-process)".into(),
            can_kill: false,
        });
        return Ok(snap);
    }

    if let ActiveBackend::Mongo(client) = &mut sess.backend {
        let db = client.resolve_db("", &sess.profile.database);
        if let Ok(stats) = client.run_command(&db, serde_json::json!({ "dbStats": 1 })) {
            let colls = stats
                .get("collections")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let objs = stats.get("objects").and_then(|v| v.as_i64()).unwrap_or(0);
            let data_sz = stats
                .get("dataSize")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0) as i64;
            let idx_sz = stats
                .get("indexSize")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0) as i64;
            snap.metrics = vec![
                ServerMetric {
                    label: "Collections".into(),
                    value: colls.to_string(),
                    accent: false,
                },
                ServerMetric {
                    label: "Documents".into(),
                    value: objs.to_string(),
                    accent: true,
                },
                ServerMetric {
                    label: "Data Size".into(),
                    value: monitor::format_bytes_pretty(data_sz),
                    accent: false,
                },
                ServerMetric {
                    label: "Index Size".into(),
                    value: monitor::format_bytes_pretty(idx_sz),
                    accent: false,
                },
            ];
        }
        if let Ok(cur) = client.run_command("admin", serde_json::json!({ "currentOp": 1 })) {
            if let Some(arr) = cur.get("inprog").and_then(|v| v.as_array()) {
                for op in arr.iter().take(50) {
                    let pid = op
                        .get("opid")
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| "?".into());
                    let active = op.get("active").and_then(|v| v.as_bool()).unwrap_or(false);
                    let secs = op
                        .get("secs_running")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0);
                    let ns = op
                        .get("ns")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let client_addr = op
                        .get("client")
                        .and_then(|v| v.as_str())
                        .unwrap_or("internal")
                        .to_string();
                    let cmd_str = op
                        .get("command")
                        .map(|v| v.to_string())
                        .unwrap_or_default();
                    snap.sessions.push(ActiveSessionInfo {
                        pid,
                        user: "mongo".into(),
                        database: ns,
                        state: if active { "active".into() } else { "idle".into() },
                        duration_sec: format!("{}s", secs),
                        wait_or_client: client_addr,
                        query: cmd_str,
                        can_kill: active,
                    });
                }
            }
        }
        if let Ok(schema) = client.introspect() {
            for t in schema.tables {
                let cnt = t.row_count_estimate.unwrap_or(0);
                snap.table_sizes.push(TableSizeInfo {
                    name: t.name,
                    rows_est: cnt,
                    size_bytes: cnt * 256,
                    size_pretty: format!("~{}", monitor::format_bytes_pretty(cnt * 256)),
                });
            }
        }
        return Ok(snap);
    }

    // Relational SQL servers (PostgreSQL, MySQL/MariaDB, SQL Server)
    if let Some(sess_sql) = monitor::active_sessions_sql(eng) {
        match run_query_on_session(sess, sess_sql).await {
            Ok(res) => snap.sessions = monitor::parse_sessions_result(eng, &res),
            Err(e) => snap.note = Some(format!("Session query note: {}", e)),
        }
    }
    if let Some(sz_sql) = monitor::table_sizes_sql(eng, &sess.profile.database) {
        if let Ok(res) = run_query_on_session(sess, &sz_sql).await {
            snap.table_sizes = monitor::parse_table_sizes_result(&res);
        }
    }

    let total_conns = snap.sessions.len();
    let active_queries = snap
        .sessions
        .iter()
        .filter(|s| {
            let st = s.state.to_lowercase();
            st.contains("active") || st.contains("running") || st.contains("query")
        })
        .count();
    let total_bytes: i64 = snap.table_sizes.iter().map(|t| t.size_bytes).sum();
    let total_rows: i64 = snap.table_sizes.iter().map(|t| t.rows_est).sum();

    snap.metrics = vec![
        ServerMetric {
            label: "Active Sessions".into(),
            value: total_conns.to_string(),
            accent: false,
        },
        ServerMetric {
            label: "Running Queries".into(),
            value: active_queries.to_string(),
            accent: true,
        },
        ServerMetric {
            label: "Tracked Tables Size".into(),
            value: monitor::format_bytes_pretty(total_bytes),
            accent: false,
        },
        ServerMetric {
            label: "Est. Total Rows".into(),
            value: total_rows.to_string(),
            accent: false,
        },
    ];
    Ok(snap)
}

async fn kill_session_on_backend(sess: &mut LiveSession, pid: &str) -> Result<String, String> {
    if sess.profile.read_only {
        return Err("Blocked by Read-Only Guard: disable Read-Only mode to kill sessions.".into());
    }
    if let ActiveBackend::Mongo(client) = &mut sess.backend {
        let opid: i64 = pid
            .trim()
            .parse()
            .map_err(|_| format!("Invalid MongoDB opid '{}'", pid))?;
        let _ = client.run_command("admin", serde_json::json!({ "killOp": 1, "op": opid }))?;
        return Ok(format!("Sent killOp for MongoDB opid {}.", opid));
    }
    let sql = monitor::build_kill_session_sql(sess.profile.engine, pid)?;
    let _ = run_query_on_session(sess, &sql).await?;
    Ok(format!("Terminated session {}.", pid))
}

async fn execute_backup(
    sessions: &mut HashMap<String, LiveSession>,
    spec: &BackupSpec,
) -> BackupReport {
    let started = Instant::now();
    let mut report = BackupReport {
        output_path: spec.output_path.clone(),
        ..Default::default()
    };

    let Some(sess) = sessions.get_mut(&spec.source_conn_id) else {
        report.errors.push("Source connection is not active.".into());
        return report;
    };
    let eng = sess.profile.engine;
    let schema = match introspect_session(sess).await {
        Ok(s) => s,
        Err(e) => {
            report.errors.push(format!("Schema introspection failed: {}", e));
            return report;
        }
    };

    let tables_to_dump: Vec<(String, String)> = if spec.tables.is_empty() {
        schema
            .tables
            .iter()
            .filter(|t| !t.is_view)
            .map(|t| (t.schema.clone(), t.name.clone()))
            .collect()
    } else {
        spec.tables.clone()
    };

    if spec.format == BackupFormat::JsonArchive {
        let mut archive = serde_json::Map::new();
        for (s_schema, s_table) in &tables_to_dump {
            let q = transfer::qualify_table(eng, s_schema, s_table);
            match run_query_on_session(sess, &format!("SELECT * FROM {};", q)).await {
                Ok(res) => {
                    let mut arr = Vec::with_capacity(res.rows.len());
                    for row in &res.rows {
                        let mut obj = serde_json::Map::new();
                        for (ci, col) in res.columns.iter().enumerate() {
                            let val = row.get(ci).unwrap_or(&CellValue::Null);
                            let jv = match val {
                                CellValue::Null => serde_json::Value::Null,
                                CellValue::Bool(b) => serde_json::Value::Bool(*b),
                                CellValue::Int(i) => serde_json::Value::Number((*i).into()),
                                CellValue::Float(f) => serde_json::Number::from_f64(*f)
                                    .map(serde_json::Value::Number)
                                    .unwrap_or(serde_json::Value::Null),
                                CellValue::Text(s) => {
                        let t = s.trim();
                        if (t.starts_with('{') && t.ends_with('}'))
                            || (t.starts_with('[') && t.ends_with(']'))
                        {
                            serde_json::from_str::<serde_json::Value>(t)
                                .unwrap_or_else(|_| serde_json::Value::String(s.clone()))
                        } else {
                            serde_json::Value::String(s.clone())
                        }
                    }
                                CellValue::Bytes(b) => {
                                    serde_json::Value::String(format!("<{} bytes>", b.len()))
                                }
                            };
                            obj.insert(col.clone(), jv);
                        }
                        arr.push(serde_json::Value::Object(obj));
                    }
                    report.rows_dumped += res.rows.len();
                    report.tables_dumped += 1;
                    archive.insert(s_table.clone(), serde_json::Value::Array(arr));
                }
                Err(e) => report.errors.push(format!("Dump `{}` failed: {}", s_table, e)),
            }
        }
        match serde_json::to_string_pretty(&serde_json::Value::Object(archive)) {
            Ok(json) => {
                report.bytes_written = json.len();
                if let Err(e) = std::fs::write(&spec.output_path, json) {
                    report.errors.push(format!("Write failed: {}", e));
                }
            }
            Err(e) => report.errors.push(format!("JSON serialize failed: {}", e)),
        }
        report.elapsed_ms = started.elapsed().as_millis() as u64;
        return report;
    }

    // SQL Script Dump (.sql)
    let mut dump = String::new();
    dump.push_str(&format!(
        "-- DataAnvil SQL Backup\n-- Source: {} ({})\n-- Generated: {}\n\n",
        sess.profile.name,
        eng.label(),
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
    ));

    for (s_schema, s_table) in &tables_to_dump {
        let meta = schema
            .tables
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(s_table));

        if spec.include_schema {
            if let Some(t) = meta {
                let create_sql =
                    transfer::build_create_table_sql(eng, s_schema, s_table, &t.columns);
                dump.push_str(&format!("-- Table: {}\n{};\n\n", s_table, create_sql));
            }
        }

        if spec.include_data {
            let q = transfer::qualify_table(eng, s_schema, s_table);
            match run_query_on_session(sess, &format!("SELECT * FROM {};", q)).await {
                Ok(res) => {
                    let cols_q = res
                        .columns
                        .iter()
                        .map(|c| eng.quote_ident(c))
                        .collect::<Vec<_>>()
                        .join(", ");
                    for row in &res.rows {
                        let vals = row
                            .iter()
                            .map(|v| transfer::format_cell_sql_literal(v, eng))
                            .collect::<Vec<_>>()
                            .join(", ");
                        dump.push_str(&format!(
                            "INSERT INTO {} ({}) VALUES ({});\n",
                            q, cols_q, vals
                        ));
                    }
                    if !res.rows.is_empty() {
                        dump.push('\n');
                    }
                    report.rows_dumped += res.rows.len();
                }
                Err(e) => report.errors.push(format!("Read `{}` failed: {}", s_table, e)),
            }
        }

        if spec.include_indexes {
            for ix in schema
                .indexes
                .iter()
                .filter(|i| i.table_name.eq_ignore_ascii_case(s_table) && !i.is_primary)
            {
                if let Some(ix_sql) = transfer::build_create_index_sql(eng, s_schema, s_table, ix) {
                    dump.push_str(&format!("{};\n", ix_sql));
                }
            }
            dump.push('\n');
        }
        report.tables_dumped += 1;
    }

    report.bytes_written = dump.len();
    if let Err(e) = std::fs::write(&spec.output_path, dump) {
        report.errors.push(format!("Failed to write backup file: {}", e));
    }
    report.elapsed_ms = started.elapsed().as_millis() as u64;
    report
}

async fn execute_restore(
    sessions: &mut HashMap<String, LiveSession>,
    spec: &RestoreSpec,
) -> RestoreReport {
    let started = Instant::now();
    let mut report = RestoreReport::default();

    let Some(sess) = sessions.get_mut(&spec.target_conn_id) else {
        report.errors.push("Target connection is not active.".into());
        return report;
    };
    if sess.profile.read_only {
        report
            .errors
            .push("Blocked by Read-Only Guard on target connection.".into());
        return report;
    }

    let content = match std::fs::read_to_string(&spec.input_path) {
        Ok(c) => c,
        Err(e) => {
            report.errors.push(format!("Failed to read file: {}", e));
            return report;
        }
    };

    // If JSON archive restore into MongoDB
    if spec.input_path.to_lowercase().ends_with(".json") {
        if let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(&content)
        {
            if let ActiveBackend::Mongo(client) = &mut sess.backend {
                let db = sess.profile.database.clone();
                for (coll, val) in map {
                    if let serde_json::Value::Array(docs) = val {
                        if docs.is_empty() {
                            continue;
                        }
                        match client.run_command(
                            &db,
                            serde_json::json!({ "insert": coll, "documents": docs }),
                        ) {
                            Ok(_) => {
                                report.statements_executed += 1;
                                report
                                    .logs
                                    .push(format!("Restored {} docs into `{}`", docs.len(), coll));
                            }
                            Err(e) => {
                                report.statements_failed += 1;
                                report.errors.push(format!("`{}`: {}", coll, e));
                                if spec.stop_on_error {
                                    break;
                                }
                            }
                        }
                    }
                }
                report.elapsed_ms = started.elapsed().as_millis() as u64;
                return report;
            }
        }
    }

    let stmts = backup::split_sql_statements(&content);
    for (idx, stmt) in stmts.iter().enumerate() {
        match run_query_on_session(sess, stmt).await {
            Ok(_) => {
                report.statements_executed += 1;
            }
            Err(e) => {
                report.statements_failed += 1;
                report.errors.push(format!(
                    "Stmt #{}: {} ({})",
                    idx + 1,
                    e,
                    stmt.chars().take(60).collect::<String>()
                ));
                if spec.stop_on_error {
                    break;
                }
            }
        }
    }
    report.logs.push(format!(
        "Processed {} SQL statement(s): {} succeeded, {} failed.",
        stmts.len(),
        report.statements_executed,
        report.statements_failed
    ));
    report.elapsed_ms = started.elapsed().as_millis() as u64;
    report
}

async fn execute_mock_data(
    sessions: &mut HashMap<String, LiveSession>,
    spec: &MockGenSpec,
) -> MockGenReport {
    let started = Instant::now();
    let Some(sess) = sessions.get_mut(&spec.conn_id) else {
        return MockGenReport {
            error: Some("Target connection is not active.".into()),
            ..Default::default()
        };
    };
    if sess.profile.read_only {
        return MockGenReport {
            error: Some("Blocked by Read-Only Guard on target connection.".into()),
            ..Default::default()
        };
    }

    let eng = sess.profile.engine;
    // Sample existing FK parent values so foreign keys always stay valid!
    let mut fk_pools: HashMap<String, Vec<CellValue>> = HashMap::new();
    for rule in &spec.rules {
        if rule.generator == crate::models::MockGeneratorKind::ForeignKeySample {
            if let Some((ref_tbl, ref_col)) = &rule.fk_target {
                let q_tbl = transfer::qualify_table(eng, &spec.schema, ref_tbl);
                let q_col = eng.quote_ident(ref_col);
                let sql = transfer::build_limited_select_sql(eng, &q_tbl, &q_col, "", 200);
                if let Ok(res) = run_query_on_session(sess, &sql).await {
                    let vals: Vec<CellValue> = res
                        .rows
                        .into_iter()
                        .filter_map(|mut r| (!r.is_empty()).then(|| r.remove(0)))
                        .filter(|v| !v.is_null())
                        .collect();
                    if !vals.is_empty() {
                        fk_pools.insert(rule.column_name.clone(), vals);
                    }
                }
            }
        }
    }

    let seed = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(1) as u64;
    let count = spec.row_count.clamp(1, 5000);
    let (cols, rows) = datagen::generate_mock_rows(&spec.rules, count, &fk_pools, seed);
    if cols.is_empty() {
        return MockGenReport {
            error: Some("All columns are skipped — select at least one column to generate.".into()),
            ..Default::default()
        };
    }

    if let ActiveBackend::Mongo(client) = &mut sess.backend {
        let db = client.resolve_db(&spec.schema, &sess.profile.database);
        let mut docs = Vec::with_capacity(rows.len());
        for row in &rows {
            let mut obj = serde_json::Map::new();
            for (ci, col) in cols.iter().enumerate() {
                let jv = match row.get(ci).unwrap_or(&CellValue::Null) {
                    CellValue::Null => serde_json::Value::Null,
                    CellValue::Bool(b) => serde_json::Value::Bool(*b),
                    CellValue::Int(i) => serde_json::Value::Number((*i).into()),
                    CellValue::Float(f) => serde_json::Number::from_f64(*f)
                        .map(serde_json::Value::Number)
                        .unwrap_or(serde_json::Value::Null),
                    CellValue::Text(s) => {
                        let t = s.trim();
                        if (t.starts_with('{') && t.ends_with('}'))
                            || (t.starts_with('[') && t.ends_with(']'))
                        {
                            serde_json::from_str::<serde_json::Value>(t)
                                .unwrap_or_else(|_| serde_json::Value::String(s.clone()))
                        } else {
                            serde_json::Value::String(s.clone())
                        }
                    }
                    CellValue::Bytes(b) => serde_json::Value::String(format!("{} bytes", b.len())),
                };
                obj.insert(col.clone(), jv);
            }
            docs.push(serde_json::Value::Object(obj));
        }
        let mut inserted = 0usize;
        for chunk in docs.chunks(100) {
            if let Err(e) = client.run_command(
                &db,
                serde_json::json!({ "insert": spec.table, "documents": chunk }),
            ) {
                return MockGenReport {
                    rows_inserted: inserted,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    error: Some(e),
                };
            }
            inserted += chunk.len();
        }
        return MockGenReport {
            rows_inserted: inserted,
            elapsed_ms: started.elapsed().as_millis() as u64,
            error: None,
        };
    }

    let qual = transfer::qualify_table(eng, &spec.schema, &spec.table);
    let cols_q = cols
        .iter()
        .map(|c| eng.quote_ident(c))
        .collect::<Vec<_>>()
        .join(", ");
    let mut inserted = 0usize;
    for row in &rows {
        let vals = row
            .iter()
            .map(|v| transfer::format_cell_sql_literal(v, eng))
            .collect::<Vec<_>>()
            .join(", ");
        let stmt = format!("INSERT INTO {} ({}) VALUES ({});", qual, cols_q, vals);
        if let Err(e) = run_query_on_session(sess, &stmt).await {
            return MockGenReport {
                rows_inserted: inserted,
                elapsed_ms: started.elapsed().as_millis() as u64,
                error: Some(format!("Inserted {} rows, then failed: {}", inserted, e)),
            };
        }
        inserted += 1;
    }

    MockGenReport {
        rows_inserted: inserted,
        elapsed_ms: started.elapsed().as_millis() as u64,
        error: None,
    }
}

async fn execute_table_maintenance(
    sess: &mut LiveSession,
    schema: &str,
    table: &str,
    op: TableMaintenanceOp,
) -> Result<String, String> {
    if sess.profile.read_only {
        return Err("Blocked by Read-Only Guard: disable Read-Only mode first.".into());
    }
    if let ActiveBackend::Mongo(client) = &mut sess.backend {
        let db = client.resolve_db(schema, &sess.profile.database);
        match op {
            TableMaintenanceOp::ClearData
            | TableMaintenanceOp::Truncate
            | TableMaintenanceOp::ResetIdentity => {
                let _ = client.run_command(
                    &db,
                    serde_json::json!({
                        "delete": table,
                        "deletes": [{ "q": {}, "limit": 0 }]
                    }),
                )?;
                return Ok(format!("Cleared all documents from `{}.{}`.", db, table));
            }
            TableMaintenanceOp::DropTable => {
                let _ = client.run_command(&db, serde_json::json!({ "drop": table }))?;
                return Ok(format!("Dropped MongoDB collection `{}.{}`.", db, table));
            }
        }
    }
    let stmts = transfer::build_maintenance_sql(sess.profile.engine, schema, table, op);
    for stmt in &stmts {
        run_query_on_session(sess, stmt).await?;
    }
    Ok(format!("Completed `{}` on `{}`.", op.label(), table))
}

async fn execute_data_transfer(
    sessions: &mut HashMap<String, LiveSession>,
    spec: &DataTransferSpec,
) -> TransferReport {
    let started = Instant::now();
    let mut report = TransferReport::default();

    if !sessions.contains_key(&spec.source_conn_id) {
        report.errors.push("Source connection is not active.".into());
        return report;
    }
    if !sessions.contains_key(&spec.target_conn_id) {
        report.errors.push("Target connection is not active.".into());
        return report;
    }
    if sessions
        .get(&spec.target_conn_id)
        .is_some_and(|s| s.profile.read_only)
    {
        report
            .errors
            .push("Blocked by Read-Only Guard on target connection.".into());
        return report;
    }

    // 1. Introspect source schema & read all selected tables first (supports same-connection copies cleanly!)
    let (src_engine, src_schema) = {
        let src = sessions.get_mut(&spec.source_conn_id).unwrap();
        let eng = src.profile.engine;
        let sch = match introspect_session(src).await {
            Ok(s) => s,
            Err(e) => {
                report.errors.push(format!("Source introspect failed: {}", e));
                return report;
            }
        };
        (eng, sch)
    };

    struct StagedTable {
        src_table: String,
        target_table: String,
        columns: Vec<ColumnMeta>,
        indexes: Vec<crate::models::IndexMeta>,
        col_names: Vec<String>,
        rows: Vec<Vec<CellValue>>,
    }

    let mut staged = Vec::new();
    let src_is_schemaless = src_engine.is_document_store()
        || matches!(
            src_engine,
            EngineKind::Redis | EngineKind::InfluxDb | EngineKind::Neo4j
        );
    for (s_schema, s_table) in &spec.tables {
        let effective_limit = if !spec.copy_data {
            25 // sample up to 25 docs for accurate NoSQL auto-schema inference; rows cleared below
        } else {
            spec.row_limit_per_table
        };

        let (qres, mongo_extra_idxs) = {
            let src = sessions.get_mut(&spec.source_conn_id).unwrap();
            if let ActiveBackend::Mongo(client) = &mut src.backend {
                // Always target the exact source MongoDB database (`s_schema`) so multi-DB copies never miss!
                let resolved_db = client.resolve_db(s_schema, &src.profile.database);
                let mut cmd = serde_json::json!({
                    "$db": resolved_db,
                    "find": s_table,
                    "filter": {}
                });
                if effective_limit > 0 {
                    cmd["limit"] = serde_json::json!(effective_limit);
                }
                let q = client.execute_query(&cmd.to_string());
                let extra_ix = client
                    .introspect_database(&resolved_db)
                    .map(|(_, ixs)| {
                        ixs.into_iter()
                            .filter(|ix| ix.table_name.eq_ignore_ascii_case(s_table))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                (q, extra_ix)
            } else {
                let qual = transfer::qualify_table(src_engine, s_schema, s_table);
                let select_sql =
                    transfer::build_limited_select_sql(src_engine, &qual, "*", "", effective_limit);
                (run_query_on_session(src, &select_sql).await, Vec::new())
            }
        };

        match qres {
            Ok(res) => {
                let mut declared_cols: Vec<ColumnMeta> = src_schema
                    .tables
                    .iter()
                    .find(|t| {
                        t.name.eq_ignore_ascii_case(s_table)
                            && (s_schema.is_empty()
                                || t.schema.is_empty()
                                || t.schema.eq_ignore_ascii_case(s_schema))
                    })
                    .map(|t| t.columns.clone())
                    .unwrap_or_default();

                // On lazy-metadata engines (Oracle, Trino, Snowflake, Databricks, JDBC),
                // fetch exact declared columns on demand so even empty Structure-Only copies preserve types & PKs!
                if declared_cols.is_empty() && !src_is_schemaless {
                    if let Some(src) = sessions.get_mut(&spec.source_conn_id) {
                        declared_cols = match &mut src.backend {
                            ActiveBackend::Oracle(c) => c
                                .list_table_columns(s_schema, s_table)
                                .await
                                .map(|(cols, _)| cols)
                                .unwrap_or_default(),
                            ActiveBackend::Jdbc(c) => c
                                .list_table_columns(s_schema, s_table)
                                .map(|(cols, _)| cols)
                                .unwrap_or_default(),
                            ActiveBackend::Extra(c) => c
                                .list_table_columns(s_schema, s_table)
                                .unwrap_or_default(),
                            _ => Vec::new(),
                        };
                    }
                }

                // Auto-judge full SQL column schema (preserving SQL types for SQL sources,
                // and inferring exact types + nested JSONB + _id PK for NoSQL sources!)
                let meta_cols = transfer::infer_columns_from_rows(
                    &res.columns,
                    &res.rows,
                    &declared_cols,
                    src_is_schemaless,
                );

                let idxs: Vec<_> = if !mongo_extra_idxs.is_empty() {
                    mongo_extra_idxs
                } else {
                    src_schema
                        .indexes
                        .iter()
                        .filter(|ix| {
                            ix.table_name.eq_ignore_ascii_case(s_table)
                                && (s_schema.is_empty()
                                    || ix.table_schema.is_empty()
                                    || ix.table_schema.eq_ignore_ascii_case(s_schema))
                        })
                        .cloned()
                        .collect()
                };
                let key_q = if s_schema.is_empty() {
                    s_table.clone()
                } else {
                    format!("{}.{}", s_schema, s_table)
                };
                let target_table = spec
                    .custom_target_names
                    .get(&key_q)
                    .or_else(|| spec.custom_target_names.get(s_table))
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| {
                        format!(
                            "{}{}{}",
                            spec.target_prefix.trim(),
                            s_table,
                            spec.target_suffix.trim()
                        )
                    });
                staged.push(StagedTable {
                    src_table: s_table.clone(),
                    target_table,
                    columns: meta_cols,
                    indexes: idxs,
                    col_names: res.columns,
                    rows: if spec.copy_data { res.rows } else { Vec::new() },
                });
            }
            Err(e) => {
                report
                    .errors
                    .push(format!("Failed reading `{}`: {}", s_table, e));
            }
        }
    }

    // 2. Write each staged table into target session
    let target = sessions.get_mut(&spec.target_conn_id).unwrap();
    let target_engine = target.profile.engine;
    let raw_target_schema = spec.target_schema.trim().to_string();

    // Smartly resolve target schema for SQL targets (e.g. avoid accidentally using DB name as PG/MSSQL schema)
    let target_schema = if target_engine.is_postgres_wire() {
        if raw_target_schema.is_empty()
            || (!target.profile.database.trim().is_empty()
                && raw_target_schema.eq_ignore_ascii_case(target.profile.database.trim()))
        {
            "public".to_string()
        } else {
            raw_target_schema
        }
    } else if target_engine.is_tds_wire() {
        if raw_target_schema.is_empty()
            || (!target.profile.database.trim().is_empty()
                && raw_target_schema.eq_ignore_ascii_case(target.profile.database.trim()))
        {
            "dbo".to_string()
        } else {
            raw_target_schema
        }
    } else {
        raw_target_schema
    };

    for tbl in staged {
        let mut t_err: Option<String> = None;

        // Target is MongoDB / DocumentDB (SQL or NoSQL -> typed BSON documents!)
        if let ActiveBackend::Mongo(client) = &mut target.backend {
            let db = client.resolve_db(&target_schema, &target.profile.database);
            if matches!(
                spec.write_mode,
                TransferWriteMode::DropAndRecreate | TransferWriteMode::TruncateAndReplace
            ) {
                let _ = client.run_command(
                    &db,
                    serde_json::json!({
                        "delete": tbl.target_table,
                        "deletes": [{ "q": {}, "limit": 0 }]
                    }),
                );
            }
            if tbl.rows.is_empty() && spec.create_if_missing {
                let _ = client.run_command(&db, serde_json::json!({ "create": tbl.target_table }));
            }
            if !tbl.rows.is_empty() {
                let docs: Vec<serde_json::Value> = tbl
                    .rows
                    .iter()
                    .map(|r| crate::doc_viewer::row_to_json_document(&tbl.col_names, r))
                    .collect();
                for chunk in docs.chunks(100) {
                    if let Err(e) = client.run_command(
                        &db,
                        serde_json::json!({
                            "insert": tbl.target_table,
                            "documents": chunk
                        }),
                    ) {
                        t_err = Some(e);
                        break;
                    }
                }
            }
            if spec.include_indexes && t_err.is_none() {
                for ix in &tbl.indexes {
                    if ix.is_primary || ix.columns.is_empty() {
                        continue;
                    }
                    let mut key_map = serde_json::Map::new();
                    for c in &ix.columns {
                        key_map.insert(c.clone(), serde_json::Value::Number(1.into()));
                    }
                    if client
                        .run_command(
                            &db,
                            serde_json::json!({
                                "createIndexes": tbl.target_table,
                                "indexes": [{
                                    "key": serde_json::Value::Object(key_map),
                                    "name": ix.name,
                                    "unique": ix.is_unique
                                }]
                            }),
                        )
                        .is_ok()
                    {
                        report.indexes_created += 1;
                    }
                }
            }
        } else if let ActiveBackend::Redis(client) = &mut target.backend {
            // Target is Redis / Valkey: store each row as a JSON document under `<target_table>:<pk_or_idx>`
            let pk_idx = tbl
                .columns
                .iter()
                .position(|c| c.is_primary_key)
                .or_else(|| tbl.col_names.iter().position(|c| c == "_id" || c.eq_ignore_ascii_case("id")));
            for (r_idx, row) in tbl.rows.iter().enumerate() {
                let key_suffix = pk_idx
                    .and_then(|pi| row.get(pi))
                    .filter(|v| !matches!(v, CellValue::Null))
                    .map(|v| v.display_text())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| (r_idx + 1).to_string());
                let redis_key = format!("{}:{}", tbl.target_table, key_suffix);
                let doc = crate::doc_viewer::row_to_json_document(&tbl.col_names, row);
                let payload = doc.to_string();
                if let Err(e) = client.send_args(&["SET", &redis_key, &payload]) {
                    t_err = Some(format!("Redis SET failed: {}", e));
                    break;
                }
            }
        } else if let ActiveBackend::Elasticsearch(client) = &mut target.backend {
            // Target is Elasticsearch / OpenSearch: auto-index each row as a JSON document
            let idx_name = tbl.target_table.to_lowercase();
            if spec.write_mode == TransferWriteMode::DropAndRecreate {
                let _ = client.execute_query(&format!("DELETE /{}", idx_name));
            }
            for row in &tbl.rows {
                let doc = crate::doc_viewer::row_to_json_document(&tbl.col_names, row);
                if let Err(e) = client.execute_query(&format!("POST /{}/_doc {}", idx_name, doc)) {
                    t_err = Some(format!("Elasticsearch index failed: {}", e));
                    break;
                }
            }
        } else if let ActiveBackend::CouchDb(client) = &mut target.backend {
            // Target is CouchDB: auto-create database & insert JSON documents
            let db_name = tbl.target_table.to_lowercase();
            let _ = client.execute_query(&format!("PUT /{}", db_name));
            for row in &tbl.rows {
                let doc = crate::doc_viewer::row_to_json_document(&tbl.col_names, row);
                if let Err(e) = client.execute_query(&format!("POST /{} {}", db_name, doc)) {
                    t_err = Some(format!("CouchDB insert failed: {}", e));
                    break;
                }
            }
        } else {
            // SQL Target Engine (PostgreSQL, MySQL, MariaDB, MSSQL, SQLite, ClickHouse, etc.)
            // Auto-create target schema / database if user specified a new one!
            if let Some(create_sch_sql) =
                transfer::build_create_schema_sql(target_engine, &target_schema)
            {
                let _ = run_query_on_session(target, &create_sch_sql).await;
            }

            if spec.write_mode == TransferWriteMode::DropAndRecreate {
                for stmt in transfer::build_maintenance_sql(
                    target_engine,
                    &target_schema,
                    &tbl.target_table,
                    TableMaintenanceOp::DropTable,
                ) {
                    let _ = run_query_on_session(target, &stmt).await;
                }
            }

            if spec.create_if_missing || spec.write_mode == TransferWriteMode::DropAndRecreate {
                let ddl = transfer::build_create_table_sql(
                    target_engine,
                    &target_schema,
                    &tbl.target_table,
                    &tbl.columns,
                );
                if let Err(e) = run_query_on_session(target, &ddl).await {
                    t_err = Some(format!("Create table failed: {}", e));
                }
            }

            if t_err.is_none() && spec.write_mode == TransferWriteMode::TruncateAndReplace {
                for stmt in transfer::build_maintenance_sql(
                    target_engine,
                    &target_schema,
                    &tbl.target_table,
                    TableMaintenanceOp::ClearData,
                ) {
                    if let Err(e) = run_query_on_session(target, &stmt).await {
                        t_err = Some(format!("Clear target failed: {}", e));
                        break;
                    }
                }
            }

            if t_err.is_none() && !tbl.rows.is_empty() && !tbl.col_names.is_empty() {
                let qual = transfer::qualify_table(target_engine, &target_schema, &tbl.target_table);
                let col_list = tbl
                    .col_names
                    .iter()
                    .map(|c| target_engine.quote_ident(c))
                    .collect::<Vec<_>>()
                    .join(", ");

                for chunk in tbl.rows.chunks(50) {
                    let insert_sql =
                        transfer::build_batch_insert_sql(target_engine, &qual, &col_list, chunk);
                    if let Err(e) = run_query_on_session(target, &insert_sql).await {
                        t_err = Some(format!("Insert failed: {}", e));
                        break;
                    }
                }
            }

            if t_err.is_none() && spec.include_indexes {
                for ix in &tbl.indexes {
                    // Only create SQL indexes whose columns exist as flat top-level columns
                    // (skips nested MongoDB dot-path indexes like `shipping.carrier`)
                    let all_cols_present = ix.columns.iter().all(|ic| {
                        !ic.contains('.')
                            && tbl.col_names.iter().any(|cn| cn.eq_ignore_ascii_case(ic))
                    });
                    if !all_cols_present {
                        continue;
                    }
                    if let Some(ix_sql) = transfer::build_create_index_sql(
                        target_engine,
                        &target_schema,
                        &tbl.target_table,
                        ix,
                    ) {
                        if run_query_on_session(target, &ix_sql).await.is_ok() {
                            report.indexes_created += 1;
                        }
                    }
                }
            }
        }

        if let Some(err) = t_err {
            report
                .errors
                .push(format!("`{}` -> `{}`: {}", tbl.src_table, tbl.target_table, err));
        } else {
            report.tables_copied += 1;
            report.rows_copied += tbl.rows.len();
            report.logs.push(format!(
                "Copied `{}` -> `{}` ({} row(s))",
                tbl.src_table,
                tbl.target_table,
                tbl.rows.len()
            ));
        }
    }

    report.elapsed_ms = started.elapsed().as_millis() as u64;
    report
}

async fn execute_file_import(
    sessions: &mut HashMap<String, LiveSession>,
    spec: &FileImportSpec,
) -> TransferReport {
    let started = Instant::now();
    let mut report = TransferReport::default();

    let content = match std::fs::read_to_string(&spec.file_path) {
        Ok(c) => c,
        Err(e) => {
            report.errors.push(format!("Could not read file: {}", e));
            return report;
        }
    };

    let (cols, rows) = match if spec.is_json {
        transfer::parse_json_content(&content)
    } else {
        transfer::parse_csv_content(&content)
    } {
        Ok(parsed) => parsed,
        Err(e) => {
            report.errors.push(e);
            return report;
        }
    };

    let Some(target) = sessions.get_mut(&spec.target_conn_id) else {
        report.errors.push("Target connection is not active.".into());
        return report;
    };
    if target.profile.read_only {
        report
            .errors
            .push("Blocked by Read-Only Guard on target connection.".into());
        return report;
    }

    let target_engine = target.profile.engine;
    if let ActiveBackend::Mongo(client) = &mut target.backend {
        let db = target.profile.database.clone();
        if spec.replace_existing {
            let _ = client.run_command(
                &db,
                serde_json::json!({
                    "delete": spec.target_table,
                    "deletes": [{ "q": {}, "limit": 0 }]
                }),
            );
        }
        let docs: Vec<serde_json::Value> = rows
            .iter()
            .map(|r| crate::doc_viewer::row_to_json_document(&cols, r))
            .collect();
        for chunk in docs.chunks(100) {
            if let Err(e) = client.run_command(
                &db,
                serde_json::json!({
                    "insert": spec.target_table,
                    "documents": chunk
                }),
            ) {
                report.errors.push(e);
                return report;
            }
        }
    } else {
        if spec.create_if_missing {
            let col_metas: Vec<ColumnMeta> = cols
                .iter()
                .map(|c| ColumnMeta {
                    name: c.clone(),
                    data_type: "TEXT".into(),
                    nullable: true,
                    is_primary_key: false,
                    is_foreign_key: false,
                    default_value: None,
                })
                .collect();
            let ddl = transfer::build_create_table_sql(
                target_engine,
                &spec.target_schema,
                &spec.target_table,
                &col_metas,
            );
            if let Err(e) = run_query_on_session(target, &ddl).await {
                report.errors.push(format!("Create table failed: {}", e));
                return report;
            }
        }
        if spec.replace_existing {
            for stmt in transfer::build_maintenance_sql(
                target_engine,
                &spec.target_schema,
                &spec.target_table,
                TableMaintenanceOp::ClearData,
            ) {
                if let Err(e) = run_query_on_session(target, &stmt).await {
                    report.errors.push(format!("Clear before replace failed: {}", e));
                    return report;
                }
            }
        }
        let qual = transfer::qualify_table(target_engine, &spec.target_schema, &spec.target_table);
        let col_list = cols
            .iter()
            .map(|c| target_engine.quote_ident(c))
            .collect::<Vec<_>>()
            .join(", ");
        for chunk in rows.chunks(50) {
            let insert_sql =
                transfer::build_batch_insert_sql(target_engine, &qual, &col_list, chunk);
            if let Err(e) = run_query_on_session(target, &insert_sql).await {
                report.errors.push(format!("Import insert failed: {}", e));
                return report;
            }
        }
    }

    report.tables_copied = 1;
    report.rows_copied = rows.len();
    report.elapsed_ms = started.elapsed().as_millis() as u64;
    report.logs.push(format!(
        "Imported {} row(s) into `{}`",
        rows.len(),
        spec.target_table
    ));
    report
}

async fn list_users_on_session(sess: &mut LiveSession) -> Result<Vec<DbUserInfo>, String> {
    if let ActiveBackend::Mongo(client) = &mut sess.backend {
        let db = client.resolve_db("", &sess.profile.database);
        let reply = client.run_command(&db, serde_json::json!({ "usersInfo": 1 }))?;
        let arr = reply
            .get("users")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let mut out = Vec::new();
        for u in arr {
            let name = u.get("user").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let roles: Vec<String> = u
                .get("roles")
                .and_then(|v| v.as_array())
                .map(|ra| {
                    ra.iter()
                        .filter_map(|r| r.get("role").and_then(|v| v.as_str()).map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            let is_super = roles.iter().any(|r| r == "root" || r == "userAdminAnyDatabase");
            out.push(DbUserInfo {
                username: name,
                host: db.clone(),
                is_superuser: is_super,
                can_login: true,
                locked: false,
                roles: roles.join(", "),
                auth_plugin: "SCRAM-SHA-256".into(),
            });
        }
        return Ok(out);
    }

    let sql = users::list_users_sql(sess.profile.engine)?;
    let res = run_query_on_session(sess, sql).await?;
    Ok(users::parse_users_result(sess.profile.engine, &res))
}

async fn manage_user_on_session(
    sess: &mut LiveSession,
    op: &UserManageOp,
) -> Result<String, String> {
    if sess.profile.read_only {
        return Err("Blocked by Read-Only Guard: disable Read-Only mode first.".into());
    }
    if let ActiveBackend::Mongo(client) = &mut sess.backend {
        let db = client.resolve_db("", &sess.profile.database);
        match op {
            UserManageOp::CreateUser {
                username,
                password,
                preset,
                ..
            } => {
                let role_name = match preset {
                    UserPrivilegePreset::ReadOnly => "read",
                    UserPrivilegePreset::ReadWrite => "readWrite",
                    UserPrivilegePreset::DbAdmin => "dbAdmin",
                    UserPrivilegePreset::Superuser => "dbOwner",
                };
                let _ = client.run_command(
                    &db,
                    serde_json::json!({
                        "createUser": username,
                        "pwd": password,
                        "roles": [{ "role": role_name, "db": db }]
                    }),
                )?;
                return Ok(format!("Created MongoDB user `{}` with role `{}`.", username, role_name));
            }
            UserManageOp::ChangePassword {
                username,
                new_password,
                ..
            } => {
                let _ = client.run_command(
                    &db,
                    serde_json::json!({ "updateUser": username, "pwd": new_password }),
                )?;
                return Ok(format!("Updated password for MongoDB user `{}`.", username));
            }
            UserManageOp::GrantPreset {
                username, preset, ..
            } => {
                let role_name = match preset {
                    UserPrivilegePreset::ReadOnly => "read",
                    UserPrivilegePreset::ReadWrite => "readWrite",
                    UserPrivilegePreset::DbAdmin => "dbAdmin",
                    UserPrivilegePreset::Superuser => "dbOwner",
                };
                let _ = client.run_command(
                    &db,
                    serde_json::json!({
                        "grantRolesToUser": username,
                        "roles": [{ "role": role_name, "db": db }]
                    }),
                )?;
                return Ok(format!("Granted `{}` to `{}`.", role_name, username));
            }
            UserManageOp::RevokeAll { username, .. } => {
                let _ = client.run_command(
                    &db,
                    serde_json::json!({ "updateUser": username, "roles": [] }),
                )?;
                return Ok(format!("Revoked roles from `{}`.", username));
            }
            UserManageOp::DropUser { username, .. } => {
                let _ = client.run_command(&db, serde_json::json!({ "dropUser": username }))?;
                return Ok(format!("Dropped MongoDB user `{}`.", username));
            }
        }
    }

    let stmts = users::build_user_manage_sql(sess.profile.engine, &sess.profile.database, op)?;
    for stmt in &stmts {
        run_query_on_session(sess, stmt).await?;
    }
    Ok(format!("Executed {} user management statement(s) successfully.", stmts.len()))
}

async fn load_server_variables(sess: &mut LiveSession) -> Result<Vec<ServerVarEntry>, String> {
    let eng = sess.profile.engine;
    if let ActiveBackend::Mongo(client) = &mut sess.backend {
        let mut vars = Vec::new();
        if let Ok(bi) = client.run_command("admin", serde_json::json!({ "buildInfo": 1 })) {
            if let Some(obj) = bi.as_object() {
                for (k, v) in obj {
                    if k == "ok" {
                        continue;
                    }
                    let val_s = match v {
                        serde_json::Value::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    vars.push(ServerVarEntry {
                        name: format!("buildInfo.{}", k),
                        value: val_s,
                        description: "Server build / runtime parameter".into(),
                    });
                }
            }
        }
        if let Ok(gp) = client.run_command("admin", serde_json::json!({ "getParameter": "*" })) {
            if let Some(obj) = gp.as_object() {
                for (k, v) in obj {
                    if k == "ok" || k.starts_with('$') || k == "operationTime" {
                        continue;
                    }
                    let val_s = match v {
                        serde_json::Value::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    vars.push(ServerVarEntry {
                        name: k.clone(),
                        value: val_s,
                        description: "MongoDB / DocumentDB parameter".into(),
                    });
                }
            }
        }
        vars.sort_by(|a, b| a.name.cmp(&b.name));
        return Ok(vars);
    }

    if let ActiveBackend::Redis(client) = &mut sess.backend {
        let info = client.execute_command("INFO")?;
        let mut vars = Vec::new();
        for row in &info.rows {
            if row.len() >= 2 {
                vars.push(ServerVarEntry {
                    name: row[0].display_text(),
                    value: row[1].display_text(),
                    description: row.get(2).map(|c| c.display_text()).unwrap_or_default(),
                });
            }
        }
        return Ok(vars);
    }

    if let ActiveBackend::Sqlite(conn) = &mut sess.backend {
        let mut out = Vec::new();
        for (pragma, desc) in [
            ("journal_mode", "Transaction journal mode"),
            ("synchronous", "Disk sync safety level"),
            ("foreign_keys", "Foreign key enforcement"),
            ("cache_size", "Page cache size"),
            ("page_size", "Database page bytes"),
            ("encoding", "Text encoding"),
            ("auto_vacuum", "Auto-vacuum mode"),
        ] {
            let val: String = conn
                .query_row(&format!("PRAGMA {};", pragma), [], |r| {
                    r.get::<_, rusqlite::types::Value>(0).map(|v| match v {
                        rusqlite::types::Value::Integer(i) => i.to_string(),
                        rusqlite::types::Value::Real(f) => f.to_string(),
                        rusqlite::types::Value::Text(s) => s,
                        _ => String::new(),
                    })
                })
                .unwrap_or_default();
            out.push(ServerVarEntry {
                name: pragma.to_string(),
                value: val,
                description: desc.to_string(),
            });
        }
        return Ok(out);
    }

    let sql = if eng.is_postgres_wire() {
        "SELECT name, setting, COALESCE(short_desc, '') FROM pg_settings ORDER BY name LIMIT 400;"
    } else if eng.is_mysql_wire() {
        "SHOW GLOBAL VARIABLES;"
    } else if eng.is_tds_wire() {
        "SELECT name, CAST(value_in_use AS NVARCHAR(256)), CAST(description AS NVARCHAR(256)) FROM sys.configurations ORDER BY name;"
    } else if eng == EngineKind::ClickHouse {
        "SELECT name, value, description FROM system.settings ORDER BY name LIMIT 400;"
    } else if eng == EngineKind::Oracle {
        "SELECT name, NVL(display_value, NVL(value, '')), NVL(description, '') FROM v$parameter ORDER BY name"
    } else {
        return Err(format!(
            "Server configuration variables are not exposed via SQL on {}.",
            eng.label()
        ));
    };

    let res = run_query_on_session(sess, sql).await?;
    let mut vars = Vec::with_capacity(res.rows.len());
    for r in &res.rows {
        vars.push(ServerVarEntry {
            name: r.first().map(|c| c.display_text()).unwrap_or_default(),
            value: r.get(1).map(|c| c.display_text()).unwrap_or_default(),
            description: r.get(2).map(|c| c.display_text()).unwrap_or_default(),
        });
    }
    Ok(vars)
}

async fn create_database_on_session(sess: &mut LiveSession, db_name: &str) -> Result<String, String> {
    if sess.profile.read_only {
        return Err("Blocked by Read-Only Guard: disable Read-Only mode first.".into());
    }
    let clean = db_name.trim();
    if clean.is_empty()
        || clean
            .chars()
            .any(|c| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
    {
        return Err("Database name must contain only letters, digits, `_`, or `-`.".into());
    }
    if let ActiveBackend::Mongo(client) = &mut sess.backend {
        let _ = client.run_command(clean, serde_json::json!({ "create": "_init" }))?;
        return Ok(format!(
            "Created MongoDB / DocumentDB database `{}` (with `_init` collection).",
            clean
        ));
    }
    let eng = sess.profile.engine;
    let ident = eng.quote_ident(clean);
    let stmt = format!("CREATE DATABASE {};", ident);
    run_query_on_session(sess, &stmt).await?;
    Ok(format!("Created database `{}`.", clean))
}

async fn drop_database_on_session(sess: &mut LiveSession, db_name: &str) -> Result<String, String> {
    if sess.profile.read_only {
        return Err("Blocked by Read-Only Guard: disable Read-Only mode first.".into());
    }
    let clean = db_name.trim();
    if clean.is_empty()
        || matches!(
            clean.to_lowercase().as_str(),
            "admin" | "local" | "config" | "postgres" | "template0" | "template1" | "mysql"
                | "information_schema" | "performance_schema" | "sys" | "master" | "tempdb"
                | "model" | "msdb"
        )
    {
        return Err(format!("Refusing to drop protected system database `{}`.", clean));
    }
    if let ActiveBackend::Mongo(client) = &mut sess.backend {
        let _ = client.run_command(clean, serde_json::json!({ "dropDatabase": 1 }))?;
        return Ok(format!("Dropped MongoDB / DocumentDB database `{}`.", clean));
    }
    let eng = sess.profile.engine;
    let ident = eng.quote_ident(clean);
    let stmt = format!("DROP DATABASE {};", ident);
    run_query_on_session(sess, &stmt).await?;
    Ok(format!("Dropped database `{}`.", clean))
}

async fn paste_json_documents_on_session(
    sess: &mut LiveSession,
    schema: &str,
    table: &str,
    json_payload: &str,
) -> Result<String, String> {
    if sess.profile.read_only {
        return Err("Blocked by Read-Only Guard: disable Read-Only mode first.".into());
    }
    let parsed: serde_json::Value = serde_json::from_str(json_payload.trim())
        .map_err(|e| format!("Clipboard does not contain valid JSON: {}", e))?;
    let mut docs: Vec<serde_json::Map<String, serde_json::Value>> = match parsed {
        serde_json::Value::Object(m) => vec![m],
        serde_json::Value::Array(arr) => arr
            .into_iter()
            .filter_map(|v| v.as_object().cloned())
            .collect(),
        _ => return Err("Expected a JSON object `{...}` or array `[{...}]`.".into()),
    };
    if docs.is_empty() {
        return Err("No JSON objects found to paste.".into());
    }

    if let ActiveBackend::Mongo(client) = &mut sess.backend {
        let db = client.resolve_db(schema, &sess.profile.database);
        for d in &mut docs {
            // Strip `_id` when duplicating/pasting so Mongo generates fresh ObjectIds without PK collision
            d.remove("_id");
        }
        let val_docs: Vec<serde_json::Value> =
            docs.into_iter().map(serde_json::Value::Object).collect();
        let count = val_docs.len();
        for chunk in val_docs.chunks(100) {
            client.run_command(
                &db,
                serde_json::json!({ "insert": table, "documents": chunk }),
            )?;
        }
        return Ok(format!(
            "Pasted {} document(s) into `{}.{}`.",
            count, db, table
        ));
    }

    let eng = sess.profile.engine;
    let qual = transfer::qualify_table(eng, schema, table);
    let mut inserted = 0usize;
    for doc in &docs {
        let mut cols = Vec::new();
        let mut vals = Vec::new();
        for (k, v) in doc {
            if k.eq_ignore_ascii_case("id") && v.is_number() {
                continue;
            }
            cols.push(eng.quote_ident(k));
            let cell = match v {
                serde_json::Value::Null => CellValue::Null,
                serde_json::Value::Bool(b) => CellValue::Bool(*b),
                serde_json::Value::Number(n) => {
                    if let Some(i) = n.as_i64() {
                        CellValue::Int(i)
                    } else {
                        CellValue::Float(n.as_f64().unwrap_or(0.0))
                    }
                }
                serde_json::Value::String(s) => CellValue::Text(s.clone()),
                other => CellValue::Text(other.to_string()),
            };
            vals.push(transfer::format_cell_sql_literal(&cell, eng));
        }
        if !cols.is_empty() {
            let stmt = format!(
                "INSERT INTO {} ({}) VALUES ({});",
                qual,
                cols.join(", "),
                vals.join(", ")
            );
            run_query_on_session(sess, &stmt).await?;
            inserted += 1;
        }
    }
    Ok(format!("Pasted {} row(s) into {}.", inserted, qual))
}

fn is_ddl_sql(sql: &str) -> bool {
    let up = sql.to_uppercase();
    up.contains("CREATE ") || up.contains("DROP ") || up.contains("ALTER ")
}

fn open_session_with_timeout(
    handle: &tokio::runtime::Handle,
    profile: &ConnectionProfile,
    timeout_secs: u64,
) -> Result<LiveSession, String> {
    let (tx, rx) = mpsc::channel();
    let prof = profile.clone();
    let h = handle.clone();
    thread::spawn(move || {
        let res = h.block_on(open_session(&prof));
        let _ = tx.send(res);
    });
    match rx.recv_timeout(Duration::from_secs(timeout_secs)) {
        Ok(res) => res,
        Err(mpsc::RecvTimeoutError::Timeout) => Err(format!(
            "Connection timed out after {}s connecting to {} ({}, SSL: {:?}). Verify host/port, VPN/VPC security group, SSH tunnel, or TLS settings.",
            timeout_secs,
            profile.summary_endpoint(),
            profile.engine.label(),
            profile.ssl_mode
        )),
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            Err("Connection worker thread terminated unexpectedly.".into())
        }
    }
}

fn introspect_session_with_timeout(
    handle: &tokio::runtime::Handle,
    mut sess: LiveSession,
    timeout_secs: u64,
) -> Result<(LiveSession, Result<SchemaGraph, String>), String> {
    let endpoint = sess.profile.summary_endpoint();
    let (tx, rx) = mpsc::channel();
    let h = handle.clone();
    thread::spawn(move || {
        let res = h.block_on(introspect_session(&mut sess));
        let _ = tx.send((sess, res));
    });
    match rx.recv_timeout(Duration::from_secs(timeout_secs)) {
        Ok(pair) => Ok(pair),
        Err(mpsc::RecvTimeoutError::Timeout) => Err(format!(
            "Connected to {}, but schema introspection timed out after {}s. Try specifying a Database name or checking network latency.",
            endpoint, timeout_secs
        )),
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            Err("Schema introspection worker thread terminated unexpectedly.".into())
        }
    }
}

async fn open_session(profile: &ConnectionProfile) -> Result<LiveSession, String> {
    let tunnel = if profile.ssh_tunnel.enabled && !profile.engine.is_file_based() {
        Some(open_ssh_tunnel(profile)?)
    } else {
        None
    };

    let host_override = tunnel.as_ref().map(|_| "127.0.0.1");
    let port_override = tunnel.as_ref().map(|t| t.local_port);

    let backend = if profile.auth.driver_mode == crate::models::DriverMode::Jdbc {
        ActiveBackend::Jdbc(Box::new(jdbc::JdbcSession::connect(profile)?))
    } else {
        match profile.engine {
            EngineKind::Sqlite => ActiveBackend::Sqlite(sqlite::open_sqlite(&profile.file_path)?),
            e if e.is_postgres_wire() => ActiveBackend::Postgres(
                postgres::connect_postgres(profile, host_override, port_override).await?,
            ),
            e if e.is_mysql_wire() => ActiveBackend::MySql(mysql::connect_mysql(
                profile,
                host_override,
                port_override,
            )?),
            e if e.is_tds_wire() => ActiveBackend::MsSql(Box::new(
                mssql::connect_mssql(profile, host_override, port_override).await?,
            )),
            EngineKind::ClickHouse => ActiveBackend::ClickHouse(
                clickhouse::ClickHouseClient::connect(profile, host_override, port_override).await?,
            ),
            EngineKind::Redis => ActiveBackend::Redis(Box::new(redis::RedisClient::connect(
                profile,
                host_override,
                port_override,
            )?)),
            e if e.is_mongo_wire() => ActiveBackend::Mongo(Box::new(mongo::MongoClient::connect(
                profile,
                host_override,
                port_override,
            )?)),
            e if e.is_elastic_wire() => ActiveBackend::Elasticsearch(
                elasticsearch::ElasticsearchClient::connect(profile, host_override, port_override)?,
            ),
            EngineKind::CouchDb => ActiveBackend::CouchDb(couchdb::CouchDbClient::connect(
                profile,
                host_override,
                port_override,
            )?),
            EngineKind::Cassandra => ActiveBackend::Cassandra(Box::new(
                cassandra::CassandraClient::connect(profile, host_override, port_override)?,
            )),
            EngineKind::DynamoDb => ActiveBackend::DynamoDb(dynamodb::DynamoDbClient::connect(
                profile,
                host_override,
                port_override,
            )?),
            EngineKind::Oracle => {
                let use_ords = profile.auth.driver_mode == crate::models::DriverMode::RestHttp
                    || (profile.auth.driver_mode == crate::models::DriverMode::Auto
                        && (!profile.auth.url_path_prefix.trim().is_empty()
                            || matches!(profile.port, 443 | 8443 | 8080 | 8081)
                                && profile.auth.oracle_connect_kind
                                    == crate::models::OracleConnectKind::ServiceName
                                && profile.auth.url_path_prefix.contains("ords")));
                if use_ords {
                    ActiveBackend::Extra(extra_engines::ExtraEngineClient::connect(
                        profile,
                        host_override,
                        port_override,
                    )?)
                } else {
                    ActiveBackend::Oracle(Box::new(
                        oracle::OracleSession::connect(profile, host_override, port_override)
                            .await?,
                    ))
                }
            }
            EngineKind::DuckDb
            | EngineKind::Trino
            | EngineKind::Neo4j
            | EngineKind::InfluxDb
            | EngineKind::Snowflake
            | EngineKind::BigQuery
            | EngineKind::Databricks => {
                ActiveBackend::Extra(extra_engines::ExtraEngineClient::connect(
                    profile,
                    host_override,
                    port_override,
                )?)
            }
            _ => unreachable!(),
        }
    };

    Ok(LiveSession {
        profile: profile.clone(),
        backend,
        _tunnel: tunnel,
    })
}

/// Fetches O(1) catalog/storage-engine row count and byte size for a single table or collection
/// without ever scanning live table data (NoSQLBooster / DataGrip / DBeaver style).
async fn fetch_single_table_stats(
    sess: &mut LiveSession,
    schema: &str,
    table: &str,
) -> (Option<i64>, Option<i64>) {
    match &mut sess.backend {
        ActiveBackend::Mongo(client) => {
            let db = if schema.is_empty() {
                sess.profile.database.as_str()
            } else {
                schema
            };
            client.collection_stats(db, table).unwrap_or((None, None))
        }
        ActiveBackend::Postgres(client) => {
            let sch = if schema.is_empty() { "public" } else { schema };
            client
                .query_opt(
                    "SELECT GREATEST(COALESCE(s.n_live_tup, 0), GREATEST(c.reltuples, 0)::bigint),
                            pg_total_relation_size(c.oid)::bigint
                     FROM pg_class c
                     JOIN pg_namespace n ON n.oid = c.relnamespace
                     LEFT JOIN pg_stat_user_tables s ON s.relid = c.oid
                     WHERE n.nspname = $1 AND c.relname = $2",
                    &[&sch, &table],
                )
                .await
                .ok()
                .flatten()
                .map(|r| (r.try_get::<_, i64>(0).ok(), r.try_get::<_, i64>(1).ok()))
                .unwrap_or((None, None))
        }
        ActiveBackend::MySql(conn) => {
            use ::mysql::prelude::Queryable;
            let sch = if schema.is_empty() {
                sess.profile.database.as_str()
            } else {
                schema
            };
            let sql = format!(
                "SELECT COALESCE(TABLE_ROWS, 0), COALESCE(DATA_LENGTH, 0) + COALESCE(INDEX_LENGTH, 0)
                 FROM information_schema.TABLES
                 WHERE TABLE_SCHEMA = '{}' AND TABLE_NAME = '{}'",
                sch.replace('\'', "''"),
                table.replace('\'', "''")
            );
            conn.query_first::<(i64, i64), _>(sql)
                .ok()
                .flatten()
                .map(|(r, b)| (Some(r), Some(b)))
                .unwrap_or((None, None))
        }
        ActiveBackend::MsSql(client) => {
            let sch = if schema.is_empty() { "dbo" } else { schema };
            let sql = format!(
                "SELECT CAST(SUM(CASE WHEN p.index_id IN (0, 1) THEN p.rows ELSE 0 END) AS BIGINT),
                        CAST(COALESCE(SUM(au.total_pages), 0) * 8192 AS BIGINT)
                 FROM sys.tables t
                 JOIN sys.schemas s ON t.schema_id = s.schema_id
                 JOIN sys.partitions p ON t.object_id = p.object_id
                 LEFT JOIN (
                     SELECT container_id, SUM(total_pages) AS total_pages
                     FROM sys.allocation_units
                     GROUP BY container_id
                 ) au ON p.partition_id = au.container_id
                 WHERE s.name = '{}' AND t.name = '{}'",
                sch.replace('\'', "''"),
                table.replace('\'', "''")
            );
            if let Ok(stream) = client.simple_query(sql).await {
                if let Ok(Some(row)) = stream.into_row().await {
                    return (row.get::<i64, _>(0), row.get::<i64, _>(1));
                }
            }
            (None, None)
        }
        ActiveBackend::ClickHouse(client) => {
            let db = if schema.is_empty() {
                sess.profile.database.as_str()
            } else {
                schema
            };
            let sql = format!(
                "SELECT total_rows, total_bytes FROM system.tables WHERE database = '{}' AND name = '{}'",
                db.replace('\'', "''"),
                table.replace('\'', "''")
            );
            if let Ok(res) = client.execute_query(&sql, None, None).await {
                if let Some(r) = res.rows.first() {
                    if r.len() >= 2 {
                        return (
                            r[0].as_f64().map(|n| n as i64),
                            r[1].as_f64().map(|n| n as i64),
                        );
                    }
                }
            }
            (None, None)
        }
        ActiveBackend::Oracle(client) => client.fetch_table_stats(schema, table).await,
        _ => (None, None),
    }
}

async fn introspect_session(sess: &mut LiveSession) -> Result<SchemaGraph, String> {
    let db_label = if sess.profile.database.is_empty() {
        sess.profile.summary_endpoint()
    } else {
        sess.profile.database.clone()
    };

    match &mut sess.backend {
        ActiveBackend::Sqlite(conn) => sqlite::introspect_sqlite(conn, &db_label),
        ActiveBackend::Postgres(client) => postgres::introspect_postgres(client, &db_label).await,
        ActiveBackend::MySql(conn) => mysql::introspect_mysql(conn, &sess.profile.database),
        ActiveBackend::MsSql(client) => mssql::introspect_mssql(client, &db_label).await,
        ActiveBackend::ClickHouse(client) => client.introspect().await,
        ActiveBackend::Redis(client) => client.introspect(),
        ActiveBackend::Mongo(client) => client.introspect(),
        ActiveBackend::Elasticsearch(client) => client.introspect(),
        ActiveBackend::CouchDb(client) => client.introspect(),
        ActiveBackend::Cassandra(client) => client.introspect(),
        ActiveBackend::DynamoDb(client) => client.introspect(),
        ActiveBackend::Oracle(client) => client.introspect().await,
        ActiveBackend::Jdbc(client) => client.introspect(),
        ActiveBackend::Extra(client) => client.introspect(),
    }
}

async fn run_query_on_session(sess: &mut LiveSession, sql: &str) -> Result<QueryResult, String> {
    let (src_schema, src_table) = detect_source_table(sql);
    match &mut sess.backend {
        ActiveBackend::Sqlite(conn) => sqlite::execute_sqlite_query(conn, sql, src_table),
        ActiveBackend::Postgres(client) => {
            postgres::execute_postgres_query(client, sql, src_schema, src_table).await
        }
        ActiveBackend::MySql(conn) => {
            mysql::execute_mysql_query(conn, sql, src_schema, src_table)
        }
        ActiveBackend::MsSql(client) => {
            mssql::execute_mssql_query(client, sql, src_schema, src_table).await
        }
        ActiveBackend::ClickHouse(client) => {
            client.execute_query(sql, src_schema, src_table).await
        }
        ActiveBackend::Redis(client) => client.execute_command(sql),
        ActiveBackend::Mongo(client) => client.execute_query(sql),
        ActiveBackend::Elasticsearch(client) => client.execute_query(sql),
        ActiveBackend::CouchDb(client) => client.execute_query(sql),
        ActiveBackend::Cassandra(client) => client.execute_cql(sql),
        ActiveBackend::DynamoDb(client) => client.execute_query(sql),
        ActiveBackend::Oracle(client) => client.execute_query(sql, src_schema, src_table).await,
        ActiveBackend::Jdbc(client) => client.execute_query(sql, src_schema, src_table),
        ActiveBackend::Extra(client) => client.execute_query(sql),
    }
}

async fn run_explain_on_session(sess: &mut LiveSession, sql: &str) -> Result<QueryResult, String> {
    let trimmed = sql.trim().trim_end_matches(';');
    match &mut sess.backend {
        ActiveBackend::MsSql(client) => {
            if let Ok(s) = client.simple_query("SET SHOWPLAN_TEXT ON").await {
                let _ = s.into_results().await;
            }
            let res = mssql::execute_mssql_query(client, trimmed, None, None).await;
            if let Ok(s) = client.simple_query("SET SHOWPLAN_TEXT OFF").await {
                let _ = s.into_results().await;
            }
            res
        }
        ActiveBackend::Redis(_)
        | ActiveBackend::Elasticsearch(_)
        | ActiveBackend::CouchDb(_)
        | ActiveBackend::Cassandra(_)
        | ActiveBackend::DynamoDb(_) => {
            Err("EXPLAIN plan preview is available for SQL engines and MongoDB/DocumentDB.".into())
        }
        ActiveBackend::Oracle(client) => {
            let _ = client.execute_query(&format!("EXPLAIN PLAN FOR {}", trimmed), None, None).await;
            client
                .execute_query(
                    "SELECT plan_table_output FROM TABLE(DBMS_XPLAN.DISPLAY())",
                    None,
                    None,
                )
                .await
        }
        ActiveBackend::Jdbc(client) => client.execute_query(&format!("EXPLAIN {}", trimmed), None, None),
        ActiveBackend::Extra(client) => match client.engine {
            EngineKind::DuckDb
            | EngineKind::Trino
            | EngineKind::Snowflake
            | EngineKind::Databricks => client.execute_query(&format!("EXPLAIN {}", trimmed)),
            EngineKind::Neo4j => client.execute_query(&format!("EXPLAIN {}", trimmed)),
            _ => Err("EXPLAIN is not supported for this HTTP engine.".into()),
        },
        ActiveBackend::Mongo(client) => {
            let sel = sql_to_nosql::parse_sql_select(trimmed)?;
            let filter = sql_to_nosql::to_mongo_filter(&sel.filters);
            let db = sel
                .schema
                .clone()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| {
                    if sess.profile.database.trim().is_empty() {
                        "admin".to_string()
                    } else {
                        sess.profile.database.clone()
                    }
                });
            let reply = client.run_command(
                &db,
                serde_json::json!({
                    "explain": {
                        "find": sel.collection,
                        "filter": filter
                    },
                    "verbosity": "queryPlanner"
                }),
            )?;
            Ok(sql_to_nosql::documents_to_query_result(
                &[reply],
                &[],
                0,
                sql.to_string(),
                Some(db),
                None,
                Some("MongoDB queryPlanner EXPLAIN".into()),
            ))
        }
        _ => {
            let explain_sql = match sess.profile.engine {
                EngineKind::Sqlite => format!("EXPLAIN QUERY PLAN {}", trimmed),
                EngineKind::ClickHouse => format!("EXPLAIN {}", trimmed),
                e if e.is_postgres_wire() || e.is_mysql_wire() => format!("EXPLAIN {}", trimmed),
                _ => trimmed.to_string(),
            };
            run_query_on_session(sess, &explain_sql).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connections::docker_dev_profiles;

    #[test]
    fn hard_connect_timeout_breaks_stalled_socket() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind blackhole");
        let port = listener.local_addr().unwrap().port();
        // Accept one connection and intentionally hold it open without responding
        let _server = std::thread::spawn(move || {
            if let Ok((_sock, _)) = listener.accept() {
                std::thread::sleep(Duration::from_secs(5));
            }
        });

        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        let mut prof = ConnectionProfile::new_default(EngineKind::DocumentDb);
        prof.host = "127.0.0.1".into();
        prof.port = port;
        prof.ssl_mode = crate::models::SslMode::Require;

        let started = Instant::now();
        let res = open_session_with_timeout(rt.handle(), &prof, 2);
        let elapsed = started.elapsed();
        let err = res.err().expect("expected timeout error on stalled socket");
        assert!(
            err.contains("timed out"),
            "expected clear timeout error message, got: {}",
            err
        );
        assert!(
            elapsed < Duration::from_secs(4),
            "hard timeout should abort quickly, took {:?}",
            elapsed
        );
    }

    #[test]
    fn read_only_guard_detects_mutating_statements() {
        assert!(!is_mutating_sql(
            "SELECT * FROM orders WHERE status = 'Delivered';"
        ));
        assert!(!is_mutating_sql(
            "-- drop table users\nSELECT id, name FROM users;"
        ));
        assert!(is_mutating_sql("DELETE FROM orders WHERE order_id = 1;"));
        assert!(is_mutating_sql(
            "UPDATE products SET unit_price = 99 WHERE product_id = 2;"
        ));
        assert!(is_mutating_sql("DROP TABLE customers;"));
    }

    #[test]
    fn detects_single_table_source_for_inline_editing() {
        let (s, t) = detect_source_table("SELECT * FROM public.orders LIMIT 100;");
        assert_eq!(s.as_deref(), Some("public"));
        assert_eq!(t.as_deref(), Some("orders"));

        let (s2, t2) = detect_source_table("SELECT * FROM \"products\" WHERE active = 1;");
        assert_eq!(s2, None);
        assert_eq!(t2.as_deref(), Some("products"));

        let (_, t3) = detect_source_table(
            "SELECT * FROM orders o JOIN customers c ON c.id = o.customer_id;",
        );
        assert_eq!(t3, None);
    }

    /// End-to-end live integration test against the real Docker Compose stack
    /// (`docker/docker-compose.yml`: PostgreSQL 16, MySQL 8.4, SQL Server 2022)
    /// verifying simultaneous connections, schema + FK + real index introspection, queries, and EXPLAIN!
    #[test]
    #[ignore]
    fn live_docker_all_three_engines() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");

        let profiles = docker_dev_profiles();

        rt.block_on(async {
            // Keep ALL THREE real sessions open simultaneously!
            let mut pg_sess = open_session(&profiles[0])
                .await
                .expect("connect Docker PostgreSQL 16");
            let mut my_sess = open_session(&profiles[1])
                .await
                .expect("connect Docker MySQL 8.4");
            let mut ms_sess = open_session(&profiles[2])
                .await
                .expect("connect Docker MSSQL 2022");

            // 1. PostgreSQL
            let pg_schema = introspect_session(&mut pg_sess)
                .await
                .expect("introspect Postgres");
            println!(
                "[Postgres] {} | {} tables/views | {} FKs | {} indexes",
                pg_schema.server_version,
                pg_schema.tables.len(),
                pg_schema.foreign_keys.len(),
                pg_schema.indexes.len()
            );
            assert!(pg_schema.tables.len() >= 4);
            assert!(pg_schema.foreign_keys.len() >= 3);
            assert!(pg_schema.indexes.len() >= 4, "expected real Postgres indexes");

            let res = run_query_on_session(
                &mut pg_sess,
                "SELECT full_name, salary, hired_on, metadata FROM employees ORDER BY employee_id LIMIT 3",
            )
            .await
            .expect("query Postgres");
            assert_eq!(res.rows.len(), 3);
            assert!(res.rows[0][1].as_f64().unwrap_or(0.0) > 100000.0);
            assert!(res.rows[0][3].display_text().contains("rust"));
            assert!(!run_explain_on_session(&mut pg_sess, "SELECT * FROM v_department_payroll")
                .await
                .expect("EXPLAIN Postgres")
                .rows
                .is_empty());

            // 2. MySQL
            let my_schema = introspect_session(&mut my_sess)
                .await
                .expect("introspect MySQL");
            println!(
                "[MySQL]    {} | {} tables/views | {} FKs | {} indexes",
                my_schema.server_version,
                my_schema.tables.len(),
                my_schema.foreign_keys.len(),
                my_schema.indexes.len()
            );
            assert!(my_schema.tables.len() >= 4);
            assert!(my_schema.foreign_keys.len() >= 2);
            assert!(my_schema.indexes.len() >= 4, "expected real MySQL indexes");

            let my_res = run_query_on_session(
                &mut my_sess,
                "SELECT code, city, total_units, inventory_value FROM v_warehouse_valuation",
            )
            .await
            .expect("query MySQL");
            assert_eq!(my_res.rows.len(), 4);
            assert!(!run_explain_on_session(&mut my_sess, "SELECT * FROM inventory_items")
                .await
                .expect("EXPLAIN MySQL")
                .rows
                .is_empty());

            // 3. MSSQL
            let ms_schema = introspect_session(&mut ms_sess)
                .await
                .expect("introspect MSSQL");
            println!(
                "[MSSQL]    {} | {} tables/views | {} FKs | {} indexes",
                ms_schema.server_version,
                ms_schema.tables.len(),
                ms_schema.foreign_keys.len(),
                ms_schema.indexes.len()
            );
            assert!(ms_schema.tables.len() >= 4);
            assert!(ms_schema.foreign_keys.len() >= 2);
            assert!(ms_schema.indexes.len() >= 4, "expected real MSSQL indexes");

            let ms_res = run_query_on_session(
                &mut ms_sess,
                "SELECT TOP 5 invoice_number, issued_date, amount_usd, status FROM dbo.invoices ORDER BY invoice_id",
            )
            .await
            .expect("query MSSQL");
            assert_eq!(ms_res.rows.len(), 5);
            assert_eq!(ms_res.rows[0][1].display_text(), "2026-08-05");
            assert!(!run_explain_on_session(&mut ms_sess, "SELECT * FROM dbo.v_region_sales")
                .await
                .expect("SHOWPLAN MSSQL")
                .rows
                .is_empty());
        });
    }

    #[test]
    #[ignore]
    fn live_docker_mongodb() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");

        let profiles = docker_dev_profiles();
        let mut mongo_prof = profiles
            .into_iter()
            .find(|p| p.engine == EngineKind::MongoDb)
            .expect("mongo docker profile");
        mongo_prof.database = "dataanvil_demo".into();

        rt.block_on(async {
            let mut mg_sess = open_session(&mongo_prof)
                .await
                .expect("connect Docker MongoDB 7");

            // Ensure demo seed documents match `docker/init-mongo.js` even if an earlier test mutated them
            let chk_orders = run_query_on_session(
                &mut mg_sess,
                "SELECT order_no FROM orders WHERE status = 'delivered' AND total_usd >= 1000;",
            )
            .await
            .expect("check mongo seed orders");
            if chk_orders.rows.len() != 2 {
                let _ = run_query_on_session(&mut mg_sess, "db.orders.deleteMany({})").await;
                let _ = paste_json_documents_on_session(
                    &mut mg_sess,
                    "dataanvil_demo",
                    "orders",
                    r#"[
                        {"order_no":"ORD-9001","customer_email":"maya.lin@acme.io","status":"delivered","total_usd":1299.0},
                        {"order_no":"ORD-9002","customer_email":"liam.patel@globex.dev","status":"processing","total_usd":598.0},
                        {"order_no":"ORD-9003","customer_email":"sofia@northstar.co","status":"delivered","total_usd":3490.0}
                    ]"#,
                )
                .await;
            }
            let chk_cust = run_query_on_session(
                &mut mg_sess,
                r#"db.customers.find({"tier": "Enterprise"})"#,
            )
            .await
            .expect("check mongo seed customers");
            if chk_cust.rows.len() != 2 {
                let _ = run_query_on_session(&mut mg_sess, "db.customers.deleteMany({})").await;
                let _ = paste_json_documents_on_session(
                    &mut mg_sess,
                    "dataanvil_demo",
                    "customers",
                    r#"[
                        {"customer_code":"CUST-1001","full_name":"Maya Lin","email":"maya.lin@acme.io","tier":"Enterprise","active":true,"ltv_usd":14850.5},
                        {"customer_code":"CUST-1002","full_name":"Liam Patel","email":"liam.patel@globex.dev","tier":"Pro","active":true,"ltv_usd":6420.0},
                        {"customer_code":"CUST-1003","full_name":"Sofia Alvarez","email":"sofia@northstar.co","tier":"Enterprise","active":true,"ltv_usd":22910.75}
                    ]"#,
                )
                .await;
            }

            let schema = introspect_session(&mut mg_sess)
                .await
                .expect("introspect MongoDB 7");
            println!(
                "[MongoDB]  {} | {} collections | {} indexes",
                schema.server_version,
                schema.tables.len(),
                schema.indexes.len()
            );
            assert!(schema.tables.len() >= 2, "expected customers & orders collections");
            assert!(schema.indexes.len() >= 4, "expected real MongoDB indexes");

            // 1. Test SQL-based querying on MongoDB!
            let sql_res = run_query_on_session(
                &mut mg_sess,
                "SELECT order_no, status, total_usd FROM orders WHERE status = 'delivered' AND total_usd >= 1000 ORDER BY total_usd DESC LIMIT 10;",
            )
            .await
            .expect("SQL query on MongoDB");
            assert_eq!(sql_res.rows.len(), 2);
            assert_eq!(sql_res.rows[0][0].display_text(), "ORD-9003");

            // 2. Test native Mongo shell `db.collection.find()`!
            let native_res = run_query_on_session(
                &mut mg_sess,
                r#"db.customers.find({"tier": "Enterprise"})"#,
            )
            .await
            .expect("native Mongo find");
            assert_eq!(native_res.rows.len(), 2);

            // 3. Test MongoDB EXPLAIN!
            let plan = run_explain_on_session(
                &mut mg_sess,
                "SELECT * FROM orders WHERE status = 'delivered'",
            )
            .await
            .expect("MongoDB EXPLAIN");
            assert!(!plan.rows.is_empty());
        });
    }

    #[test]
    #[ignore]
    fn live_docker_transfer_maintenance_and_users() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");

        let profiles = docker_dev_profiles();
        let pg_prof = profiles[0].clone();
        let my_prof = profiles[1].clone();

        rt.block_on(async {
            let mut sessions = HashMap::new();
            sessions.insert(
                pg_prof.id.clone(),
                open_session(&pg_prof).await.expect("connect PG"),
            );
            sessions.insert(
                my_prof.id.clone(),
                open_session(&my_prof).await.expect("connect MySQL"),
            );

            // 1. Cross-DB Copy WITH INDEXES: PostgreSQL -> MySQL (`departments` -> `pg_departments_copy`)
            let cross_spec = DataTransferSpec {
                source_conn_id: pg_prof.id.clone(),
                target_conn_id: my_prof.id.clone(),
                tables: vec![("public".into(), "departments".into())],
                target_schema: "dataanvil_demo".into(),
                target_prefix: "pg_".into(),
                target_suffix: "_copy".into(),
                create_if_missing: true,
                include_indexes: true,
                copy_data: true,
                custom_target_names: HashMap::new(),
                write_mode: TransferWriteMode::DropAndRecreate,
                row_limit_per_table: 0,
            };
            let rep = execute_data_transfer(&mut sessions, &cross_spec).await;
            println!("[Cross-DB PG->MySQL] {:?} | errors={:?}", rep.logs, rep.errors);
            assert!(rep.errors.is_empty(), "cross-DB errors: {:?}", rep.errors);
            assert_eq!(rep.tables_copied, 1);
            assert!(rep.rows_copied >= 3);

            // Clean up copied table via TableMaintenance::DropTable on MySQL
            let my_sess = sessions.get_mut(&my_prof.id).unwrap();
            execute_table_maintenance(
                my_sess,
                "dataanvil_demo",
                "pg_departments_copy",
                TableMaintenanceOp::DropTable,
            )
            .await
            .expect("drop copied table in MySQL");

            // 2. Intra-DB Copy + Clear + Truncate + Reset + Drop inside PostgreSQL
            let intra_spec = DataTransferSpec {
                source_conn_id: pg_prof.id.clone(),
                target_conn_id: pg_prof.id.clone(),
                tables: vec![("public".into(), "departments".into())],
                target_schema: "public".into(),
                target_prefix: String::new(),
                target_suffix: "_tmp_clone".into(),
                create_if_missing: true,
                include_indexes: true,
                copy_data: true,
                custom_target_names: HashMap::new(),
                write_mode: TransferWriteMode::DropAndRecreate,
                row_limit_per_table: 0,
            };
            let rep2 = execute_data_transfer(&mut sessions, &intra_spec).await;
            assert!(rep2.errors.is_empty(), "intra-DB errors: {:?}", rep2.errors);
            let pg_sess = sessions.get_mut(&pg_prof.id).unwrap();
            execute_table_maintenance(
                pg_sess,
                "public",
                "departments_tmp_clone",
                TableMaintenanceOp::ResetIdentity,
            )
            .await
            .expect("reset cloned table");
            execute_table_maintenance(
                pg_sess,
                "public",
                "departments_tmp_clone",
                TableMaintenanceOp::DropTable,
            )
            .await
            .expect("drop cloned table");

            // 3. Live User Management on PostgreSQL: List -> Create -> ChangePassword -> Drop
            let users_list = list_users_on_session(pg_sess).await.expect("list PG users");
            println!("[PG Users] {} role(s) found", users_list.len());
            assert!(!users_list.is_empty());

            let _ = manage_user_on_session(
                pg_sess,
                &UserManageOp::DropUser {
                    username: "df_test_ro".into(),
                    host: "%".into(),
                },
            )
            .await;
            manage_user_on_session(
                pg_sess,
                &UserManageOp::CreateUser {
                    username: "df_test_ro".into(),
                    host: "%".into(),
                    password: "TempUser123!".into(),
                    preset: UserPrivilegePreset::ReadOnly,
                },
            )
            .await
            .expect("create PG user");
            manage_user_on_session(
                pg_sess,
                &UserManageOp::ChangePassword {
                    username: "df_test_ro".into(),
                    host: "%".into(),
                    new_password: "TempUser456!".into(),
                },
            )
            .await
            .expect("change PG user password");
            manage_user_on_session(
                pg_sess,
                &UserManageOp::RevokeAll {
                    username: "df_test_ro".into(),
                    host: "%".into(),
                },
            )
            .await
            .expect("revoke PG user");
            manage_user_on_session(
                pg_sess,
                &UserManageOp::DropUser {
                    username: "df_test_ro".into(),
                    host: "%".into(),
                },
            )
            .await
            .expect("drop PG user");
        });
    }

    #[test]
    #[ignore]
    fn live_docker_pro_suite() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");

        let profiles = docker_dev_profiles();
        let pg_prof = profiles[0].clone();
        let my_prof = profiles[1].clone();
        let ms_prof = profiles[2].clone();
        let mg_prof = profiles[3].clone();

        rt.block_on(async {
            let mut sessions = HashMap::new();
            sessions.insert(pg_prof.id.clone(), open_session(&pg_prof).await.expect("PG"));
            sessions.insert(my_prof.id.clone(), open_session(&my_prof).await.expect("MySQL"));
            sessions.insert(ms_prof.id.clone(), open_session(&ms_prof).await.expect("MSSQL"));
            sessions.insert(mg_prof.id.clone(), open_session(&mg_prof).await.expect("Mongo"));

            // 1. Live Server Monitor across all 4 engines!
            for cid in [&pg_prof.id, &my_prof.id, &ms_prof.id, &mg_prof.id] {
                let snap = load_server_monitor(sessions.get_mut(cid).unwrap())
                    .await
                    .expect("server monitor");
                println!(
                    "[Monitor] {} | metrics={} sessions={} tables={}",
                    snap.engine_label,
                    snap.metrics.len(),
                    snap.sessions.len(),
                    snap.table_sizes.len()
                );
                assert!(!snap.metrics.is_empty());
            }

            // 2. Live Schema Diff (PG vs MySQL)
            let pg_sch = introspect_session(sessions.get_mut(&pg_prof.id).unwrap())
                .await
                .unwrap();
            let my_sch = introspect_session(sessions.get_mut(&my_prof.id).unwrap())
                .await
                .unwrap();
            let sdiff = diff::compare_schemas("PG", &pg_sch, "MySQL", &my_sch, EngineKind::MySql);
            assert!(!sdiff.tables.is_empty());
            assert!(sdiff.migration_sql.contains("CREATE TABLE"));

            // 3. Visual Table Designer (Create + Index) -> Mock Data Generator -> Backup Dump -> Drop -> Restore!
            let pg_sess = sessions.get_mut(&pg_prof.id).unwrap();
            let _ = execute_table_maintenance(
                pg_sess,
                "public",
                "df_pro_test",
                TableMaintenanceOp::DropTable,
            )
            .await;

            let mut draft = designer::draft_new_table(
                pg_prof.id.clone(),
                EngineKind::Postgres,
                "public".into(),
            );
            draft.table_name = "df_pro_test".into();
            draft.indexes.push(crate::models::DesignerIndex {
                existing: false,
                name: "idx_df_pro_test_name".into(),
                columns: "name".into(),
                is_unique: false,
                drop_marked: false,
            });
            execute_designer_draft(pg_sess, &draft)
                .await
                .expect("apply designer DDL");

            let updated_sch = introspect_session(pg_sess).await.unwrap();
            let tmeta = updated_sch
                .tables
                .iter()
                .find(|t| t.name == "df_pro_test")
                .expect("df_pro_test created")
                .clone();
            let mock_rules = datagen::build_default_mock_rules(&tmeta, &[], &updated_sch.indexes);
            let mock_rep = execute_mock_data(
                &mut sessions,
                &MockGenSpec {
                    conn_id: pg_prof.id.clone(),
                    schema: "public".into(),
                    table: "df_pro_test".into(),
                    row_count: 5,
                    rules: mock_rules,
                },
            )
            .await;
            assert!(mock_rep.error.is_none(), "mock error: {:?}", mock_rep.error);
            assert_eq!(mock_rep.rows_inserted, 5);

            // 4. Backup SQL dump -> Drop -> Restore -> Verify 5 rows restored!
            let tmp_sql = std::env::temp_dir().join("dataanvil_live_pro_backup.sql");
            let b_rep = execute_backup(
                &mut sessions,
                &BackupSpec {
                    source_conn_id: pg_prof.id.clone(),
                    tables: vec![("public".into(), "df_pro_test".into())],
                    include_schema: true,
                    include_data: true,
                    include_indexes: true,
                    format: BackupFormat::SqlDump,
                    output_path: tmp_sql.to_string_lossy().to_string(),
                },
            )
            .await;
            assert!(b_rep.errors.is_empty(), "backup errors: {:?}", b_rep.errors);
            assert_eq!(b_rep.rows_dumped, 5);

            execute_table_maintenance(
                sessions.get_mut(&pg_prof.id).unwrap(),
                "public",
                "df_pro_test",
                TableMaintenanceOp::DropTable,
            )
            .await
            .expect("drop before restore");

            let r_rep = execute_restore(
                &mut sessions,
                &RestoreSpec {
                    target_conn_id: pg_prof.id.clone(),
                    input_path: tmp_sql.to_string_lossy().to_string(),
                    stop_on_error: true,
                },
            )
            .await;
            assert!(r_rep.errors.is_empty(), "restore errors: {:?}", r_rep.errors);
            let verify_res = run_script_or_query_on_session(
                sessions.get_mut(&pg_prof.id).unwrap(),
                "SELECT COUNT(*) FROM public.df_pro_test; SELECT * FROM public.df_pro_test LIMIT 5;",
            )
            .await
            .expect("multi-statement verify");
            assert_eq!(verify_res.rows.len(), 5);

            // Clean up
            let _ = execute_table_maintenance(
                sessions.get_mut(&pg_prof.id).unwrap(),
                "public",
                "df_pro_test",
                TableMaintenanceOp::DropTable,
            )
            .await;
            let _ = std::fs::remove_file(&tmp_sql);

            // 5. Exhaustive Mock Data Generator test across real tables on SQLite, Postgres, MySQL, MSSQL & MongoDB!
            let tmp_sq = std::env::temp_dir().join("dataanvil_mock_all_tables.sqlite");
            sqlite::create_sample_database(&tmp_sq).expect("create sample sqlite");
            let mut sq_prof = ConnectionProfile::new_default(EngineKind::Sqlite);
            sq_prof.id = "tmp_sq_mock".into();
            sq_prof.file_path = tmp_sq.to_string_lossy().to_string();
            sessions.insert(
                sq_prof.id.clone(),
                open_session(&sq_prof).await.expect("open sample sqlite"),
            );
            let sq_sch = introspect_session(sessions.get_mut(&sq_prof.id).unwrap())
                .await
                .unwrap();
            for tbl in sq_sch.tables.iter().filter(|t| !t.is_view) {
                let rules = datagen::build_default_mock_rules(tbl, &sq_sch.foreign_keys, &sq_sch.indexes);
                let rep = execute_mock_data(
                    &mut sessions,
                    &MockGenSpec {
                        conn_id: sq_prof.id.clone(),
                        schema: tbl.schema.clone(),
                        table: tbl.name.clone(),
                        row_count: 5,
                        rules,
                    },
                )
                .await;
                assert!(
                    rep.error.is_none(),
                    "SQLite mock failed on `{}`: {:?}",
                    tbl.name,
                    rep.error
                );
                assert_eq!(rep.rows_inserted, 5);
            }
            sessions.remove(&sq_prof.id);
            let _ = std::fs::remove_file(&tmp_sq);

            // Test real tables on Postgres (employees with FK+UNIQUE), MySQL (suppliers DECIMAL(3,2)+inventory_items FK+UNIQUE), MSSQL (invoices IDENTITY+FK), MongoDB (customers+orders UNIQUE)!
            for (cid, tbl_name) in [
                (&pg_prof.id, "departments"),
                (&pg_prof.id, "employees"),
                (&my_prof.id, "warehouses"),
                (&my_prof.id, "suppliers"),
                (&my_prof.id, "inventory_items"),
                (&ms_prof.id, "invoices"),
                (&mg_prof.id, "customers"),
                (&mg_prof.id, "orders"),
            ] {
                let sch = introspect_session(sessions.get_mut(cid).unwrap())
                    .await
                    .unwrap();
                let tbl = sch
                    .tables
                    .iter()
                    .find(|t| t.name.eq_ignore_ascii_case(tbl_name))
                    .unwrap_or_else(|| panic!("table {} not found", tbl_name))
                    .clone();
                let rules = datagen::build_default_mock_rules(&tbl, &sch.foreign_keys, &sch.indexes);
                let rep = execute_mock_data(
                    &mut sessions,
                    &MockGenSpec {
                        conn_id: cid.clone(),
                        schema: tbl.schema.clone(),
                        table: tbl.name.clone(),
                        row_count: 3,
                        rules,
                    },
                )
                .await;
                assert!(
                    rep.error.is_none(),
                    "Mock failed on {} / `{}`: {:?}",
                    cid,
                    tbl_name,
                    rep.error
                );
                assert_eq!(rep.rows_inserted, 3);
            }

            // Clean up inserted mock rows from Docker demo DBs so demo data stays tidy
            let _ = run_query_on_session(
                sessions.get_mut(&pg_prof.id).unwrap(),
                "DELETE FROM employees WHERE email LIKE '%@example.io'; DELETE FROM departments WHERE name LIKE '%#%';",
            )
            .await;
            let _ = run_query_on_session(
                sessions.get_mut(&my_prof.id).unwrap(),
                "DELETE FROM inventory_items WHERE sku LIKE 'SKU-%'; DELETE FROM suppliers WHERE company_name LIKE '%#%' OR rating < 4.7; DELETE FROM warehouses WHERE code LIKE 'COD-%';",
            )
            .await;
            let _ = run_query_on_session(
                sessions.get_mut(&ms_prof.id).unwrap(),
                "DELETE FROM dbo.invoices WHERE invoice_number NOT LIKE 'INV-2026-%';",
            )
            .await;
            if let ActiveBackend::Mongo(client) = &mut sessions.get_mut(&mg_prof.id).unwrap().backend {
                let _ = client.run_command(
                    "dataanvil_demo",
                    serde_json::json!({ "delete": "customers", "deletes": [{ "q": { "email": { "$regex": "@example\\.io$" } }, "limit": 0 }] }),
                );
                let _ = client.run_command(
                    "dataanvil_demo",
                    serde_json::json!({ "delete": "orders", "deletes": [{ "q": { "order_no": { "$regex": "^ORD-[0-9]{5}-" } }, "limit": 0 }] }),
                );
            }
        });
    }

    #[test]
    #[ignore = "Requires running Docker Redis 7 container from docker/docker-compose.yml"]
    fn live_docker_redis() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut rd_prof = ConnectionProfile::new_default(EngineKind::Redis);
            rd_prof.host = "127.0.0.1".into();
            rd_prof.port = 6379;
            rd_prof.database = "0".into();
            rd_prof.ssl_mode = crate::models::SslMode::Disable;
            rd_prof.auth.mode = crate::models::AuthMode::None;

            let mut sess = open_session(&rd_prof).await.expect("connect redis");
            let set_res = run_query_on_session(&mut sess, "SET dataanvil:v1:smoke ok_v1")
                .await
                .expect("redis SET");
            assert!(!set_res.rows.is_empty());

            let get_res = run_query_on_session(&mut sess, "GET dataanvil:v1:smoke")
                .await
                .expect("redis GET");
            assert_eq!(get_res.rows.len(), 1);
            assert!(format!("{:?}", get_res.rows[0]).contains("ok_v1"));

            let sch = introspect_session(&mut sess).await.expect("redis introspect");
            println!(
                "[Redis]    {} | {} key entries",
                sch.server_version,
                sch.tables.len()
            );
            assert!(sch.server_version.to_lowercase().contains("redis"));

            let _ = run_query_on_session(&mut sess, "DEL dataanvil:v1:smoke").await;
        });
    }

    /// Comprehensive live multi-database & multi-schema verification across real Docker servers:
    /// - AWS DocumentDB / MongoDB 7 (multiple databases, same collection name across DBs, empty DB field, stale DB fallback, cross-DB SQL & EXPLAIN)
    /// - PostgreSQL 16 (multiple schemas + multiple databases)
    /// - MySQL 8.4 (multiple databases with empty DB field + cross-DB queries)
    /// - SQL Server 2022 (multiple schemas + multiple databases)
    /// - Redis 7 (multiple keyspace namespaces)
    #[test]
    #[ignore = "Requires running Docker Compose stack from docker/docker-compose.yml"]
    fn live_docker_multi_db_and_schema_audit() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");

        let profiles = docker_dev_profiles();
        let pg_prof = profiles[0].clone();
        let ms_prof = profiles[2].clone();

        rt.block_on(async {
            // ==================== 1. AWS DocumentDB / MongoDB 7 (Multi-DB) ====================
            let mut docdb_seed = ConnectionProfile::new_default(EngineKind::DocumentDb);
            docdb_seed.host = "127.0.0.1".into();
            docdb_seed.port = 27019;
            docdb_seed.database = String::new(); // default empty!
            docdb_seed.username = "forge".into();
            docdb_seed.password = "ForgePass123!".into();
            docdb_seed.ssl_mode = crate::models::SslMode::Disable;

            let mut docdb_sess = open_session(&docdb_seed)
                .await
                .expect("connect DocumentDB/Mongo with empty database");

            // Seed 2 extra databases (`analytics_db` and `billing_db`, including colliding `customers` collection)
            if let ActiveBackend::Mongo(client) = &mut docdb_sess.backend {
                let _ = client.run_command("analytics_db", serde_json::json!({ "dropDatabase": 1 }));
                let _ = client.run_command("billing_db", serde_json::json!({ "dropDatabase": 1 }));
                client
                    .run_command(
                        "analytics_db",
                        serde_json::json!({
                            "insert": "events",
                            "documents": [
                                { "event": "signup", "region": "us-east-1", "latency_ms": 42 },
                                { "event": "checkout", "region": "eu-west-1", "latency_ms": 88 }
                            ]
                        }),
                    )
                    .expect("seed analytics_db.events");
                client
                    .run_command(
                        "billing_db",
                        serde_json::json!({
                            "insert": "invoices",
                            "documents": [
                                { "invoice_no": "INV-100", "amount": 499.0, "paid": true }
                            ]
                        }),
                    )
                    .expect("seed billing_db.invoices");
                client
                    .run_command(
                        "billing_db",
                        serde_json::json!({
                            "insert": "customers",
                            "documents": [
                                { "acct_code": "BILL-999", "plan": "Enterprise" }
                            ]
                        }),
                    )
                    .expect("seed billing_db.customers");
            }

            // Introspect with empty database -> MUST discover all 3 databases & their collections!
            let doc_schema = introspect_session(&mut docdb_sess)
                .await
                .expect("introspect multi-DB DocumentDB/Mongo");
            println!(
                "[DocDB/Mongo Multi-DB] {} | dbs={:?} | collections={}",
                doc_schema.server_version,
                doc_schema.databases,
                doc_schema.tables.len()
            );
            assert!(doc_schema.databases.contains(&"dataanvil_demo".to_string()));
            assert!(doc_schema.databases.contains(&"analytics_db".to_string()));
            assert!(doc_schema.databases.contains(&"billing_db".to_string()));
            assert!(doc_schema
                .tables
                .iter()
                .any(|t| t.schema == "analytics_db" && t.name == "events"));
            assert!(doc_schema
                .tables
                .iter()
                .any(|t| t.schema == "billing_db" && t.name == "invoices"));
            assert!(doc_schema
                .tables
                .iter()
                .any(|t| t.schema == "billing_db" && t.name == "customers"));
            assert!(doc_schema
                .tables
                .iter()
                .any(|t| t.schema == "dataanvil_demo" && t.name == "customers"));

            // Query each database via qualified SQL SELECT!
            let ev_res = run_query_on_session(
                &mut docdb_sess,
                "SELECT event, region FROM \"analytics_db\".\"events\" WHERE region = 'us-east-1' LIMIT 10;",
            )
            .await
            .expect("query analytics_db.events");
            assert_eq!(ev_res.rows.len(), 1);
            assert_eq!(ev_res.rows[0][0].display_text(), "signup");

            let bill_cust = run_query_on_session(
                &mut docdb_sess,
                "SELECT acct_code, plan FROM \"billing_db\".\"customers\" LIMIT 10;",
            )
            .await
            .expect("query billing_db.customers");
            assert_eq!(bill_cust.rows.len(), 1);
            assert_eq!(bill_cust.rows[0][0].display_text(), "BILL-999");

            // Studio 3T Visual Mongo Query Bar cross-DB `$db` routing (Filter + Project + Sort + Limit)!
            let visual_mongo_cmd = mongo::build_mongo_find_command(
                "billing_db",
                "customers",
                r#"{"acct_code": "BILL-999"}"#,
                r#"{"acct_code": 1, "plan": 1}"#,
                r#"{"_id": -1}"#,
                50,
            )
            .expect("build visual mongo command");
            let visual_mongo_res = run_query_on_session(&mut docdb_sess, &visual_mongo_cmd)
                .await
                .expect("execute visual mongo query bar command on billing_db");
            assert_eq!(visual_mongo_res.rows.len(), 1);
            assert_eq!(visual_mongo_res.source_schema.as_deref(), Some("billing_db"));
            assert_eq!(visual_mongo_res.source_table.as_deref(), Some("customers"));

            // SHOW DATABASES + USE + SHOW COLLECTIONS + cross-DB EXPLAIN
            let show_dbs = run_query_on_session(&mut docdb_sess, "SHOW DATABASES")
                .await
                .expect("SHOW DATABASES");
            assert!(show_dbs.rows.len() >= 3);
            let _ = run_query_on_session(&mut docdb_sess, "USE analytics_db")
                .await
                .expect("USE analytics_db");
            let show_colls = run_query_on_session(&mut docdb_sess, "SHOW COLLECTIONS")
                .await
                .expect("SHOW COLLECTIONS");
            assert!(!show_colls.rows.is_empty());
            let exp = run_explain_on_session(
                &mut docdb_sess,
                "SELECT * FROM \"analytics_db\".\"events\" WHERE region = 'us-east-1'",
            )
            .await
            .expect("cross-DB Mongo EXPLAIN");
            assert!(!exp.rows.is_empty());

            // Stale/wrong explicit DB name fallback -> MUST still discover real databases!
            let mut stale_prof = docdb_seed.clone();
            stale_prof.database = "nonexistent_stale_db".into();
            let mut stale_sess = open_session(&stale_prof)
                .await
                .expect("connect with stale DB");
            let stale_schema = introspect_session(&mut stale_sess)
                .await
                .expect("introspect with stale DB fallback");
            assert!(stale_schema.databases.contains(&"analytics_db".to_string()));
            assert!(stale_schema
                .tables
                .iter()
                .any(|t| t.schema == "analytics_db" && t.name == "events"));

            // Clean up extra Mongo DBs
            if let ActiveBackend::Mongo(client) = &mut docdb_sess.backend {
                let _ = client.run_command("analytics_db", serde_json::json!({ "dropDatabase": 1 }));
                let _ = client.run_command("billing_db", serde_json::json!({ "dropDatabase": 1 }));
            }

            // ==================== 2. PostgreSQL 16 (Multi-Schema + Multi-DB) ====================
            let mut pg_sess = open_session(&pg_prof).await.expect("connect PG");
            let _ = run_query_on_session(&mut pg_sess, "CREATE SCHEMA IF NOT EXISTS hr").await;
            let _ = run_query_on_session(&mut pg_sess, "CREATE SCHEMA IF NOT EXISTS finance").await;
            let _ = run_query_on_session(&mut pg_sess, "CREATE SCHEMA IF NOT EXISTS empty_stage").await;
            let _ = run_query_on_session(
                &mut pg_sess,
                "CREATE TABLE IF NOT EXISTS hr.reviews (review_id SERIAL PRIMARY KEY, score INT NOT NULL)",
            )
            .await;
            let _ = run_query_on_session(
                &mut pg_sess,
                "CREATE TABLE IF NOT EXISTS finance.ledgers (ledger_id SERIAL PRIMARY KEY, code TEXT NOT NULL)",
            )
            .await;
            let _ = run_query_on_session(&mut pg_sess, "INSERT INTO hr.reviews (score) VALUES (5)").await;
            let _ = run_query_on_session(&mut pg_sess, "INSERT INTO finance.ledgers (code) VALUES ('GL-100')").await;
            let _ = run_query_on_session(&mut pg_sess, "CREATE DATABASE analytics_pg").await;

            let pg_schema = introspect_session(&mut pg_sess).await.expect("introspect PG multi-schema");
            println!(
                "[Postgres Multi-Schema] {} | dbs={:?} | schemas={:?} | tables={}",
                pg_schema.server_version,
                pg_schema.databases,
                pg_schema.schemas,
                pg_schema.tables.len()
            );
            assert!(pg_schema.databases.contains(&"dataanvil_demo".to_string()));
            assert!(pg_schema.databases.contains(&"analytics_pg".to_string()));
            assert!(pg_schema.schemas.contains(&"public".to_string()));
            assert!(pg_schema.schemas.contains(&"hr".to_string()));
            assert!(pg_schema.schemas.contains(&"finance".to_string()));
            assert!(pg_schema.schemas.contains(&"empty_stage".to_string()));
            assert!(pg_schema.tables.iter().any(|t| t.schema == "public"));
            assert!(pg_schema.tables.iter().any(|t| t.schema == "hr" && t.name == "reviews"));
            assert!(pg_schema.tables.iter().any(|t| t.schema == "finance" && t.name == "ledgers"));

            // Also verify blank-database PostgreSQL connection discovers ALL databases cleanly!
            let mut pg_all = pg_prof.clone();
            pg_all.database = String::new();
            let mut pg_all_sess = open_session(&pg_all).await.expect("connect PG with blank database");
            let pg_all_schema = introspect_session(&mut pg_all_sess)
                .await
                .expect("introspect PG blank database");
            assert!(pg_all_schema.databases.contains(&"dataanvil_demo".to_string()));
            assert!(pg_all_schema.databases.contains(&"analytics_pg".to_string()));
            assert!(pg_all_schema.schemas.contains(&"public".to_string()));
            drop(pg_all_sess);

            let hr_q = run_query_on_session(&mut pg_sess, "SELECT score FROM \"hr\".\"reviews\" LIMIT 1;")
                .await
                .expect("query hr.reviews");
            assert_eq!(hr_q.rows.len(), 1);

            // Cleanup PG extras
            let _ = run_query_on_session(&mut pg_sess, "DROP SCHEMA IF EXISTS hr CASCADE").await;
            let _ = run_query_on_session(&mut pg_sess, "DROP SCHEMA IF EXISTS finance CASCADE").await;
            let _ = run_query_on_session(&mut pg_sess, "DROP SCHEMA IF EXISTS empty_stage CASCADE").await;
            let _ = run_query_on_session(&mut pg_sess, "DROP DATABASE IF EXISTS analytics_pg").await;

            // ==================== 3. MySQL 8.4 (Multi-DB with empty database) ====================
            let mut my_root = ConnectionProfile::new_default(EngineKind::MySql);
            my_root.host = "127.0.0.1".into();
            my_root.port = 3309;
            my_root.database = String::new(); // multi-DB mode!
            my_root.username = "root".into();
            my_root.password = "ForgePass123!".into();
            my_root.ssl_mode = crate::models::SslMode::Prefer;

            let mut my_sess = open_session(&my_root).await.expect("connect MySQL root multi-DB");
            let _ = run_query_on_session(&mut my_sess, "CREATE DATABASE IF NOT EXISTS reporting_db").await;
            let _ = run_query_on_session(&mut my_sess, "CREATE DATABASE IF NOT EXISTS archive_db").await;
            let _ = run_query_on_session(
                &mut my_sess,
                "CREATE TABLE IF NOT EXISTS reporting_db.kpi_snapshots (id INT PRIMARY KEY, metric VARCHAR(64))",
            )
            .await;
            let _ = run_query_on_session(
                &mut my_sess,
                "CREATE TABLE IF NOT EXISTS archive_db.kpi_snapshots (id INT PRIMARY KEY, archived_at VARCHAR(32))",
            )
            .await;
            let _ = run_query_on_session(
                &mut my_sess,
                "REPLACE INTO reporting_db.kpi_snapshots VALUES (1, 'MRR')",
            )
            .await;
            let _ = run_query_on_session(
                &mut my_sess,
                "REPLACE INTO archive_db.kpi_snapshots VALUES (1, '2026-01-01')",
            )
            .await;

            let my_schema = introspect_session(&mut my_sess).await.expect("introspect MySQL multi-DB");
            println!(
                "[MySQL Multi-DB] {} | dbs={:?} | tables={}",
                my_schema.server_version,
                my_schema.databases,
                my_schema.tables.len()
            );
            assert!(my_schema.databases.contains(&"dataanvil_demo".to_string()));
            assert!(my_schema.databases.contains(&"reporting_db".to_string()));
            assert!(my_schema.databases.contains(&"archive_db".to_string()));
            assert!(my_schema
                .tables
                .iter()
                .any(|t| t.schema == "reporting_db" && t.name == "kpi_snapshots"));
            assert!(my_schema
                .tables
                .iter()
                .any(|t| t.schema == "archive_db" && t.name == "kpi_snapshots"));

            let rpt_q = run_query_on_session(
                &mut my_sess,
                "SELECT metric FROM `reporting_db`.`kpi_snapshots` LIMIT 1;",
            )
            .await
            .expect("query reporting_db.kpi_snapshots");
            assert_eq!(rpt_q.rows[0][0].display_text(), "MRR");

            // Cleanup MySQL extras
            let _ = run_query_on_session(&mut my_sess, "DROP DATABASE IF EXISTS reporting_db").await;
            let _ = run_query_on_session(&mut my_sess, "DROP DATABASE IF EXISTS archive_db").await;

            // ==================== 4. SQL Server 2022 (Multi-Schema + Multi-DB) ====================
            let mut ms_sess = open_session(&ms_prof).await.expect("connect MSSQL");
            let _ = run_query_on_session(
                &mut ms_sess,
                "IF NOT EXISTS (SELECT * FROM sys.schemas WHERE name = 'sales') EXEC('CREATE SCHEMA sales')",
            )
            .await;
            let _ = run_query_on_session(
                &mut ms_sess,
                "IF NOT EXISTS (SELECT * FROM sys.schemas WHERE name = 'ops') EXEC('CREATE SCHEMA ops')",
            )
            .await;
            let _ = run_query_on_session(
                &mut ms_sess,
                "IF OBJECT_ID('sales.quotas', 'U') IS NULL CREATE TABLE sales.quotas (quota_id INT PRIMARY KEY, target_usd INT)",
            )
            .await;
            let _ = run_query_on_session(
                &mut ms_sess,
                "IF OBJECT_ID('ops.shipments', 'U') IS NULL CREATE TABLE ops.shipments (ship_id INT PRIMARY KEY, carrier NVARCHAR(32))",
            )
            .await;
            let _ = run_query_on_session(
                &mut ms_sess,
                "IF DB_ID('reporting_mssql') IS NULL CREATE DATABASE reporting_mssql",
            )
            .await;

            let ms_schema = introspect_session(&mut ms_sess).await.expect("introspect MSSQL multi-schema");
            println!(
                "[MSSQL Multi-Schema] {} | dbs={:?} | tables={}",
                ms_schema.server_version,
                ms_schema.databases,
                ms_schema.tables.len()
            );
            assert!(ms_schema.databases.contains(&"dataanvil_demo".to_string()));
            assert!(ms_schema.databases.contains(&"reporting_mssql".to_string()));
            assert!(ms_schema.schemas.contains(&"dbo".to_string()));
            assert!(ms_schema.schemas.contains(&"sales".to_string()));
            assert!(ms_schema.schemas.contains(&"ops".to_string()));
            assert!(ms_schema.tables.iter().any(|t| t.schema == "dbo"));
            assert!(ms_schema.tables.iter().any(|t| t.schema == "sales" && t.name == "quotas"));
            assert!(ms_schema.tables.iter().any(|t| t.schema == "ops" && t.name == "shipments"));

            // Cleanup MSSQL extras
            let _ = run_query_on_session(&mut ms_sess, "DROP TABLE IF EXISTS sales.quotas").await;
            let _ = run_query_on_session(&mut ms_sess, "DROP TABLE IF EXISTS ops.shipments").await;
            let _ = run_query_on_session(&mut ms_sess, "DROP SCHEMA IF EXISTS sales").await;
            let _ = run_query_on_session(&mut ms_sess, "DROP SCHEMA IF EXISTS ops").await;
            let _ = run_query_on_session(&mut ms_sess, "DROP DATABASE IF EXISTS reporting_mssql").await;

            // ==================== 5. Redis 7 (Multi-Namespace) ====================
            let mut rd_prof = ConnectionProfile::new_default(EngineKind::Redis);
            rd_prof.host = "127.0.0.1".into();
            rd_prof.port = 6379;
            rd_prof.database = "0".into();
            rd_prof.ssl_mode = crate::models::SslMode::Disable;
            rd_prof.auth.mode = crate::models::AuthMode::None;

            let mut rd_sess = open_session(&rd_prof).await.expect("connect Redis");
            let _ = run_query_on_session(&mut rd_sess, "SET session:u1 alice").await;
            let _ = run_query_on_session(&mut rd_sess, "SET cache:p1 laptop").await;
            let rd_schema = introspect_session(&mut rd_sess).await.expect("introspect Redis");
            println!(
                "[Redis] {} | namespaces={}",
                rd_schema.server_version,
                rd_schema.tables.len()
            );
            assert!(rd_schema.tables.iter().any(|t| t.name == "session"));
            assert!(rd_schema.tables.iter().any(|t| t.name == "cache"));
            let sess_q = run_query_on_session(&mut rd_sess, "SELECT * FROM \"session\" LIMIT 10;")
                .await
                .expect("query Redis session namespace");
            assert!(
                sess_q
                    .rows
                    .iter()
                    .any(|r| r[0].display_text() == "session:u1"),
                "expected session:u1 in Redis session namespace"
            );
            let _ = run_query_on_session(&mut rd_sess, "DEL session:u1").await;
            let _ = run_query_on_session(&mut rd_sess, "DEL cache:p1").await;
        });
    }

    /// Live Docker verification of Studio 3T Multi-Object Copy & Paste (Same-DB `_copy`, Structure-Only,
    /// Cross-DB & Cross-Engine Postgres -> MongoDB), Paste JSON Documents, Server Variables, and Create/Drop DB!
    #[test]
    #[ignore]
    fn live_docker_multi_object_paste_json_and_server_admin() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();

        rt.block_on(async {
            let mut pg_prof = ConnectionProfile::new_default(EngineKind::Postgres);
            pg_prof.host = "127.0.0.1".into();
            pg_prof.port = 5439;
            pg_prof.database = "dataanvil_demo".into();
            pg_prof.username = "forge".into();
            pg_prof.password = "ForgePass123!".into();
            pg_prof.ssl_mode = crate::models::SslMode::Disable;

            let mut mg_prof = ConnectionProfile::new_default(EngineKind::MongoDb);
            mg_prof.host = "127.0.0.1".into();
            mg_prof.port = 27019;
            mg_prof.database = "dataanvil_demo".into();
            mg_prof.username = "forge".into();
            mg_prof.password = "ForgePass123!".into();
            mg_prof.ssl_mode = crate::models::SslMode::Disable;

            let mut sessions = HashMap::new();
            sessions.insert("pg".to_string(), open_session(&pg_prof).await.expect("pg"));
            sessions.insert("mg".to_string(), open_session(&mg_prof).await.expect("mg"));

            // 1. Server Variables on Postgres & MongoDB
            let pg_vars = load_server_variables(sessions.get_mut("pg").unwrap())
                .await
                .expect("pg server vars");
            assert!(pg_vars.len() >= 10, "expected pg_settings entries");
            let mg_vars = load_server_variables(sessions.get_mut("mg").unwrap())
                .await
                .expect("mongo server vars");
            assert!(!mg_vars.is_empty(), "expected mongo buildInfo entries");

            // 2. Create & Drop Database on Postgres & MongoDB
            let _ = drop_database_on_session(sessions.get_mut("pg").unwrap(), "da_temp_admin_db").await;
            create_database_on_session(sessions.get_mut("pg").unwrap(), "da_temp_admin_db")
                .await
                .expect("create pg db");
            drop_database_on_session(sessions.get_mut("pg").unwrap(), "da_temp_admin_db")
                .await
                .expect("drop pg db");

            create_database_on_session(sessions.get_mut("mg").unwrap(), "da_temp_mongo_db")
                .await
                .expect("create mongo db");
            drop_database_on_session(sessions.get_mut("mg").unwrap(), "da_temp_mongo_db")
                .await
                .expect("drop mongo db");

            // 3. Same-DB Structure-Only Paste (`copy_data: false`) + Custom Target Name on Postgres
            let mut custom_pg = HashMap::new();
            custom_pg.insert(
                "public.departments".to_string(),
                "departments_struct_copy".to_string(),
            );
            let rep_struct = execute_data_transfer(
                &mut sessions,
                &crate::models::DataTransferSpec {
                    source_conn_id: "pg".into(),
                    target_conn_id: "pg".into(),
                    tables: vec![("public".into(), "departments".into())],
                    target_schema: "public".into(),
                    target_prefix: String::new(),
                    target_suffix: String::new(),
                    custom_target_names: custom_pg,
                    copy_data: false,
                    create_if_missing: true,
                    include_indexes: false,
                    write_mode: crate::models::TransferWriteMode::DropAndRecreate,
                    row_limit_per_table: 0,
                },
            )
            .await;
            assert!(rep_struct.errors.is_empty(), "struct paste errors: {:?}", rep_struct.errors);
            assert_eq!(rep_struct.rows_copied, 0);

            // Paste JSON rows into that empty table!
            let paste_msg = paste_json_documents_on_session(
                sessions.get_mut("pg").unwrap(),
                "public",
                "departments_struct_copy",
                r#"[{"department_id":99,"name":"AI Research","budget":950000.0,"active":true}]"#,
            )
            .await
            .expect("paste JSON into pg");
            assert!(paste_msg.contains('1'));
            let _ = run_query_on_session(
                sessions.get_mut("pg").unwrap(),
                "DROP TABLE IF EXISTS public.departments_struct_copy",
            )
            .await;

            // 4. Cross-Engine Multi-Object Paste (Postgres -> MongoDB `analytics_db` with custom target names!)
            let mut custom_cross = HashMap::new();
            custom_cross.insert(
                "public.departments".to_string(),
                "pg_departments_pasted".to_string(),
            );
            custom_cross.insert(
                "public.employees".to_string(),
                "pg_employees_pasted".to_string(),
            );
            let rep_cross = execute_data_transfer(
                &mut sessions,
                &crate::models::DataTransferSpec {
                    source_conn_id: "pg".into(),
                    target_conn_id: "mg".into(),
                    tables: vec![
                        ("public".into(), "departments".into()),
                        ("public".into(), "employees".into()),
                    ],
                    target_schema: "analytics_db".into(),
                    target_prefix: String::new(),
                    target_suffix: String::new(),
                    custom_target_names: custom_cross,
                    copy_data: true,
                    create_if_missing: true,
                    include_indexes: true,
                    write_mode: crate::models::TransferWriteMode::TruncateAndReplace,
                    row_limit_per_table: 50,
                },
            )
            .await;
            assert!(rep_cross.errors.is_empty(), "cross paste errors: {:?}", rep_cross.errors);
            assert_eq!(rep_cross.tables_copied, 2);
            assert!(rep_cross.rows_copied >= 4);

            // Verify routed Mongo `$db` query reads the pasted collection in `analytics_db`, then clean up!
            let verify_mg = run_query_on_session(
                sessions.get_mut("mg").unwrap(),
                r#"{"$db":"analytics_db","find":"pg_departments_pasted","filter":{},"limit":10}"#,
            )
            .await
            .expect("verify pasted mongo collection");
            assert!(!verify_mg.rows.is_empty());
            let _ = run_query_on_session(
                sessions.get_mut("mg").unwrap(),
                r#"{"$db":"analytics_db","drop":"pg_departments_pasted"}"#,
            )
            .await;
            let _ = run_query_on_session(
                sessions.get_mut("mg").unwrap(),
                r#"{"$db":"analytics_db","drop":"pg_employees_pasted"}"#,
            )
            .await;
        });
    }

    #[test]
    #[ignore = "requires local Docker Postgres, MySQL, MSSQL, MongoDB, and Redis containers"]
    fn live_docker_nosql_to_sql_and_sql_to_nosql_auto_schema() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let profs = crate::connections::docker_dev_profiles();
        let pg_prof = profs.iter().find(|p| p.engine == EngineKind::Postgres).unwrap().clone();
        let my_prof = profs.iter().find(|p| p.engine == EngineKind::MySql).unwrap().clone();
        let ms_prof = profs.iter().find(|p| p.engine == EngineKind::MsSql).unwrap().clone();
        let mg_prof = profs.iter().find(|p| p.engine == EngineKind::MongoDb).unwrap().clone();
        let rd_prof = profs.iter().find(|p| p.engine == EngineKind::Redis).unwrap().clone();

        rt.block_on(async {
            let mut sessions = HashMap::new();
            sessions.insert("pg".to_string(), open_session(&pg_prof).await.expect("pg"));
            sessions.insert("my".to_string(), open_session(&my_prof).await.expect("my"));
            sessions.insert("ms".to_string(), open_session(&ms_prof).await.expect("ms"));
            sessions.insert("mg".to_string(), open_session(&mg_prof).await.expect("mg"));
            sessions.insert("rd".to_string(), open_session(&rd_prof).await.expect("rd"));

            // 1. NoSQL -> SQL: MongoDB (`dataanvil_demo.orders` & `customers`) -> PostgreSQL (brand-new schema `mongo_import`!)
            let rep_mg_pg = execute_data_transfer(
                &mut sessions,
                &crate::models::DataTransferSpec {
                    source_conn_id: "mg".into(),
                    target_conn_id: "pg".into(),
                    tables: vec![
                        ("dataanvil_demo".into(), "orders".into()),
                        ("dataanvil_demo".into(), "customers".into()),
                    ],
                    target_schema: "mongo_import".into(),
                    target_prefix: String::new(),
                    target_suffix: String::new(),
                    custom_target_names: HashMap::new(),
                    copy_data: true,
                    create_if_missing: true,
                    include_indexes: true,
                    write_mode: crate::models::TransferWriteMode::DropAndRecreate,
                    row_limit_per_table: 0,
                },
            )
            .await;
            assert!(rep_mg_pg.errors.is_empty(), "Mongo->PG errors: {:?}", rep_mg_pg.errors);
            assert_eq!(rep_mg_pg.tables_copied, 2);
            assert!(rep_mg_pg.rows_copied >= 6);

            let pg_check = run_query_on_session(
                sessions.get_mut("pg").unwrap(),
                "SELECT \"_id\", \"order_no\", \"total_usd\", \"items\" FROM \"mongo_import\".\"orders\" WHERE \"order_no\" = 'ORD-9001';",
            )
            .await
            .expect("query PG auto-created mongo_import.orders");
            assert_eq!(pg_check.rows.len(), 1);
            assert!(pg_check.rows[0][3].display_text().contains("DataAnvil"));

            // 2. NoSQL -> SQL: MongoDB (`dataanvil_demo.orders`) -> MySQL (`dataanvil_demo`)
            let rep_mg_my = execute_data_transfer(
                &mut sessions,
                &crate::models::DataTransferSpec {
                    source_conn_id: "mg".into(),
                    target_conn_id: "my".into(),
                    tables: vec![("dataanvil_demo".into(), "orders".into())],
                    target_schema: "dataanvil_demo".into(),
                    target_prefix: String::new(),
                    target_suffix: "_from_mongo".into(),
                    custom_target_names: HashMap::new(),
                    copy_data: true,
                    create_if_missing: true,
                    include_indexes: true,
                    write_mode: crate::models::TransferWriteMode::DropAndRecreate,
                    row_limit_per_table: 0,
                },
            )
            .await;
            assert!(rep_mg_my.errors.is_empty(), "Mongo->MySQL errors: {:?}", rep_mg_my.errors);
            assert!(rep_mg_my.rows_copied >= 3);
            let my_check = run_query_on_session(
                sessions.get_mut("my").unwrap(),
                "SELECT `_id`, `order_no`, `items` FROM `dataanvil_demo`.`orders_from_mongo` WHERE `order_no` = 'ORD-9001';",
            )
            .await
            .expect("query MySQL orders_from_mongo");
            assert_eq!(my_check.rows.len(), 1);

            // 3. NoSQL -> SQL: MongoDB (`dataanvil_demo.orders`) -> SQL Server (`dbo`)
            let rep_mg_ms = execute_data_transfer(
                &mut sessions,
                &crate::models::DataTransferSpec {
                    source_conn_id: "mg".into(),
                    target_conn_id: "ms".into(),
                    tables: vec![("dataanvil_demo".into(), "orders".into())],
                    target_schema: "dbo".into(),
                    target_prefix: String::new(),
                    target_suffix: "_from_mongo".into(),
                    custom_target_names: HashMap::new(),
                    copy_data: true,
                    create_if_missing: true,
                    include_indexes: true,
                    write_mode: crate::models::TransferWriteMode::DropAndRecreate,
                    row_limit_per_table: 0,
                },
            )
            .await;
            assert!(rep_mg_ms.errors.is_empty(), "Mongo->MSSQL errors: {:?}", rep_mg_ms.errors);
            assert!(rep_mg_ms.rows_copied >= 3);
            let ms_check = run_query_on_session(
                sessions.get_mut("ms").unwrap(),
                "SELECT [_id], [order_no], [items] FROM [dbo].[orders_from_mongo] WHERE [order_no] = 'ORD-9001';",
            )
            .await
            .expect("query MSSQL orders_from_mongo");
            assert_eq!(ms_check.rows.len(), 1);
            // Verify MSSQL DMV row_count_estimate matches exact copied row count (no 3x LOB allocation_units fan-out!)
            let ms_sch = introspect_session(sessions.get_mut("ms").unwrap())
                .await
                .expect("introspect MSSQL after paste");
            let ms_orders_meta = ms_sch
                .tables
                .iter()
                .find(|t| t.name == "orders_from_mongo")
                .expect("orders_from_mongo in MSSQL schema");
            assert_eq!(
                ms_orders_meta.row_count_estimate,
                Some(rep_mg_ms.rows_copied as i64),
                "MSSQL DMV row estimate must not multiply by LOB allocation units"
            );

            // 4. SQL -> NoSQL: PostgreSQL (`public.employees` with JSONB metadata) -> MongoDB (brand-new DB `sql_migrated_db`)
            let rep_pg_mg = execute_data_transfer(
                &mut sessions,
                &crate::models::DataTransferSpec {
                    source_conn_id: "pg".into(),
                    target_conn_id: "mg".into(),
                    tables: vec![("public".into(), "employees".into())],
                    target_schema: "sql_migrated_db".into(),
                    target_prefix: String::new(),
                    target_suffix: String::new(),
                    custom_target_names: HashMap::new(),
                    copy_data: true,
                    create_if_missing: true,
                    include_indexes: true,
                    write_mode: crate::models::TransferWriteMode::DropAndRecreate,
                    row_limit_per_table: 0,
                },
            )
            .await;
            assert!(rep_pg_mg.errors.is_empty(), "PG->Mongo errors: {:?}", rep_pg_mg.errors);
            assert_eq!(rep_pg_mg.rows_copied, 6);
            let mg_check = run_query_on_session(
                sessions.get_mut("mg").unwrap(),
                r#"{"$db":"sql_migrated_db","find":"employees","filter":{"metadata.remote":true},"limit":10}"#,
            )
            .await
            .expect("query nested BSON metadata.remote on MongoDB");
            assert!(!mg_check.rows.is_empty(), "expected SQL JSONB column to become real nested BSON sub-document!");

            // 5. SQL -> NoSQL (Redis): PostgreSQL (`public.departments`) -> Redis 7
            let rep_pg_rd = execute_data_transfer(
                &mut sessions,
                &crate::models::DataTransferSpec {
                    source_conn_id: "pg".into(),
                    target_conn_id: "rd".into(),
                    tables: vec![("public".into(), "departments".into())],
                    target_schema: String::new(),
                    target_prefix: String::new(),
                    target_suffix: "_rd_test".into(),
                    custom_target_names: HashMap::new(),
                    copy_data: true,
                    create_if_missing: true,
                    include_indexes: false,
                    write_mode: crate::models::TransferWriteMode::Append,
                    row_limit_per_table: 0,
                },
            )
            .await;
            assert!(rep_pg_rd.errors.is_empty(), "PG->Redis errors: {:?}", rep_pg_rd.errors);
            assert_eq!(rep_pg_rd.rows_copied, 4);
            let rd_check = run_query_on_session(
                sessions.get_mut("rd").unwrap(),
                "GET departments_rd_test:1",
            )
            .await
            .expect("GET pasted Redis JSON document");
            assert!(
                rd_check.rows[0][1].display_text().contains("Platform Engineering"),
                "unexpected redis payload: {:?}",
                rd_check.rows[0]
            );

            // 6. NoSQL (Redis) -> SQL (PostgreSQL): copy Redis keyspace `departments_rd_test` back into PostgreSQL!
            let rep_rd_pg = execute_data_transfer(
                &mut sessions,
                &crate::models::DataTransferSpec {
                    source_conn_id: "rd".into(),
                    target_conn_id: "pg".into(),
                    tables: vec![("db0".into(), "departments_rd_test".into())],
                    target_schema: "mongo_import".into(),
                    target_prefix: String::new(),
                    target_suffix: String::new(),
                    custom_target_names: HashMap::new(),
                    copy_data: true,
                    create_if_missing: true,
                    include_indexes: false,
                    write_mode: crate::models::TransferWriteMode::DropAndRecreate,
                    row_limit_per_table: 0,
                },
            )
            .await;
            assert!(rep_rd_pg.errors.is_empty(), "Redis->PG errors: {:?}", rep_rd_pg.errors);
            assert_eq!(rep_rd_pg.rows_copied, 4);

            // Clean up all temporary test artifacts across all 5 engines
            let _ = run_query_on_session(sessions.get_mut("pg").unwrap(), "DROP SCHEMA IF EXISTS \"mongo_import\" CASCADE;").await;
            let _ = run_query_on_session(sessions.get_mut("my").unwrap(), "DROP TABLE IF EXISTS `dataanvil_demo`.`orders_from_mongo`;").await;
            let _ = run_query_on_session(sessions.get_mut("ms").unwrap(), "DROP TABLE IF EXISTS [dbo].[orders_from_mongo];").await;
            let _ = run_query_on_session(sessions.get_mut("mg").unwrap(), r#"{"$db":"sql_migrated_db","dropDatabase":1}"#).await;
            for k in 1..=4 {
                let _ = run_query_on_session(sessions.get_mut("rd").unwrap(), &format!("DEL departments_rd_test:{}", k)).await;
            }
        });
    }
}
