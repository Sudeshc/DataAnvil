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
                        Some(sess) => rt.block_on(run_explain_on_session(sess, &sql)),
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

async fn run_explain_on_session(sess: &mut LiveSession, sql: &str) -> Result<QueryResult, String> {
    let trimmed = sql.trim().trim_end_matches(';');
    match &mut sess.backend {
        ActiveBackend::MsSql(client) => {
            // MSSQL requires `SET SHOWPLAN_TEXT ON` as its own batch
            if let Ok(s) = client.simple_query("SET SHOWPLAN_TEXT ON").await {
                let _ = s.into_results().await;
            }
            let res = mssql::execute_mssql_query(client, trimmed, None, None).await;
            if let Ok(s) = client.simple_query("SET SHOWPLAN_TEXT OFF").await {
                let _ = s.into_results().await;
            }
            res
        }
        _ => {
            let explain_sql = match sess.profile.engine {
                EngineKind::Sqlite => format!("EXPLAIN QUERY PLAN {}", trimmed),
                EngineKind::Postgres | EngineKind::MySql => format!("EXPLAIN {}", trimmed),
                EngineKind::MsSql => trimmed.to_string(),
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

    /// End-to-end live integration test against the real Docker Compose stack
    /// (`docker/docker-compose.yml`: PostgreSQL 16, MySQL 8.4, SQL Server 2022).
    /// Run with: `cargo test live_docker_all_three_engines -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_docker_all_three_engines() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");

        let profiles = docker_dev_profiles();

        // 1. PostgreSQL 16 live test
        let pg = &profiles[0];
        rt.block_on(async {
            let mut sess = open_session(pg).await.expect("connect Docker PostgreSQL 16");
            let schema = introspect_session(&mut sess).await.expect("introspect Postgres");
            println!(
                "[Postgres] {} | {} tables/views | {} FKs",
                schema.server_version,
                schema.tables.len(),
                schema.foreign_keys.len()
            );
            assert!(schema.tables.len() >= 4, "expected departments, employees, projects, v_department_payroll");
            assert!(schema.foreign_keys.len() >= 3, "expected 3 FK constraints in Postgres");

            let res = run_query_on_session(
                &mut sess,
                "SELECT full_name, salary, hired_on, metadata FROM employees ORDER BY employee_id LIMIT 3",
            )
            .await
            .expect("query Postgres employees");
            assert_eq!(res.rows.len(), 3);
            assert_eq!(res.rows[0][0].display_text(), "Aarav Patel");
            assert!(res.rows[0][1].as_f64().unwrap_or(0.0) > 100000.0, "NUMERIC decoded: {:?}", res.rows[0][1]);
            assert_eq!(res.rows[0][2].display_text(), "2023-03-15");
            assert!(res.rows[0][3].display_text().contains("rust"), "JSONB decoded: {:?}", res.rows[0][3]);

            let plan = run_explain_on_session(&mut sess, "SELECT * FROM v_department_payroll")
                .await
                .expect("EXPLAIN Postgres");
            assert!(!plan.rows.is_empty());
        });

        // 2. MySQL 8.4 live test
        let my = &profiles[1];
        rt.block_on(async {
            let mut sess = open_session(my).await.expect("connect Docker MySQL 8.4");
            let schema = introspect_session(&mut sess).await.expect("introspect MySQL");
            println!(
                "[MySQL]    {} | {} tables/views | {} FKs",
                schema.server_version,
                schema.tables.len(),
                schema.foreign_keys.len()
            );
            assert!(schema.tables.len() >= 4);
            assert!(schema.foreign_keys.len() >= 2);

            let res = run_query_on_session(
                &mut sess,
                "SELECT code, city, total_units, inventory_value FROM v_warehouse_valuation",
            )
            .await
            .expect("query MySQL view");
            assert_eq!(res.rows.len(), 4);
            assert!(res.rows[0][3].as_f64().unwrap_or(0.0) > 0.0);

            let plan = run_explain_on_session(&mut sess, "SELECT * FROM inventory_items")
                .await
                .expect("EXPLAIN MySQL");
            assert!(!plan.rows.is_empty());
        });

        // 3. Microsoft SQL Server 2022 live test
        let ms = &profiles[2];
        rt.block_on(async {
            let mut sess = open_session(ms).await.expect("connect Docker MSSQL 2022");
            let schema = introspect_session(&mut sess).await.expect("introspect MSSQL");
            println!(
                "[MSSQL]    {} | {} tables/views | {} FKs",
                schema.server_version,
                schema.tables.len(),
                schema.foreign_keys.len()
            );
            assert!(schema.tables.len() >= 4);
            assert!(schema.foreign_keys.len() >= 2);

            let res = run_query_on_session(
                &mut sess,
                "SELECT TOP 5 invoice_number, issued_date, amount_usd, status FROM dbo.invoices ORDER BY invoice_id",
            )
            .await
            .expect("query MSSQL invoices");
            assert_eq!(res.rows.len(), 5);
            assert_eq!(res.rows[0][0].display_text(), "INV-2026-1001");
            assert_eq!(res.rows[0][1].display_text(), "2026-08-05");
            assert!(res.rows[0][2].as_f64().unwrap_or(0.0) > 40000.0);

            let plan = run_explain_on_session(&mut sess, "SELECT * FROM dbo.v_region_sales")
                .await
                .expect("SHOWPLAN MSSQL");
            assert!(!plan.rows.is_empty());
        });
    }
}
