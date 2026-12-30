// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use serde::{Deserialize, Serialize};

/// Supported universal SQL, NoSQL, Analytical, Time-Series, Graph & Cloud database engines (36 total).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EngineKind {
    // Core Relational SQL
    Postgres,
    MySql,
    MariaDb,
    MsSql,
    AzureSql,
    Oracle,
    Sqlite,
    DuckDb,
    // Cloud & Distributed SQL
    AuroraPostgres,
    AuroraMySql,
    Supabase,
    Neon,
    AlloyDb,
    CockroachDb,
    TiDb,
    YugabyteDb,
    SingleStore,
    Greenplum,
    // Analytical & Cloud Warehouses
    ClickHouse,
    Snowflake,
    BigQuery,
    Databricks,
    Redshift,
    Trino,
    // Time-Series & Graph
    TimescaleDb,
    QuestDb,
    InfluxDb,
    Neo4j,
    // NoSQL, Document, Search & Key-Value
    MongoDb,
    DocumentDb,
    Redis,
    Elasticsearch,
    OpenSearch,
    CouchDb,
    Cassandra,
    DynamoDb,
}

impl EngineKind {
    pub fn all() -> [EngineKind; 36] {
        [
            EngineKind::Postgres,
            EngineKind::MySql,
            EngineKind::MariaDb,
            EngineKind::MsSql,
            EngineKind::AzureSql,
            EngineKind::Oracle,
            EngineKind::Sqlite,
            EngineKind::DuckDb,
            EngineKind::AuroraPostgres,
            EngineKind::AuroraMySql,
            EngineKind::Supabase,
            EngineKind::Neon,
            EngineKind::AlloyDb,
            EngineKind::CockroachDb,
            EngineKind::TiDb,
            EngineKind::YugabyteDb,
            EngineKind::SingleStore,
            EngineKind::Greenplum,
            EngineKind::ClickHouse,
            EngineKind::Snowflake,
            EngineKind::BigQuery,
            EngineKind::Databricks,
            EngineKind::Redshift,
            EngineKind::Trino,
            EngineKind::TimescaleDb,
            EngineKind::QuestDb,
            EngineKind::InfluxDb,
            EngineKind::Neo4j,
            EngineKind::MongoDb,
            EngineKind::DocumentDb,
            EngineKind::Redis,
            EngineKind::Elasticsearch,
            EngineKind::OpenSearch,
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
            EngineKind::Oracle => "Oracle Database",
            EngineKind::Sqlite => "SQLite",
            EngineKind::DuckDb => "DuckDB",
            EngineKind::AuroraPostgres => "Aurora PostgreSQL",
            EngineKind::AuroraMySql => "Aurora MySQL",
            EngineKind::Supabase => "Supabase",
            EngineKind::Neon => "Neon Postgres",
            EngineKind::AlloyDb => "Google AlloyDB",
            EngineKind::CockroachDb => "CockroachDB",
            EngineKind::TiDb => "TiDB",
            EngineKind::YugabyteDb => "YugabyteDB",
            EngineKind::SingleStore => "SingleStore",
            EngineKind::Greenplum => "Greenplum",
            EngineKind::ClickHouse => "ClickHouse",
            EngineKind::Snowflake => "Snowflake",
            EngineKind::BigQuery => "Google BigQuery",
            EngineKind::Databricks => "Databricks SQL",
            EngineKind::Redshift => "Amazon Redshift",
            EngineKind::Trino => "Trino / Presto",
            EngineKind::TimescaleDb => "TimescaleDB",
            EngineKind::QuestDb => "QuestDB",
            EngineKind::InfluxDb => "InfluxDB",
            EngineKind::Neo4j => "Neo4j Graph",
            EngineKind::MongoDb => "MongoDB",
            EngineKind::DocumentDb => "AWS DocumentDB",
            EngineKind::Redis => "Redis / Valkey",
            EngineKind::Elasticsearch => "Elasticsearch",
            EngineKind::OpenSearch => "OpenSearch",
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
            EngineKind::Oracle => "ORCL",
            EngineKind::Sqlite => "SQLITE",
            EngineKind::DuckDb => "DUCK",
            EngineKind::AuroraPostgres => "AURPG",
            EngineKind::AuroraMySql => "AURMY",
            EngineKind::Supabase => "SUPA",
            EngineKind::Neon => "NEON",
            EngineKind::AlloyDb => "ALLOY",
            EngineKind::CockroachDb => "CRDB",
            EngineKind::TiDb => "TIDB",
            EngineKind::YugabyteDb => "YUGA",
            EngineKind::SingleStore => "S2",
            EngineKind::Greenplum => "GPDB",
            EngineKind::ClickHouse => "CH",
            EngineKind::Snowflake => "SNOW",
            EngineKind::BigQuery => "BQ",
            EngineKind::Databricks => "DBX",
            EngineKind::Redshift => "RS",
            EngineKind::Trino => "TRINO",
            EngineKind::TimescaleDb => "TSDB",
            EngineKind::QuestDb => "QUEST",
            EngineKind::InfluxDb => "INFLX",
            EngineKind::Neo4j => "NEO4J",
            EngineKind::MongoDb => "MONGO",
            EngineKind::DocumentDb => "DOCDB",
            EngineKind::Redis => "REDIS",
            EngineKind::Elasticsearch => "ES",
            EngineKind::OpenSearch => "OS",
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
            EngineKind::Oracle => "Native Oracle Thin TNS (11g–23ai) · ORDS REST · JDBC",
            EngineKind::Sqlite => "Bundled native SQLite engine (rusqlite)",
            EngineKind::DuckDb => "Embedded DuckDB local file driver (CLI JSON bridge)",
            EngineKind::AuroraPostgres => "Amazon Aurora PostgreSQL (PostgreSQL wire + TLS)",
            EngineKind::AuroraMySql => "Amazon Aurora MySQL (MySQL wire + TLS)",
            EngineKind::Supabase => "Supabase Managed PostgreSQL (PostgreSQL wire + TLS)",
            EngineKind::Neon => "Neon Serverless PostgreSQL (PostgreSQL wire + TLS)",
            EngineKind::AlloyDb => "Google Cloud AlloyDB (PostgreSQL wire + TLS)",
            EngineKind::CockroachDb => "Native Rust CockroachDB driver (PostgreSQL wire + TLS)",
            EngineKind::TiDb => "Native Rust TiDB driver (MySQL wire + TLS)",
            EngineKind::YugabyteDb => "YugabyteDB Distributed SQL (PostgreSQL wire + TLS)",
            EngineKind::SingleStore => "SingleStore Distributed SQL (MySQL wire + TLS)",
            EngineKind::Greenplum => "Greenplum MPP Warehouse (PostgreSQL wire + TLS)",
            EngineKind::ClickHouse => "Native Rust ClickHouse HTTP/HTTPS JSONCompact driver",
            EngineKind::Snowflake => "Snowflake SQL REST API v2 driver (HTTPS + Bearer Token)",
            EngineKind::BigQuery => "Google BigQuery REST API v2 driver (HTTPS + OAuth Token)",
            EngineKind::Databricks => "Databricks SQL Statement Execution API driver (HTTPS + PAT)",
            EngineKind::Redshift => "Native Rust Amazon Redshift driver (PostgreSQL wire + TLS)",
            EngineKind::Trino => "Native Rust Trino / Presto HTTP REST SQL driver",
            EngineKind::TimescaleDb => "Native Rust TimescaleDB driver (PostgreSQL wire + TLS)",
            EngineKind::QuestDb => "QuestDB High-Speed Time-Series (PostgreSQL wire)",
            EngineKind::InfluxDb => "Native Rust InfluxDB HTTP API driver (InfluxQL / Flux)",
            EngineKind::Neo4j => "Native Rust Neo4j HTTP Cypher API + SQL-to-Cypher driver",
            EngineKind::MongoDb => "Native Rust MongoDB OP_MSG/BSON driver + SQL-to-Mongo engine",
            EngineKind::DocumentDb => "Native Rust AWS DocumentDB (Mongo wire + TLS) + SQL engine",
            EngineKind::Redis => "Native Rust Redis / Valkey RESP2 driver (TCP + TLS)",
            EngineKind::Elasticsearch => "Native Rust Elasticsearch REST + SQL-to-DSL engine",
            EngineKind::OpenSearch => "Native Rust OpenSearch REST + SQL-to-DSL engine",
            EngineKind::CouchDb => "Native Rust CouchDB HTTP/Mango driver + SQL-to-Mango engine",
            EngineKind::Cassandra => "Native Rust Apache Cassandra / ScyllaDB CQL v4 driver",
            EngineKind::DynamoDb => "Native Rust Amazon DynamoDB JSON/SigV4 + SQL query engine",
        }
    }

    pub fn default_port(self) -> u16 {
        match self {
            EngineKind::Sqlite | EngineKind::DuckDb => 0,
            EngineKind::Postgres
            | EngineKind::AuroraPostgres
            | EngineKind::Supabase
            | EngineKind::Neon
            | EngineKind::AlloyDb
            | EngineKind::Greenplum
            | EngineKind::TimescaleDb => 5432,
            EngineKind::YugabyteDb => 5433,
            EngineKind::QuestDb => 8812,
            EngineKind::MySql
            | EngineKind::MariaDb
            | EngineKind::AuroraMySql
            | EngineKind::SingleStore => 3306,
            EngineKind::MsSql | EngineKind::AzureSql => 1433,
            EngineKind::Oracle => 1521,
            EngineKind::CockroachDb => 26257,
            EngineKind::TiDb => 4000,
            EngineKind::ClickHouse => 8123,
            EngineKind::Snowflake | EngineKind::BigQuery | EngineKind::Databricks => 443,
            EngineKind::Redshift => 5439,
            EngineKind::Trino => 8080,
            EngineKind::InfluxDb => 8086,
            EngineKind::Neo4j => 7474,
            EngineKind::MongoDb | EngineKind::DocumentDb => 27017,
            EngineKind::Redis => 6379,
            EngineKind::Elasticsearch | EngineKind::OpenSearch => 9200,
            EngineKind::CouchDb => 5984,
            EngineKind::Cassandra => 9042,
            EngineKind::DynamoDb => 8000,
        }
    }

    pub fn is_file_based(self) -> bool {
        matches!(self, EngineKind::Sqlite | EngineKind::DuckDb)
    }

    pub fn is_postgres_wire(self) -> bool {
        matches!(
            self,
            EngineKind::Postgres
                | EngineKind::AuroraPostgres
                | EngineKind::Supabase
                | EngineKind::Neon
                | EngineKind::AlloyDb
                | EngineKind::CockroachDb
                | EngineKind::YugabyteDb
                | EngineKind::Greenplum
                | EngineKind::Redshift
                | EngineKind::TimescaleDb
                | EngineKind::QuestDb
        )
    }

    pub fn is_mysql_wire(self) -> bool {
        matches!(
            self,
            EngineKind::MySql
                | EngineKind::MariaDb
                | EngineKind::AuroraMySql
                | EngineKind::TiDb
                | EngineKind::SingleStore
        )
    }

    pub fn is_tds_wire(self) -> bool {
        matches!(self, EngineKind::MsSql | EngineKind::AzureSql)
    }

    pub fn is_mongo_wire(self) -> bool {
        matches!(self, EngineKind::MongoDb | EngineKind::DocumentDb)
    }

    pub fn is_elastic_wire(self) -> bool {
        matches!(self, EngineKind::Elasticsearch | EngineKind::OpenSearch)
    }

    pub fn is_document_store(self) -> bool {
        matches!(
            self,
            EngineKind::MongoDb
                | EngineKind::DocumentDb
                | EngineKind::Elasticsearch
                | EngineKind::OpenSearch
                | EngineKind::CouchDb
                | EngineKind::DynamoDb
        )
    }

    /// Engines with a 3-level JDBC hierarchy: Server -> Catalog -> Schema -> Tables/Views -> Columns
    /// (all lazy-loaded on expand just like DBeaver/DataGrip JDBC drivers!).
    pub fn is_three_level_catalog_engine(self) -> bool {
        matches!(
            self,
            EngineKind::Trino | EngineKind::Snowflake | EngineKind::Databricks
        )
    }

    /// Engines with a 2-level hierarchy: Server -> Database -> Schema -> Tables/Views.
    pub fn has_two_level_db_schema(self) -> bool {
        self.is_postgres_wire()
            || self.is_tds_wire()
            || matches!(self, EngineKind::Oracle | EngineKind::DuckDb)
    }

    /// Engines with a 1-level multi-database/schema hierarchy: Server -> Database/Schema -> Objects.
    pub fn is_multi_db_flat_schema(self) -> bool {
        self.is_mysql_wire()
            || self.is_mongo_wire()
            || matches!(
                self,
                EngineKind::ClickHouse
                    | EngineKind::BigQuery
                    | EngineKind::Cassandra
                    | EngineKind::InfluxDb
                    | EngineKind::CouchDb
            )
    }

    pub fn quote_ident(self, ident: &str) -> String {
        if self.is_mysql_wire()
            || matches!(
                self,
                EngineKind::ClickHouse | EngineKind::BigQuery | EngineKind::Databricks
            )
        {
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

/// Enterprise & Cloud authentication mechanisms supported across DataAnvil's 36 engines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AuthMode {
    /// Standard username + password (SCRAM-SHA-256, md5, mysql_native/caching_sha2, SQL auth, Basic, AWS Keys).
    #[default]
    Password,
    /// Anonymous / Trust / No authentication.
    None,
    /// Windows Integrated Auth (SSPI / Kerberos / NTLM) for SQL Server.
    WindowsIntegrated,
    /// Microsoft Entra ID / Azure AD OAuth access token (pasted or auto-fetched via `az` CLI).
    AzureEntraToken,
    /// AWS IAM Database Auth (SigV4 RDS/Aurora temporary token) & AWS Named Profile / STS Session Token.
    AwsIam,
    /// Mutual TLS (Client Certificate + Private Key + Custom Root CA).
    ClientCertMtls,
    /// API Key authentication (Elasticsearch/OpenSearch `ApiKey`, InfluxDB `Token`, ClickHouse key).
    ApiKey,
    /// OAuth 2.0 / Personal Access Token / JWT Bearer token.
    BearerToken,
    /// Google Cloud Service Account JSON key (auto RS256 JWT -> OAuth2 access token for BigQuery).
    GcpServiceAccount,
    /// Snowflake Key-Pair RSA `.p8` private key JWT authentication.
    SnowflakeKeyPair,
    /// MongoDB / AWS DocumentDB explicit SCRAM-SHA-1 authentication.
    ScramSha1,
}

impl AuthMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Password => "Username & Password (Standard)",
            Self::None => "No Authentication / Trust",
            Self::WindowsIntegrated => "Windows Integrated (SSPI / NTLM)",
            Self::AzureEntraToken => "Microsoft Entra ID / Azure AD Token",
            Self::AwsIam => "AWS IAM / Named Profile / STS Token",
            Self::ClientCertMtls => "Client Certificate (mTLS / X.509)",
            Self::ApiKey => "API Key",
            Self::BearerToken => "Bearer / PAT / OAuth Token",
            Self::GcpServiceAccount => "GCP Service Account JSON Key",
            Self::SnowflakeKeyPair => "Snowflake Key-Pair JWT (.p8)",
            Self::ScramSha1 => "SCRAM-SHA-1 (MongoDB / DocumentDB)",
        }
    }

    /// Returns the relevant authentication modes for a given database engine.
    pub fn supported_for(engine: EngineKind) -> &'static [AuthMode] {
        if engine.is_file_based() {
            &[AuthMode::None]
        } else if engine.is_tds_wire() {
            &[
                AuthMode::Password,
                AuthMode::WindowsIntegrated,
                AuthMode::AzureEntraToken,
            ]
        } else if engine.is_postgres_wire() || engine.is_mysql_wire() {
            &[
                AuthMode::Password,
                AuthMode::AwsIam,
                AuthMode::AzureEntraToken,
                AuthMode::ClientCertMtls,
                AuthMode::None,
            ]
        } else if engine.is_mongo_wire() {
            &[
                AuthMode::Password,
                AuthMode::ScramSha1,
                AuthMode::ClientCertMtls,
                AuthMode::None,
            ]
        } else if engine == EngineKind::DynamoDb {
            &[AuthMode::Password, AuthMode::AwsIam]
        } else if engine.is_elastic_wire() {
            &[
                AuthMode::Password,
                AuthMode::ApiKey,
                AuthMode::BearerToken,
                AuthMode::ClientCertMtls,
                AuthMode::None,
            ]
        } else if engine == EngineKind::BigQuery {
            &[AuthMode::BearerToken, AuthMode::GcpServiceAccount]
        } else if engine == EngineKind::Snowflake {
            &[
                AuthMode::BearerToken,
                AuthMode::SnowflakeKeyPair,
                AuthMode::Password,
            ]
        } else if matches!(engine, EngineKind::Databricks | EngineKind::InfluxDb) {
            &[AuthMode::BearerToken, AuthMode::ApiKey, AuthMode::Password]
        } else {
            &[
                AuthMode::Password,
                AuthMode::BearerToken,
                AuthMode::ApiKey,
                AuthMode::ClientCertMtls,
                AuthMode::None,
            ]
        }
    }
}

/// Driver transport backend for connecting to a database server (DBeaver / DataGrip style).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DriverMode {
    /// Automatically picks the best native driver (e.g. Oracle Thin TNS for port 1521/2484, ORDS REST for HTTP/HTTPS).
    #[default]
    Auto,
    /// Built-in pure-Rust native wire protocol driver (zero external dependencies).
    Native,
    /// HTTP/HTTPS REST SQL API (e.g. Oracle ORDS, Trino REST, Snowflake REST v2, Databricks SQL API).
    RestHttp,
    /// External JDBC Driver Bridge (`java` + user/managed `.jar` — works with any DB & legacy version).
    Jdbc,
}

impl DriverMode {
    pub fn all() -> [DriverMode; 4] {
        [
            DriverMode::Auto,
            DriverMode::Native,
            DriverMode::RestHttp,
            DriverMode::Jdbc,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto (Recommended)",
            Self::Native => "Native Rust Driver (Built-in)",
            Self::RestHttp => "REST / HTTP SQL API",
            Self::Jdbc => "External JDBC Driver (.jar)",
        }
    }
}

/// How an Oracle connection identifies the target database instance or service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum OracleConnectKind {
    /// Modern Oracle Service Name / PDB (e.g. `FREEPDB1`, `ORCLPDB1`, `myservice.corp`).
    #[default]
    ServiceName,
    /// Legacy Oracle System Identifier (e.g. `ORCL`, `XE`, `PROD`).
    Sid,
    /// Full TNS Descriptor string (`(DESCRIPTION=(ADDRESS=...)(CONNECT_DATA=...))`).
    TnsDescriptor,
    /// Alias looked up in `tnsnames.ora` (via `TNS_ADMIN` directory or env var).
    TnsAlias,
}

impl OracleConnectKind {
    pub fn all() -> [OracleConnectKind; 4] {
        [
            OracleConnectKind::ServiceName,
            OracleConnectKind::Sid,
            OracleConnectKind::TnsDescriptor,
            OracleConnectKind::TnsAlias,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::ServiceName => "Service Name (PDB / 12c+)",
            Self::Sid => "SID (Legacy / XE / 11g)",
            Self::TnsDescriptor => "TNS Descriptor",
            Self::TnsAlias => "tnsnames.ora Alias",
        }
    }
}

/// Oracle session privilege / administrative role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum OraclePrivilege {
    #[default]
    Default,
    SysDba,
    SysOper,
    SysBackup,
    SysDg,
    SysKm,
    SysAsm,
    SysRac,
}

impl OraclePrivilege {
    pub fn all() -> [OraclePrivilege; 8] {
        [
            OraclePrivilege::Default,
            OraclePrivilege::SysDba,
            OraclePrivilege::SysOper,
            OraclePrivilege::SysBackup,
            OraclePrivilege::SysDg,
            OraclePrivilege::SysKm,
            OraclePrivilege::SysAsm,
            OraclePrivilege::SysRac,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "Normal (Default)",
            Self::SysDba => "SYSDBA",
            Self::SysOper => "SYSOPER",
            Self::SysBackup => "SYSBACKUP",
            Self::SysDg => "SYSDG",
            Self::SysKm => "SYSKM",
            Self::SysAsm => "SYSASM",
            Self::SysRac => "SYSRAC",
        }
    }
}

/// Extended enterprise authentication, driver & TLS configuration stored on every `ConnectionProfile`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AuthConfig {
    #[serde(default)]
    pub mode: AuthMode,
    /// Selected driver transport backend (`Auto`, `Native`, `RestHttp`, `Jdbc`).
    #[serde(default)]
    pub driver_mode: DriverMode,
    /// Custom auth database for MongoDB/DocumentDB (e.g. `admin`, `$external`).
    #[serde(default)]
    pub auth_source: String,
    /// Resolve `mongodb+srv://` DNS SRV & TXT records (MongoDB Atlas).
    #[serde(default)]
    pub use_srv: bool,
    /// Optional custom Root CA certificate path (`.pem` / `.crt`, e.g. AWS RDS bundle).
    #[serde(default)]
    pub ca_cert_path: String,
    /// Optional mTLS client certificate (`.pfx` / `.p12` or `.pem`).
    #[serde(default)]
    pub client_cert_path: String,
    /// Optional mTLS private key path (`.pem`) or PKCS#12 password.
    #[serde(default)]
    pub client_key_path: String,
    /// AWS `~/.aws/credentials` named profile (e.g. `default`, `prod`).
    #[serde(default)]
    pub aws_profile: String,
    /// AWS region (e.g. `us-east-1`) for RDS IAM & DynamoDB.
    #[serde(default)]
    pub aws_region: String,
    /// Optional AWS STS temporary session token (encrypted via DPAPI Vault at rest).
    #[serde(default)]
    pub aws_session_token: String,
    /// API Key / Bearer Token / Azure Entra Token (encrypted via DPAPI Vault at rest).
    #[serde(default)]
    pub api_key_or_token: String,
    /// Path to GCP Service Account `.json` or Snowflake RSA `.p8` key file.
    #[serde(default)]
    pub service_account_path: String,
    /// Optional Windows AD domain (e.g. `CORP`) for SQL Server NTLM auth.
    #[serde(default)]
    pub windows_domain: String,
    /// Optional Azure Entra Tenant ID or OAuth Client ID (for Interactive Browser OAuth PKCE).
    #[serde(default)]
    pub azure_tenant_id: String,
    /// Optional custom Azure Entra resource URI override.
    #[serde(default)]
    pub azure_resource: String,
    /// Oracle target identifier kind (`ServiceName`, `Sid`, `TnsDescriptor`, `TnsAlias`).
    #[serde(default)]
    pub oracle_connect_kind: OracleConnectKind,
    /// Oracle session administrative privilege (`Default`, `SYSDBA`, `SYSOPER`, etc.).
    #[serde(default)]
    pub oracle_privilege: OraclePrivilege,
    /// Optional `TNS_ADMIN` / Oracle Wallet directory path (for `tnsnames.ora`, `ewallet.pem`, `cwallet.sso`).
    #[serde(default)]
    pub tns_admin_path: String,
    /// Optional Oracle proxy user (connect as `user[proxy_user]`).
    #[serde(default)]
    pub oracle_proxy_user: String,
    /// Optional Oracle DRCP connection class (`SERVER=POOLED`).
    #[serde(default)]
    pub oracle_drcp_class: String,
    /// Optional HTTP/REST base path prefix (e.g. `/ords/hr`, `/trino`, `/clickhouse`, `/es`).
    #[serde(default)]
    pub url_path_prefix: String,
    /// Optional cloud warehouse name (Snowflake `warehouse`).
    #[serde(default)]
    pub cloud_warehouse: String,
    /// Optional cloud role name (Snowflake `role`).
    #[serde(default)]
    pub cloud_role: String,
    /// Optional default schema override (Snowflake / Databricks / Oracle).
    #[serde(default)]
    pub cloud_schema: String,
    /// Optional cloud location / region (BigQuery `US`/`EU`, etc.).
    #[serde(default)]
    pub cloud_location: String,
    /// Optional comma-separated additional failover / seed hosts (`host2:port2,host3:port3`).
    #[serde(default)]
    pub multi_hosts: String,
    /// Optional MongoDB/DocumentDB replica set name.
    #[serde(default)]
    pub replica_set: String,
    /// Optional MongoDB directConnection flag.
    #[serde(default)]
    pub direct_connection: bool,
    /// Optional SQL Server named instance (e.g. `SQLEXPRESS`) resolved via UDP 1434 browser.
    #[serde(default)]
    pub instance_name: String,
    /// Verify TLS certificate hostname separately from CA chain trust.
    #[serde(default)]
    pub verify_hostname: bool,
    /// Optional application name sent to server (`application_name` / `X-Trino-Source` / `v$session.module`).
    #[serde(default)]
    pub application_name: String,
    /// External JDBC driver `.jar` path(s) (separated by `;` on Windows or `:` on Unix) or directory.
    #[serde(default)]
    pub jdbc_jar_paths: String,
    /// Optional JDBC driver class override (e.g. `oracle.jdbc.OracleDriver`, `com.ibm.db2.jcc.DB2Driver`).
    #[serde(default)]
    pub jdbc_driver_class: String,
    /// Optional raw JDBC URL override (verbatim, e.g. `jdbc:oracle:thin:@...`).
    #[serde(default)]
    pub jdbc_url_override: String,
    /// Optional custom `java` executable path for the JDBC Driver Bridge.
    #[serde(default)]
    pub java_path: String,
    /// Optional custom CLI binary path (e.g. `duckdb` executable location).
    #[serde(default)]
    pub cli_binary_path: String,
    /// Arbitrary DBeaver-style driver connection properties passed to Native or JDBC drivers.
    #[serde(default)]
    pub driver_properties: std::collections::BTreeMap<String, String>,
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
fn default_query_timeout_secs() -> u64 {
    60
}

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
    /// Enterprise authentication & custom CA / mTLS configuration.
    #[serde(default)]
    pub auth: AuthConfig,
    /// Optional organizational folder/group name (e.g., "Production", "Client A", "Local Docker").
    #[serde(default)]
    pub folder: String,
    /// Optional custom RGB accent color for connection badges and open workbench tabs.
    #[serde(default)]
    pub tab_color: Option<[u8; 3]>,
    /// Per-connection query execution timeout in seconds (0 = unlimited).
    #[serde(default = "default_query_timeout_secs")]
    pub query_timeout_secs: u64,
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
            host: match engine {
                EngineKind::BigQuery => "bigquery.googleapis.com".to_string(),
                _ => "127.0.0.1".to_string(),
            },
            port: engine.default_port(),
            database: match engine {
                EngineKind::Oracle => "FREEPDB1".to_string(),
                EngineKind::Neo4j => "neo4j".to_string(),
                EngineKind::Redis => "0".to_string(),
                EngineKind::DynamoDb => "us-east-1".to_string(),
                // Leave blank by default for Trino, Snowflake, Databricks, PostgreSQL, MySQL, MSSQL, MongoDB, ClickHouse, etc.
                // so the Explorer discovers and displays ALL catalogs/databases & schemas unless the user
                // explicitly chooses one in the connection profile!
                _ => String::new(),
            },
            username: match engine {
                EngineKind::Postgres
                | EngineKind::AuroraPostgres
                | EngineKind::Supabase
                | EngineKind::Neon
                | EngineKind::AlloyDb
                | EngineKind::Greenplum
                | EngineKind::TimescaleDb => "postgres".to_string(),
                EngineKind::YugabyteDb => "yugabyte".to_string(),
                EngineKind::QuestDb | EngineKind::CouchDb => "admin".to_string(),
                EngineKind::MySql
                | EngineKind::MariaDb
                | EngineKind::AuroraMySql
                | EngineKind::TiDb
                | EngineKind::SingleStore
                | EngineKind::CockroachDb => "root".to_string(),
                EngineKind::MsSql | EngineKind::AzureSql => "sa".to_string(),
                EngineKind::Oracle => "system".to_string(),
                EngineKind::ClickHouse => "default".to_string(),
                EngineKind::Redshift => "awsuser".to_string(),
                EngineKind::Trino => "trino".to_string(),
                EngineKind::Neo4j => "neo4j".to_string(),
                EngineKind::Cassandra => "cassandra".to_string(),
                _ => String::new(),
            },
            password: String::new(),
            save_password: true,
            ssl_mode: if matches!(
                engine,
                EngineKind::AzureSql
                    | EngineKind::AuroraPostgres
                    | EngineKind::AuroraMySql
                    | EngineKind::Supabase
                    | EngineKind::Neon
                    | EngineKind::AlloyDb
                    | EngineKind::Redshift
                    | EngineKind::DocumentDb
                    | EngineKind::Snowflake
                    | EngineKind::BigQuery
                    | EngineKind::Databricks
            ) {
                SslMode::Require
            } else {
                SslMode::Prefer
            },
            trust_server_cert: true,
            ssh_tunnel: SshTunnelConfig::default(),
            auth: AuthConfig {
                mode: if matches!(
                    engine,
                    EngineKind::BigQuery | EngineKind::Snowflake | EngineKind::Databricks
                ) {
                    AuthMode::BearerToken
                } else if engine.is_file_based() {
                    AuthMode::None
                } else {
                    AuthMode::Password
                },
                ..Default::default()
            },
            folder: String::new(),
            tab_color: None,
            query_timeout_secs: default_query_timeout_secs(),
        }
    }

    pub fn summary_endpoint(&self) -> String {
        if self.engine.is_file_based() {
            if self.file_path.is_empty() {
                ":memory:".to_string()
            } else {
                std::path::Path::new(&self.file_path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(&self.file_path)
                    .to_string()
            }
        } else {
            let db = if self.database.is_empty() {
                String::new()
            } else {
                format!("/{}", self.database)
            };
            format!("{}:{}{}", self.host, self.port, db)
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
    #[serde(default)]
    pub size_bytes: Option<i64>,
    pub columns: Vec<ColumnMeta>,
    pub ddl: Option<String>,
}

/// Formats a row/document count compactly for sidebar & header badges (e.g., `14.2K`, `3.1M`).
pub fn format_compact_count(n: i64) -> String {
    if n < 0 {
        return "0".into();
    }
    if n >= 1_000_000_000 {
        format!("{:.1}B", n as f64 / 1_000_000_000.0)
    } else if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

/// Formats byte sizes compactly for sidebar & header badges (e.g., `4.8 MB`, `1.2 GB`).
pub fn format_compact_bytes(bytes: i64) -> String {
    if bytes <= 0 {
        return "0 B".into();
    }
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;
    let b = bytes as f64;
    if b >= TB {
        format!("{:.1} TB", b / TB)
    } else if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{} B", bytes)
    }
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
    pub databases: Vec<String>,
    /// All user schemas in the active database (including empty ones, e.g. `public`, `dbo`, `analytics`).
    pub schemas: Vec<String>,
    /// For 3-level JDBC catalog engines (Trino, Snowflake, Databricks): lazily loaded `catalog -> [schemas]`.
    pub catalog_schemas: std::collections::BTreeMap<String, Vec<String>>,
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
    DataTransfer,
    SchemaDiff,
    ServerMonitor,
    UserManagement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransferWriteMode {
    Append,
    TruncateAndReplace,
    DropAndRecreate,
}

impl TransferWriteMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Append => "Append rows (keep existing)",
            Self::TruncateAndReplace => "Clear / Truncate target first (Replace data)",
            Self::DropAndRecreate => "Drop & Recreate target table",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DataTransferSpec {
    pub source_conn_id: String,
    pub target_conn_id: String,
    /// List of `(source_schema, source_table)` items to copy.
    pub tables: Vec<(String, String)>,
    pub target_schema: String,
    pub target_prefix: String,
    pub target_suffix: String,
    pub create_if_missing: bool,
    pub include_indexes: bool,
    #[serde(default = "default_true_ws")]
    pub copy_data: bool,
    #[serde(default)]
    pub custom_target_names: std::collections::HashMap<String, String>,
    pub write_mode: TransferWriteMode,
    pub row_limit_per_table: usize, // 0 = all rows
}

/// Reusable saved Data Transfer job template persisted in `%APPDATA%\DataAnvil\transfer_jobs.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedTransferJob {
    pub id: String,
    pub name: String,
    pub created_at: String,
    pub spec: DataTransferSpec,
}

#[derive(Debug, Clone)]
pub struct FileImportSpec {
    pub target_conn_id: String,
    pub target_schema: String,
    pub target_table: String,
    pub file_path: String,
    pub is_json: bool,
    pub replace_existing: bool,
    pub create_if_missing: bool,
}

#[derive(Debug, Clone, Default)]
pub struct TransferReport {
    pub tables_copied: usize,
    pub rows_copied: usize,
    pub indexes_created: usize,
    pub elapsed_ms: u64,
    pub logs: Vec<String>,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableMaintenanceOp {
    ClearData,
    Truncate,
    ResetIdentity,
    DropTable,
}

impl TableMaintenanceOp {
    pub fn label(self) -> &'static str {
        match self {
            Self::ClearData => "Clear Data (DELETE ALL)",
            Self::Truncate => "Truncate Table",
            Self::ResetIdentity => "Reset Data & Auto-Increment / Sequence",
            Self::DropTable => "Drop Table / Collection",
        }
    }
}

#[derive(Debug, Clone)]
pub struct DbUserInfo {
    pub username: String,
    pub host: String,
    pub is_superuser: bool,
    pub can_login: bool,
    pub locked: bool,
    pub roles: String,
    pub auth_plugin: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserPrivilegePreset {
    ReadOnly,
    ReadWrite,
    DbAdmin,
    Superuser,
}

impl UserPrivilegePreset {
    pub fn all() -> [Self; 4] {
        [Self::ReadOnly, Self::ReadWrite, Self::DbAdmin, Self::Superuser]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::ReadOnly => "Read-Only (SELECT)",
            Self::ReadWrite => "Read / Write (SELECT, INSERT, UPDATE, DELETE)",
            Self::DbAdmin => "Database Admin (ALL on DB)",
            Self::Superuser => "Superuser / Full Server Admin",
        }
    }
}

#[derive(Debug, Clone)]
pub enum UserManageOp {
    CreateUser {
        username: String,
        host: String,
        password: String,
        preset: UserPrivilegePreset,
    },
    ChangePassword {
        username: String,
        host: String,
        new_password: String,
    },
    GrantPreset {
        username: String,
        host: String,
        preset: UserPrivilegePreset,
    },
    RevokeAll {
        username: String,
        host: String,
    },
    DropUser {
        username: String,
        host: String,
    },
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

// ==================== SCHEMA & DATA DIFF ====================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffKind {
    Added,
    Removed,
    Modified,
}

#[derive(Debug, Clone)]
pub struct ColumnDiffEntry {
    pub name: String,
    pub kind: DiffKind,
    pub source_spec: String,
    pub target_spec: String,
}

#[derive(Debug, Clone)]
pub struct IndexDiffEntry {
    pub name: String,
    pub kind: DiffKind,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct FkDiffEntry {
    pub name: String,
    pub kind: DiffKind,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct TableDiffEntry {
    pub table_name: String,
    pub kind: DiffKind,
    pub column_diffs: Vec<ColumnDiffEntry>,
    pub index_diffs: Vec<IndexDiffEntry>,
    pub fk_diffs: Vec<FkDiffEntry>,
}

#[derive(Debug, Clone, Default)]
pub struct SchemaDiffReport {
    pub source_label: String,
    pub target_label: String,
    pub tables: Vec<TableDiffEntry>,
    pub identical_tables: usize,
    pub migration_sql: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataDiffStatus {
    OnlyInSource,
    OnlyInTarget,
    Modified,
}

#[derive(Debug, Clone)]
pub struct DataDiffRow {
    pub key_display: String,
    pub status: DataDiffStatus,
    pub source_values: Vec<String>,
    pub target_values: Vec<String>,
    pub changed_cols: Vec<usize>,
}

#[derive(Debug, Clone, Default)]
pub struct DataDiffReport {
    pub table_name: String,
    pub key_column: String,
    pub columns: Vec<String>,
    pub rows: Vec<DataDiffRow>,
    pub identical_count: usize,
    pub only_in_source: usize,
    pub only_in_target: usize,
    pub modified_count: usize,
    pub sync_sql: String,
    pub elapsed_ms: u64,
}

// ==================== VISUAL TABLE & INDEX DESIGNER ====================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesignerMode {
    CreateTable,
    AlterTable,
    CreateMongoCollection,
}

#[derive(Debug, Clone)]
pub struct DesignerColumn {
    pub original_name: Option<String>,
    pub name: String,
    pub data_type: String,
    pub nullable: bool,
    pub is_primary_key: bool,
    pub is_unique: bool,
    pub auto_increment: bool,
    pub default_value: String,
    pub drop_marked: bool,
}

#[derive(Debug, Clone)]
pub struct DesignerIndex {
    pub existing: bool,
    pub name: String,
    pub columns: String, // comma-separated
    pub is_unique: bool,
    pub drop_marked: bool,
}

#[derive(Debug, Clone)]
pub struct DesignerFk {
    pub existing: bool,
    pub name: String,
    pub column: String,
    pub ref_table: String,
    pub ref_column: String,
    pub drop_marked: bool,
}

#[derive(Debug, Clone)]
pub struct TableDesignerDraft {
    pub conn_id: String,
    pub engine: EngineKind,
    pub mode: DesignerMode,
    pub schema: String,
    pub table_name: String,
    pub columns: Vec<DesignerColumn>,
    pub indexes: Vec<DesignerIndex>,
    pub foreign_keys: Vec<DesignerFk>,
}

// ==================== LIVE SERVER MONITOR ====================

#[derive(Debug, Clone)]
pub struct ServerMetric {
    pub label: String,
    pub value: String,
    pub accent: bool,
}

#[derive(Debug, Clone)]
pub struct ActiveSessionInfo {
    pub pid: String,
    pub user: String,
    pub database: String,
    pub state: String,
    pub duration_sec: String,
    pub wait_or_client: String,
    pub query: String,
    pub can_kill: bool,
}

#[derive(Debug, Clone)]
pub struct TableSizeInfo {
    pub name: String,
    pub rows_est: i64,
    pub size_bytes: i64,
    pub size_pretty: String,
}

#[derive(Debug, Clone)]
pub struct ServerVarEntry {
    pub name: String,
    pub value: String,
    pub description: String,
}

#[derive(Debug, Clone, Default)]
pub struct ServerMonitorSnapshot {
    pub engine_label: String,
    pub captured_at: String,
    pub metrics: Vec<ServerMetric>,
    pub sessions: Vec<ActiveSessionInfo>,
    pub table_sizes: Vec<TableSizeInfo>,
    pub note: Option<String>,
}

// ==================== BACKUP & RESTORE ====================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupFormat {
    SqlDump,
    JsonArchive,
}

impl BackupFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::SqlDump => "SQL Script Dump (.sql)",
            Self::JsonArchive => "JSON Collection Archive (.json)",
        }
    }
}

#[derive(Debug, Clone)]
pub struct BackupSpec {
    pub source_conn_id: String,
    pub tables: Vec<(String, String)>, // empty = all tables
    pub include_schema: bool,
    pub include_data: bool,
    pub include_indexes: bool,
    pub format: BackupFormat,
    pub output_path: String,
}

#[derive(Debug, Clone)]
pub struct RestoreSpec {
    pub target_conn_id: String,
    pub input_path: String,
    pub stop_on_error: bool,
}

#[derive(Debug, Clone, Default)]
pub struct BackupReport {
    pub output_path: String,
    pub tables_dumped: usize,
    pub rows_dumped: usize,
    pub bytes_written: usize,
    pub elapsed_ms: u64,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct RestoreReport {
    pub statements_executed: usize,
    pub statements_failed: usize,
    pub elapsed_ms: u64,
    pub logs: Vec<String>,
    pub errors: Vec<String>,
}

// ==================== MOCK / SYNTHETIC DATA GENERATOR ====================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MockGeneratorKind {
    Auto,
    SkipAutoIncrement,
    FullName,
    Email,
    UniqueCode,
    Uuid,
    Phone,
    Company,
    City,
    Country,
    Status,
    Price,
    IntRange,
    Bool,
    RecentDate,
    Timestamp,
    JsonObject,
    ForeignKeySample,
    StaticValue,
}

impl MockGeneratorKind {
    pub fn all() -> [Self; 19] {
        [
            Self::Auto,
            Self::SkipAutoIncrement,
            Self::FullName,
            Self::Email,
            Self::UniqueCode,
            Self::Uuid,
            Self::Phone,
            Self::Company,
            Self::City,
            Self::Country,
            Self::Status,
            Self::Price,
            Self::IntRange,
            Self::Bool,
            Self::RecentDate,
            Self::Timestamp,
            Self::JsonObject,
            Self::ForeignKeySample,
            Self::StaticValue,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto (Smart Infer)",
            Self::SkipAutoIncrement => "Skip (Auto-Increment)",
            Self::FullName => "Full Name",
            Self::Email => "Email Address",
            Self::UniqueCode => "Unique Code / SKU",
            Self::Uuid => "UUID v4",
            Self::Phone => "Phone Number",
            Self::Company => "Company Name",
            Self::City => "City",
            Self::Country => "Country",
            Self::Status => "Status Enum",
            Self::Price => "Price / Decimal",
            Self::IntRange => "Integer Range",
            Self::Bool => "Boolean",
            Self::RecentDate => "Recent Date (YYYY-MM-DD)",
            Self::Timestamp => "ISO Timestamp",
            Self::JsonObject => "Sample JSON Object",
            Self::ForeignKeySample => "Existing FK Value",
            Self::StaticValue => "Static Constant",
        }
    }
}

#[derive(Debug, Clone)]
pub struct MockColumnRule {
    pub column_name: String,
    pub data_type: String,
    pub generator: MockGeneratorKind,
    pub fk_target: Option<(String, String)>, // (ref_table, ref_col)
    pub static_value: String,
    pub min_int: i64,
    pub max_int: i64,
    pub is_unique: bool,
}

#[derive(Debug, Clone)]
pub struct MockGenSpec {
    pub conn_id: String,
    pub schema: String,
    pub table: String,
    pub row_count: usize,
    pub rules: Vec<MockColumnRule>,
}

#[derive(Debug, Clone, Default)]
pub struct MockGenReport {
    pub rows_inserted: usize,
    pub elapsed_ms: u64,
    pub error: Option<String>,
}

// ==================== WORKSPACE SESSION PERSISTENCE & FAVORITES ====================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedTabState {
    pub title: String,
    pub conn_id: String,
    pub sql: String,
    #[serde(default)]
    pub is_pinned: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FavoriteQuery {
    pub id: String,
    pub name: String,
    pub sql: String,
    #[serde(default)]
    pub engine_hint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedWorkspaceState {
    #[serde(default = "default_true_ws")]
    pub dark_mode: bool,
    #[serde(default = "default_query_timeout_secs")]
    pub global_query_timeout_secs: u64,
    #[serde(default = "default_ui_zoom")]
    pub ui_zoom: f32,
    #[serde(default = "default_true_ws")]
    pub sidebar_visible: bool,
    #[serde(default)]
    pub tabs: Vec<SavedTabState>,
    #[serde(default)]
    pub active_tab_index: usize,
    #[serde(default)]
    pub favorites: Vec<FavoriteQuery>,
    #[serde(default)]
    pub window_size: Option<[f32; 2]>,
}

fn default_true_ws() -> bool {
    true
}

fn default_ui_zoom() -> f32 {
    1.0
}

impl Default for SavedWorkspaceState {
    fn default() -> Self {
        Self {
            dark_mode: true,
            global_query_timeout_secs: default_query_timeout_secs(),
            ui_zoom: 1.0,
            sidebar_visible: true,
            tabs: Vec::new(),
            active_tab_index: 0,
            favorites: Vec::new(),
            window_size: None,
        }
    }
}
