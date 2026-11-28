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

use crate::connections::{open_ssh_tunnel, ActiveSshTunnel};
use crate::models::{ConnectionProfile, EngineKind, QueryResult, SchemaGraph};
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
}
