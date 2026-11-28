// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use serde::{Deserialize, Serialize};

/// Supported universal SQL & NoSQL database engines (all 18 backed by native Rust drivers).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EngineKind {
    Postgres,
    MySql,
    MariaDb,
    MsSql,
    AzureSql,
    Sqlite,
    CockroachDb,
    TiDb,
    ClickHouse,
    Redshift,
    TimescaleDb,
    MongoDb,
    DocumentDb,
    Redis,
    Elasticsearch,
    CouchDb,
    Cassandra,
    DynamoDb,
}

impl EngineKind {
    pub fn all() -> [EngineKind; 18] {
        [
            EngineKind::Postgres,
            EngineKind::MySql,
            EngineKind::MariaDb,
            EngineKind::MsSql,
            EngineKind::AzureSql,
            EngineKind::Sqlite,
            EngineKind::CockroachDb,
            EngineKind::TiDb,
            EngineKind::ClickHouse,
            EngineKind::Redshift,
            EngineKind::TimescaleDb,
            EngineKind::MongoDb,
            EngineKind::DocumentDb,
            EngineKind::Redis,
            EngineKind::Elasticsearch,
            EngineKind::CouchDb,
            EngineKind::Cassandra,
            EngineKind::DynamoDb,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            EngineKind::Postgres => "PostgreSQL",
            EngineKind::MySql => "MySQL",
            EngineKind::MariaDb => "MariaDB",
            EngineKind::MsSql => "SQL Server",
            EngineKind::AzureSql => "Azure SQL",
            EngineKind::Sqlite => "SQLite",
            EngineKind::CockroachDb => "CockroachDB",
            EngineKind::TiDb => "TiDB",
            EngineKind::ClickHouse => "ClickHouse",
            EngineKind::Redshift => "Amazon Redshift",
            EngineKind::TimescaleDb => "TimescaleDB",
            EngineKind::MongoDb => "MongoDB",
            EngineKind::DocumentDb => "AWS DocumentDB",
            EngineKind::Redis => "Redis / Valkey",
            EngineKind::Elasticsearch => "Elasticsearch",
            EngineKind::CouchDb => "CouchDB",
            EngineKind::Cassandra => "Cassandra",
            EngineKind::DynamoDb => "DynamoDB",
        }
    }

    pub fn short_badge(self) -> &'static str {
        match self {
            EngineKind::Postgres => "PG",
            EngineKind::MySql => "MYSQL",
            EngineKind::MariaDb => "MARIA",
            EngineKind::MsSql => "MSSQL",
            EngineKind::AzureSql => "AZURE",
            EngineKind::Sqlite => "SQLITE",
            EngineKind::CockroachDb => "CRDB",
            EngineKind::TiDb => "TIDB",
            EngineKind::ClickHouse => "CH",
            EngineKind::Redshift => "RS",
            EngineKind::TimescaleDb => "TSDB",
            EngineKind::MongoDb => "MONGO",
            EngineKind::DocumentDb => "DOCDB",
            EngineKind::Redis => "REDIS",
            EngineKind::Elasticsearch => "ES",
            EngineKind::CouchDb => "COUCH",
            EngineKind::Cassandra => "CASS",
            EngineKind::DynamoDb => "DYNAMO",
        }
    }

    pub fn driver_subtitle(self) -> &'static str {
        match self {
            EngineKind::Postgres => "Native Rust PostgreSQL driver (tokio-postgres + TLS)",
            EngineKind::MySql => "Native Rust MySQL driver (TLS)",
            EngineKind::MariaDb => "Native Rust MariaDB driver (MySQL protocol + TLS)",
            EngineKind::MsSql => "Native Rust SQL Server TDS driver (tiberius + TLS)",
            EngineKind::AzureSql => "Native Rust Azure SQL TDS driver (TLS Required)",
            EngineKind::Sqlite => "Bundled native SQLite engine (rusqlite)",
            EngineKind::CockroachDb => "Native Rust CockroachDB driver (PostgreSQL wire + TLS)",
            EngineKind::TiDb => "Native Rust TiDB driver (MySQL wire + TLS)",
            EngineKind::ClickHouse => "Native Rust ClickHouse HTTP/HTTPS JSONCompact driver",
            EngineKind::Redshift => "Native Rust Amazon Redshift driver (PostgreSQL wire + TLS)",
            EngineKind::TimescaleDb => "Native Rust TimescaleDB driver (PostgreSQL wire + TLS)",
            EngineKind::MongoDb => "Native Rust MongoDB OP_MSG/BSON driver + SQL-to-Mongo engine",
            EngineKind::DocumentDb => "Native Rust AWS DocumentDB (Mongo wire + TLS) + SQL engine",
            EngineKind::Redis => "Native Rust Redis / Valkey RESP2 driver (TCP + TLS)",
            EngineKind::Elasticsearch => "Native Rust Elasticsearch / OpenSearch REST + SQL-to-DSL engine",
            EngineKind::CouchDb => "Native Rust CouchDB HTTP/Mango driver + SQL-to-Mango engine",
            EngineKind::Cassandra => "Native Rust Apache Cassandra / ScyllaDB CQL v4 driver",
            EngineKind::DynamoDb => "Native Rust Amazon DynamoDB JSON/SigV4 + SQL query engine",
        }
    }

    pub fn default_port(self) -> u16 {
        match self {
            EngineKind::Sqlite => 0,
            EngineKind::Postgres | EngineKind::TimescaleDb => 5432,
            EngineKind::MySql | EngineKind::MariaDb => 3306,
            EngineKind::MsSql | EngineKind::AzureSql => 1433,
            EngineKind::CockroachDb => 26257,
            EngineKind::TiDb => 4000,
            EngineKind::ClickHouse => 8123,
            EngineKind::Redshift => 5439,
            EngineKind::MongoDb | EngineKind::DocumentDb => 27017,
            EngineKind::Redis => 6379,
            EngineKind::Elasticsearch => 9200,
            EngineKind::CouchDb => 5984,
            EngineKind::Cassandra => 9042,
            EngineKind::DynamoDb => 8000,
        }
    }

    pub fn is_postgres_wire(self) -> bool {
        matches!(
            self,
            EngineKind::Postgres
                | EngineKind::CockroachDb
                | EngineKind::Redshift
                | EngineKind::TimescaleDb
        )
    }

    pub fn is_mysql_wire(self) -> bool {
        matches!(
            self,
            EngineKind::MySql | EngineKind::MariaDb | EngineKind::TiDb
        )
    }

    pub fn is_tds_wire(self) -> bool {
        matches!(self, EngineKind::MsSql | EngineKind::AzureSql)
    }

    pub fn is_mongo_wire(self) -> bool {
        matches!(self, EngineKind::MongoDb | EngineKind::DocumentDb)
    }

    pub fn is_document_store(self) -> bool {
        matches!(
            self,
            EngineKind::MongoDb
                | EngineKind::DocumentDb
                | EngineKind::Elasticsearch
                | EngineKind::CouchDb
                | EngineKind::DynamoDb
        )
    }

    pub fn quote_ident(self, ident: &str) -> String {
        if self.is_mysql_wire() || self == EngineKind::ClickHouse {
            format!("`{}`", ident.replace('`', "``"))
        } else if self.is_tds_wire() {
            format!("[{}]", ident.replace(']', "]]"))
        } else {
            format!("\"{}\"", ident.replace('"', "\"\""))
        }
    }
}

/// Environment safety classification for visual guardrails.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EnvironmentTag {
    Local,
    Development,
    Staging,
    Production,
}

impl EnvironmentTag {
    pub fn all() -> [EnvironmentTag; 4] {
        [
            EnvironmentTag::Local,
            EnvironmentTag::Development,
            EnvironmentTag::Staging,
            EnvironmentTag::Production,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            EnvironmentTag::Local => "LOCAL",
            EnvironmentTag::Development => "DEV",
            EnvironmentTag::Staging => "STAGING",
            EnvironmentTag::Production => "PRODUCTION",
        }
    }
}

/// TLS / SSL connection security level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SslMode {
    Disable,
    Prefer,
    Require,
    VerifyCa,
}

impl SslMode {
    pub fn all() -> [SslMode; 4] {
        [
            SslMode::Disable,
            SslMode::Prefer,
            SslMode::Require,
            SslMode::VerifyCa,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            SslMode::Disable => "Disable",
            SslMode::Prefer => "Prefer (Allow Self-Signed)",
            SslMode::Require => "Require (Encrypted)",
            SslMode::VerifyCa => "Verify CA / Strict",
        }
    }
}

/// Optional SSH port-forwarding tunnel configuration (uses system OpenSSH `ssh -N -L`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SshTunnelConfig {
    pub enabled: bool,
    pub ssh_host: String,
    pub ssh_port: u16,
    pub ssh_user: String,
    pub identity_file: String,
    pub local_port: u16,
}

impl Default for SshTunnelConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            ssh_host: String::new(),
            ssh_port: 22,
            ssh_user: String::new(),
            identity_file: String::new(),
            local_port: 15432,
        }
    }
}

/// Persistent database connection profile.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectionProfile {
    pub id: String,
    pub name: String,
    pub engine: EngineKind,
    pub environment: EnvironmentTag,
    pub read_only: bool,
    pub file_path: String,
    pub host: String,
    pub port: u16,
    pub database: String,
    pub username: String,
    #[serde(default)]
    pub password: String,
    pub save_password: bool,
    pub ssl_mode: SslMode,
    pub trust_server_cert: bool,
    pub ssh_tunnel: SshTunnelConfig,
}

impl ConnectionProfile {
    pub fn new_default(engine: EngineKind) -> Self {
        let id = format!(
            "conn_{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        );
        Self {
            id,
            name: format!("New {} Connection", engine.label()),
            engine,
            environment: EnvironmentTag::Development,
            read_only: false,
            file_path: String::new(),
            host: "127.0.0.1".to_string(),
            port: engine.default_port(),
            database: match engine {
                EngineKind::Postgres | EngineKind::TimescaleDb => "postgres".to_string(),
                EngineKind::CockroachDb | EngineKind::ClickHouse => "default".to_string(),
                EngineKind::Redshift => "dev".to_string(),
                EngineKind::MsSql | EngineKind::AzureSql => "master".to_string(),
                EngineKind::MongoDb | EngineKind::DocumentDb => "dataforge_demo".to_string(),
                EngineKind::Redis => "0".to_string(),
                EngineKind::DynamoDb => "us-east-1".to_string(),
                _ => String::new(),
            },
            username: match engine {
                EngineKind::Postgres | EngineKind::TimescaleDb => "postgres".to_string(),
                EngineKind::MySql | EngineKind::MariaDb | EngineKind::TiDb | EngineKind::CockroachDb => {
                    "root".to_string()
                }
                EngineKind::MsSql | EngineKind::AzureSql => "sa".to_string(),
                EngineKind::ClickHouse => "default".to_string(),
                EngineKind::Redshift => "awsuser".to_string(),
                EngineKind::Cassandra => "cassandra".to_string(),
                EngineKind::CouchDb => "admin".to_string(),
                EngineKind::Sqlite
                | EngineKind::Redis
                | EngineKind::MongoDb
                | EngineKind::DocumentDb
                | EngineKind::Elasticsearch
                | EngineKind::DynamoDb => String::new(),
            },
            password: String::new(),
            save_password: true,
            ssl_mode: if matches!(
                engine,
                EngineKind::AzureSql | EngineKind::Redshift | EngineKind::DocumentDb
            ) {
                SslMode::Require
            } else {
                SslMode::Prefer
            },
            trust_server_cert: true,
            ssh_tunnel: SshTunnelConfig::default(),
        }
    }

    pub fn summary_endpoint(&self) -> String {
        match self.engine {
            EngineKind::Sqlite => {
                if self.file_path.is_empty() {
                    ":memory:".to_string()
                } else {
                    std::path::Path::new(&self.file_path)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(&self.file_path)
                        .to_string()
                }
            }
            _ => {
                let db = if self.database.is_empty() {
                    String::new()
                } else {
                    format!("/{}", self.database)
                };
                format!("{}:{}{}", self.host, self.port, db)
            }
        }
    }
}

/// Introspected column metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnMeta {
    pub name: String,
    pub data_type: String,
    pub nullable: bool,
    pub is_primary_key: bool,
    pub is_foreign_key: bool,
    pub default_value: Option<String>,
}

/// Introspected index metadata across SQLite, PostgreSQL, MySQL, and MSSQL.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexMeta {
    pub name: String,
    pub table_schema: String,
    pub table_name: String,
    pub columns: Vec<String>,
    pub is_primary: bool,
    pub is_unique: bool,
    pub method: String,
    pub definition: String,
}

impl IndexMeta {
    pub fn kind_badge(&self) -> &'static str {
        if self.is_primary {
            "PRIMARY"
        } else if self.is_unique {
            "UNIQUE"
        } else {
            "INDEX"
        }
    }
}

/// Introspected trigger metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TriggerMeta {
    pub name: String,
    pub table_name: String,
    pub timing_event: String,
}

/// Introspected foreign-key relationship for ER diagrams and navigation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForeignKeyMeta {
    pub name: String,
    pub from_schema: String,
    pub from_table: String,
    pub from_column: String,
    pub to_schema: String,
    pub to_table: String,
    pub to_column: String,
}

/// Introspected table or view metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TableMeta {
    pub schema: String,
    pub name: String,
    pub is_view: bool,
    pub row_count_estimate: Option<i64>,
    pub columns: Vec<ColumnMeta>,
    pub ddl: Option<String>,
}

impl TableMeta {
    pub fn qualified_key(&self) -> String {
        if self.schema.is_empty() {
            self.name.clone()
        } else {
            format!("{}.{}", self.schema, self.name)
        }
    }

    pub fn primary_key_columns(&self) -> Vec<&str> {
        self.columns
            .iter()
            .filter(|c| c.is_primary_key)
            .map(|c| c.name.as_str())
            .collect()
    }

    /// Returns native DDL when available, or synthesizes a clean `CREATE TABLE` preview from metadata.
    pub fn ddl_preview(&self, engine: EngineKind, fks: &[ForeignKeyMeta], idxs: &[IndexMeta]) -> String {
        if let Some(raw) = &self.ddl {
            if !raw.trim().is_empty() {
                let mut out = raw.trim().to_string();
                if !out.ends_with(';') {
                    out.push(';');
                }
                for ix in idxs {
                    if !ix.definition.trim().is_empty() && !out.contains(&ix.name) {
                        out.push_str("\n\n");
                        out.push_str(ix.definition.trim());
                        if !out.ends_with(';') {
                            out.push(';');
                        }
                    }
                }
                return out;
            }
        }

        let qual = if self.schema.is_empty() || engine == EngineKind::Sqlite {
            engine.quote_ident(&self.name)
        } else {
            format!("{}.{}", engine.quote_ident(&self.schema), engine.quote_ident(&self.name))
        };
        let mut lines = Vec::new();
        for col in &self.columns {
            let mut l = format!("  {} {}", engine.quote_ident(&col.name), col.data_type);
            if !col.nullable {
                l.push_str(" NOT NULL");
            }
            if let Some(d) = &col.default_value {
                if !d.trim().is_empty() {
                    l.push_str(&format!(" DEFAULT {}", d.trim()));
                }
            }
            lines.push(l);
        }
        let pks = self.primary_key_columns();
        if !pks.is_empty() {
            let pk_list = pks
                .iter()
                .map(|c| engine.quote_ident(c))
                .collect::<Vec<_>>()
                .join(", ");
            lines.push(format!("  PRIMARY KEY ({})", pk_list));
        }
        for fk in fks {
            if fk.from_table.eq_ignore_ascii_case(&self.name) {
                lines.push(format!(
                    "  CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({})",
                    engine.quote_ident(&fk.name),
                    engine.quote_ident(&fk.from_column),
                    engine.quote_ident(&fk.to_table),
                    engine.quote_ident(&fk.to_column)
                ));
            }
        }

        let mut ddl = format!(
            "CREATE {} {} (\n{}\n);",
            if self.is_view { "VIEW" } else { "TABLE" },
            qual,
            lines.join(",\n")
        );
        for ix in idxs {
            if !ix.is_primary && !ix.definition.trim().is_empty() {
                ddl.push_str("\n\n");
                ddl.push_str(ix.definition.trim());
                if !ddl.ends_with(';') {
                    ddl.push(';');
                }
            }
        }
        ddl
    }
}

/// Full introspected schema graph for an active database connection.
#[derive(Debug, Clone, Default)]
pub struct SchemaGraph {
    pub database_name: String,
    pub server_version: String,
    pub tables: Vec<TableMeta>,
    pub foreign_keys: Vec<ForeignKeyMeta>,
    pub indexes: Vec<IndexMeta>,
    pub triggers: Vec<TriggerMeta>,
}

/// Typed cell value displayed in the Data Grid, Profiler, and Charts.
#[derive(Debug, Clone, PartialEq)]
pub enum CellValue {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    Bytes(Vec<u8>),
}

impl CellValue {
    pub fn display_text(&self) -> String {
        match self {
            CellValue::Null => "NULL".to_string(),
            CellValue::Bool(b) => b.to_string(),
            CellValue::Int(i) => i.to_string(),
            CellValue::Float(f) => {
                if (f.fract()).abs() < 1e-9 && f.abs() < 1e12 {
                    format!("{:.0}", f)
                } else {
                    format!("{:.4}", f)
                        .trim_end_matches('0')
                        .trim_end_matches('.')
                        .to_string()
                }
            }
            CellValue::Text(s) => s.clone(),
            CellValue::Bytes(b) => format!("<BLOB {} bytes>", b.len()),
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            CellValue::Int(i) => Some(*i as f64),
            CellValue::Float(f) => Some(*f),
            CellValue::Text(s) => s.trim().parse::<f64>().ok(),
            _ => None,
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, CellValue::Null)
    }

    pub fn to_sql_literal(&self) -> String {
        match self {
            CellValue::Null => "NULL".to_string(),
            CellValue::Bool(b) => if *b { "TRUE" } else { "FALSE" }.to_string(),
            CellValue::Int(i) => i.to_string(),
            CellValue::Float(f) => f.to_string(),
            CellValue::Text(s) => format!("'{}'", s.replace('\'', "''")),
            CellValue::Bytes(b) => {
                let hex: String = b.iter().map(|byte| format!("{:02X}", byte)).collect();
                format!("X'{}'", hex)
            }
        }
    }
}

/// Result of executing a SQL query or statement.
#[derive(Debug, Clone)]
pub struct QueryResult {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<CellValue>>,
    pub elapsed_ms: u64,
    pub message: String,
    pub source_schema: Option<String>,
    pub source_table: Option<String>,
    pub sql: String,
}

/// Recorded execution in the Query History panel.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryHistoryEntry {
    pub timestamp: String,
    pub connection_name: String,
    pub engine: EngineKind,
    pub sql: String,
    pub elapsed_ms: u64,
    pub row_count: usize,
    pub success: bool,
    pub error: Option<String>,
}

/// Saved reusable SQL snippet.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SqlSnippet {
    pub title: String,
    pub category: String,
    pub description: String,
    pub sql: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainScreenMode {
    ConnectionsHub,
    Workbench,
    ErDiagram,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultViewTab {
    DataGrid,
    Charts,
    Profiler,
    JsonView,
    ExplainPlan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RightDrawerTab {
    CellInspector,
    History,
    Snippets,
}
