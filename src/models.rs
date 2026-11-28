// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use serde::{Deserialize, Serialize};

/// Supported universal SQL database engines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EngineKind {
    Sqlite,
    Postgres,
    MySql,
    MsSql,
}

impl EngineKind {
    pub fn all() -> [EngineKind; 4] {
        [
            EngineKind::Sqlite,
            EngineKind::Postgres,
            EngineKind::MySql,
            EngineKind::MsSql,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            EngineKind::Sqlite => "SQLite",
            EngineKind::Postgres => "PostgreSQL",
            EngineKind::MySql => "MySQL / MariaDB",
            EngineKind::MsSql => "SQL Server (MSSQL)",
        }
    }

    pub fn short_badge(self) -> &'static str {
        match self {
            EngineKind::Sqlite => "SQLITE",
            EngineKind::Postgres => "PG",
            EngineKind::MySql => "MYSQL",
            EngineKind::MsSql => "MSSQL",
        }
    }

    pub fn default_port(self) -> u16 {
        match self {
            EngineKind::Sqlite => 0,
            EngineKind::Postgres => 5432,
            EngineKind::MySql => 3306,
            EngineKind::MsSql => 1433,
        }
    }

    pub fn quote_ident(self, ident: &str) -> String {
        match self {
            EngineKind::MySql => format!("`{}`", ident.replace('`', "``")),
            EngineKind::MsSql => format!("[{}]", ident.replace(']', "]]")),
            EngineKind::Sqlite | EngineKind::Postgres => {
                format!("\"{}\"", ident.replace('"', "\"\""))
            }
        }
    }

    pub fn sample_select(self, schema: &str, table: &str, limit: usize) -> String {
        let qualified = if schema.is_empty() || matches!(self, EngineKind::Sqlite) {
            self.quote_ident(table)
        } else {
            format!("{}.{}", self.quote_ident(schema), self.quote_ident(table))
        };
        match self {
            EngineKind::MsSql => format!("SELECT TOP {} *\nFROM {};", limit, qualified),
            _ => format!("SELECT *\nFROM {}\nLIMIT {};", qualified, limit),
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

    // SQLite file path
    pub file_path: String,

    // Network database fields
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
                EngineKind::Postgres => "postgres".to_string(),
                EngineKind::MsSql => "master".to_string(),
                _ => String::new(),
            },
            username: match engine {
                EngineKind::Postgres => "postgres".to_string(),
                EngineKind::MySql => "root".to_string(),
                EngineKind::MsSql => "sa".to_string(),
                EngineKind::Sqlite => String::new(),
            },
            password: String::new(),
            save_password: true,
            ssl_mode: SslMode::Prefer,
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
}

/// Full introspected schema graph for an active database connection.
#[derive(Debug, Clone, Default)]
pub struct SchemaGraph {
    pub database_name: String,
    pub server_version: String,
    pub tables: Vec<TableMeta>,
    pub foreign_keys: Vec<ForeignKeyMeta>,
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

    /// Formats a value safely as a SQL literal for export and staged edits.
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
pub enum CenterWorkspaceMode {
    SqlWorkbench,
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
