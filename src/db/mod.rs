// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

pub mod mssql;
pub mod mysql;
pub mod postgres;
pub mod sqlite;

use crate::connections::{open_ssh_tunnel, ActiveSshTunnel};
use crate::models::{ConnectionProfile, EngineKind, QueryResult, SchemaGraph};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Instant;

/// Commands sent from the UI thread to the background database worker.
#[derive(Debug)]
pub enum DbCommand {
    TestConnection {
        profile: ConnectionProfile,
    },
    Connect {
        profile: ConnectionProfile,
    },
    Disconnect,
    RefreshSchema,
    ExecuteQuery {
        tab_id: u64,
        sql: String,
        allow_mutations: bool,
    },
    ExplainQuery {
        tab_id: u64,
        sql: String,
    },
    CommitSqlBatch {
        tab_id: u64,
        statements: Vec<String>,
        refresh_sql: Option<String>,
    },
}

/// Events emitted from the background database worker back to the UI thread.
#[derive(Debug)]
pub enum DbEvent {
    TestResult {
        ok: bool,
        message: String,
    },
    Connected {
        profile: ConnectionProfile,
        schema: SchemaGraph,
        latency_ms: u64,
    },
    ConnectionError {
        message: String,
    },
    Disconnected,
    SchemaRefreshed {
        schema: SchemaGraph,
    },
    QueryFinished {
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
}

enum ActiveBackend {
    Sqlite(rusqlite::Connection),
    Postgres(tokio_postgres::Client),
    MySql(::mysql::Conn),
    MsSql(Box<mssql::MssqlClient>),
}

struct LiveSession {
    profile: ConnectionProfile,
    backend: ActiveBackend,
    _tunnel: Option<ActiveSshTunnel>,
}

/// Classifies whether a SQL script performs mutating / DDL / destructive operations.
/// Used by the Read-Only Guard to protect Production and read-only connections.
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
        "GRANT", "REVOKE", "VACUUM", "ATTACH", "DETACH",
    ];
    tokens.iter().any(|t| MUTATING_KEYWORDS.contains(t))
}

/// Detects simple single-table `SELECT ... FROM <table>` queries so the Data Grid
/// can automatically unlock inline cell editing, row insertion, and row deletion.
pub fn detect_source_table(sql: &str) -> (Option<String>, Option<String>) {
    let upper = sql.to_uppercase();
    if !upper.trim_start().starts_with("SELECT") || upper.contains(" JOIN ") || upper.contains(" GROUP BY ") {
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

/// Spawns the dedicated asynchronous database worker thread backed by a Tokio runtime.
pub fn spawn_db_worker(ctx: egui::Context) -> (Sender<DbCommand>, Receiver<DbEvent>) {
    let (cmd_tx, cmd_rx) = mpsc::channel::<DbCommand>();
    let (evt_tx, evt_rx) = mpsc::channel::<DbEvent>();

    thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("tokio runtime");

        let mut session: Option<LiveSession> = None;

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
                                        "{} ({} tables)",
                                        s.server_version,
                                        s.tables.len()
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
                    session = None;
                    let started = Instant::now();
                    match rt.block_on(open_session(&profile)) {
                        Ok(mut sess) => {
                            let latency_ms = started.elapsed().as_millis() as u64;
                            match rt.block_on(introspect_session(&mut sess)) {
                                Ok(schema) => {
                                    let p_clone = sess.profile.clone();
                                    session = Some(sess);
                                    let _ = evt_tx.send(DbEvent::Connected {
                                        profile: p_clone,
                                        schema,
                                        latency_ms,
                                    });
                                }
                                Err(err) => {
                                    let _ = evt_tx.send(DbEvent::ConnectionError { message: err });
                                }
                            }
                        }
                        Err(err) => {
                            let _ = evt_tx.send(DbEvent::ConnectionError { message: err });
                        }
                    }
                    ctx.request_repaint();
                }

                DbCommand::Disconnect => {
                    session = None;
                    let _ = evt_tx.send(DbEvent::Disconnected);
                    ctx.request_repaint();
                }

                DbCommand::RefreshSchema => {
                    if let Some(sess) = session.as_mut() {
                        if let Ok(schema) = rt.block_on(introspect_session(sess)) {
                            let _ = evt_tx.send(DbEvent::SchemaRefreshed { schema });
                            ctx.request_repaint();
                        }
                    }
                }

                DbCommand::ExecuteQuery {
                    tab_id,
                    sql,
                    allow_mutations,
                } => {
                    let result = match session.as_mut() {
                        None => Err("No active database connection. Connect to a database first.".into()),
                        Some(sess) => {
                            if !allow_mutations && sess.profile.read_only && is_mutating_sql(&sql) {
                                Err("Blocked by Read-Only Guard: this connection is set to Read-Only mode. Disable Read-Only in the toolbar to run write/DDL statements.".into())
                            } else {
                                let res = rt.block_on(run_query_on_session(sess, &sql));
                                // Refresh schema automatically if DDL ran successfully
                                if res.is_ok() && is_ddl_sql(&sql) {
                                    if let Ok(schema) = rt.block_on(introspect_session(sess)) {
                                        let _ = evt_tx.send(DbEvent::SchemaRefreshed { schema });
                                    }
                                }
                                res
                            }
                        }
                    };
                    let _ = evt_tx.send(DbEvent::QueryFinished { tab_id, result });
                    ctx.request_repaint();
                }

                DbCommand::ExplainQuery { tab_id, sql } => {
                    let result = match session.as_mut() {
                        None => Err("No active database connection.".into()),
                        Some(sess) => {
                            let explain_sql = match sess.profile.engine {
                                EngineKind::Sqlite => format!("EXPLAIN QUERY PLAN {}", sql.trim()),
                                EngineKind::Postgres => format!("EXPLAIN {}", sql.trim()),
                                EngineKind::MySql => format!("EXPLAIN {}", sql.trim()),
                                EngineKind::MsSql => format!(
                                    "SET SHOWPLAN_TEXT ON; {}; SET SHOWPLAN_TEXT OFF;",
                                    sql.trim().trim_end_matches(';')
                                ),
                            };
                            rt.block_on(run_query_on_session(sess, &explain_sql))
                        }
                    };
                    let _ = evt_tx.send(DbEvent::ExplainFinished { tab_id, result });
                    ctx.request_repaint();
                }

                DbCommand::CommitSqlBatch {
                    tab_id,
                    statements,
                    refresh_sql,
                } => {
                    let count = statements.len();
                    let mut error = None;
                    match session.as_mut() {
                        None => error = Some("No active database connection.".into()),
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
                                            tab_id,
                                            result: res,
                                        });
                                    }
                                    if let Ok(schema) = rt.block_on(introspect_session(sess)) {
                                        let _ = evt_tx.send(DbEvent::SchemaRefreshed { schema });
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
            }
        }
    });

    (cmd_tx, evt_rx)
}

fn is_ddl_sql(sql: &str) -> bool {
    let up = sql.to_uppercase();
    up.contains("CREATE ") || up.contains("DROP ") || up.contains("ALTER ")
}

async fn open_session(profile: &ConnectionProfile) -> Result<LiveSession, String> {
    let tunnel = if profile.ssh_tunnel.enabled && profile.engine != EngineKind::Sqlite {
        Some(open_ssh_tunnel(profile)?)
    } else {
        None
    };

    let host_override = tunnel.as_ref().map(|_| "127.0.0.1");
    let port_override = tunnel.as_ref().map(|t| t.local_port);

    let backend = match profile.engine {
        EngineKind::Sqlite => ActiveBackend::Sqlite(sqlite::open_sqlite(&profile.file_path)?),
        EngineKind::Postgres => ActiveBackend::Postgres(
            postgres::connect_postgres(profile, host_override, port_override).await?,
        ),
        EngineKind::MySql => ActiveBackend::MySql(mysql::connect_mysql(
            profile,
            host_override,
            port_override,
        )?),
        EngineKind::MsSql => ActiveBackend::MsSql(Box::new(
            mssql::connect_mssql(profile, host_override, port_override).await?,
        )),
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_only_guard_detects_mutating_statements() {
        assert!(!is_mutating_sql("SELECT * FROM orders WHERE status = 'Delivered';"));
        assert!(!is_mutating_sql("-- drop table users\nSELECT id, name FROM users;"));
        assert!(is_mutating_sql("DELETE FROM orders WHERE order_id = 1;"));
        assert!(is_mutating_sql("UPDATE products SET unit_price = 99 WHERE product_id = 2;"));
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

        let (_, t3) = detect_source_table("SELECT * FROM orders o JOIN customers c ON c.id = o.customer_id;");
        assert_eq!(t3, None);
    }
}
