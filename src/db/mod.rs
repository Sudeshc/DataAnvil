// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

pub mod cassandra;
pub mod clickhouse;
pub mod couchdb;
pub mod dynamodb;
pub mod elasticsearch;
pub mod extra_engines;
pub mod mongo;
pub mod mssql;
pub mod mysql;
pub mod postgres;
pub mod redis;
pub mod sql_to_nosql;
pub mod sqlite;
pub mod transfer;
pub mod users;

use crate::connections::{open_ssh_tunnel, ActiveSshTunnel};
use crate::models::{
    CellValue, ColumnMeta, ConnectionProfile, DataTransferSpec, DbUserInfo, EngineKind,
    FileImportSpec, QueryResult, SchemaGraph, TableMaintenanceOp, TransferReport,
    TransferWriteMode, UserManageOp, UserPrivilegePreset,
};
use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Instant;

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
    ExecuteQuery {
        conn_id: String,
        tab_id: u64,
        sql: String,
        allow_mutations: bool,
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

/// Spawns the multi-connection database worker thread (supports 2-4+ simultaneous live DBs).
pub fn spawn_db_worker(ctx: egui::Context) -> (Sender<DbCommand>, Receiver<DbEvent>) {
    let (cmd_tx, cmd_rx) = mpsc::channel::<DbCommand>();
    let (evt_tx, evt_rx) = mpsc::channel::<DbEvent>();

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
                    let started = Instant::now();
                    let res = rt.block_on(open_session(&profile));
                    let latency_ms = started.elapsed().as_millis() as u64;
                    match res {
                        Ok(mut sess) => {
                            let ver = rt
                                .block_on(introspect_session(&mut sess))
                                .map(|s| {
                                    format!(
                                        "{} ({} tables, {} indexes)",
                                        s.server_version,
                                        s.tables.len(),
                                        s.indexes.len()
                                    )
                                })
                                .unwrap_or_else(|_| "Connected".into());
                            let _ = evt_tx.send(DbEvent::TestResult {
                                ok: true,
                                message: format!("Connected in {} ms — {}", latency_ms, ver),
                            });
                        }
                        Err(err) => {
                            let _ = evt_tx.send(DbEvent::TestResult {
                                ok: false,
                                message: err,
                            });
                        }
                    }
                    ctx.request_repaint();
                }

                DbCommand::Connect { profile } => {
                    let conn_id = profile.id.clone();
                    sessions.remove(&conn_id);
                    let started = Instant::now();
                    match rt.block_on(open_session(&profile)) {
                        Ok(mut sess) => {
                            let latency_ms = started.elapsed().as_millis() as u64;
                            match rt.block_on(introspect_session(&mut sess)) {
                                Ok(schema) => {
                                    let p_clone = sess.profile.clone();
                                    sessions.insert(conn_id, sess);
                                    let _ = evt_tx.send(DbEvent::Connected {
                                        profile: Box::new(p_clone),
                                        schema,
                                        latency_ms,
                                    });
                                }
                                Err(err) => {
                                    let _ = evt_tx.send(DbEvent::ConnectionError {
                                        conn_id,
                                        message: err,
                                    });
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

                DbCommand::ExecuteQuery {
                    conn_id,
                    tab_id,
                    sql,
                    allow_mutations,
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
                                let res = rt.block_on(run_query_on_session(sess, &sql));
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
                    let report = rt.block_on(execute_data_transfer(&mut sessions, &spec));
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
            }
        }
    });

    (cmd_tx, evt_rx)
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
        let db = sess.profile.database.clone();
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
    for (s_schema, s_table) in &spec.tables {
        let qual = transfer::qualify_table(src_engine, s_schema, s_table);
        let select_sql = if spec.row_limit_per_table == 0 {
            format!("SELECT * FROM {};", qual)
        } else if src_engine.is_tds_wire() {
            format!("SELECT TOP {} * FROM {};", spec.row_limit_per_table, qual)
        } else {
            format!("SELECT * FROM {} LIMIT {};", qual, spec.row_limit_per_table)
        };

        let qres = {
            let src = sessions.get_mut(&spec.source_conn_id).unwrap();
            run_query_on_session(src, &select_sql).await
        };
        match qres {
            Ok(res) => {
                let meta_cols = src_schema
                    .tables
                    .iter()
                    .find(|t| t.name.eq_ignore_ascii_case(s_table))
                    .map(|t| t.columns.clone())
                    .filter(|c| !c.is_empty())
                    .unwrap_or_else(|| {
                        res.columns
                            .iter()
                            .map(|cn| ColumnMeta {
                                name: cn.clone(),
                                data_type: "TEXT".into(),
                                nullable: true,
                                is_primary_key: false,
                                is_foreign_key: false,
                                default_value: None,
                            })
                            .collect()
                    });
                let idxs: Vec<_> = src_schema
                    .indexes
                    .iter()
                    .filter(|ix| ix.table_name.eq_ignore_ascii_case(s_table))
                    .cloned()
                    .collect();
                let target_table = format!(
                    "{}{}{}",
                    spec.target_prefix.trim(),
                    s_table,
                    spec.target_suffix.trim()
                );
                staged.push(StagedTable {
                    src_table: s_table.clone(),
                    target_table,
                    columns: meta_cols,
                    indexes: idxs,
                    col_names: res.columns,
                    rows: res.rows,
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
    let target_schema = spec.target_schema.trim().to_string();

    for tbl in staged {
        let mut t_err: Option<String> = None;

        // Target is MongoDB / DocumentDB
        if let ActiveBackend::Mongo(client) = &mut target.backend {
            let db = target.profile.database.clone();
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
        } else {
            // SQL Target Engine (PostgreSQL, MySQL, MariaDB, MSSQL, SQLite, ClickHouse, etc.)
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
                    let tuples: Vec<String> = chunk
                        .iter()
                        .map(|row| {
                            let vals = row
                                .iter()
                                .map(|c| transfer::format_cell_sql_literal(c, target_engine))
                                .collect::<Vec<_>>()
                                .join(", ");
                            format!("({})", vals)
                        })
                        .collect();
                    let insert_sql = format!(
                        "INSERT INTO {} ({}) VALUES {};",
                        qual,
                        col_list,
                        tuples.join(", ")
                    );
                    if let Err(e) = run_query_on_session(target, &insert_sql).await {
                        t_err = Some(format!("Insert failed: {}", e));
                        break;
                    }
                }
            }

            if t_err.is_none() && spec.include_indexes {
                for ix in &tbl.indexes {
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
            let tuples: Vec<String> = chunk
                .iter()
                .map(|row| {
                    let vals = row
                        .iter()
                        .map(|c| transfer::format_cell_sql_literal(c, target_engine))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("({})", vals)
                })
                .collect();
            let insert_sql = format!(
                "INSERT INTO {} ({}) VALUES {};",
                qual,
                col_list,
                tuples.join(", ")
            );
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
        let db = sess.profile.database.clone();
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
        let db = sess.profile.database.clone();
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

fn is_ddl_sql(sql: &str) -> bool {
    let up = sql.to_uppercase();
    up.contains("CREATE ") || up.contains("DROP ") || up.contains("ALTER ")
}

async fn open_session(profile: &ConnectionProfile) -> Result<LiveSession, String> {
    let tunnel = if profile.ssh_tunnel.enabled && !profile.engine.is_file_based() {
        Some(open_ssh_tunnel(profile)?)
    } else {
        None
    };

    let host_override = tunnel.as_ref().map(|_| "127.0.0.1");
    let port_override = tunnel.as_ref().map(|t| t.local_port);

    let backend = match profile.engine {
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
        EngineKind::DuckDb
        | EngineKind::Trino
        | EngineKind::Neo4j
        | EngineKind::InfluxDb
        | EngineKind::Snowflake
        | EngineKind::BigQuery
        | EngineKind::Databricks
        | EngineKind::Oracle => ActiveBackend::Extra(extra_engines::ExtraEngineClient::connect(
            profile,
            host_override,
            port_override,
        )?),
        _ => unreachable!(),
    };

    Ok(LiveSession {
        profile: profile.clone(),
        backend,
        _tunnel: tunnel,
    })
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
            let db = sess.profile.database.clone();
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
        let mongo_prof = profiles
            .into_iter()
            .find(|p| p.engine == EngineKind::MongoDb)
            .expect("mongo docker profile");

        rt.block_on(async {
            let mut mg_sess = open_session(&mongo_prof)
                .await
                .expect("connect Docker MongoDB 7");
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
                target_schema: "dataforge_demo".into(),
                target_prefix: "pg_".into(),
                target_suffix: "_copy".into(),
                create_if_missing: true,
                include_indexes: true,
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
                "dataforge_demo",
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
}
