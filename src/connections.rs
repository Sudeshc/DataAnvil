// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::models::{
    AuthMode, ConnectionProfile, EngineKind, EnvironmentTag, QueryHistoryEntry, SavedTransferJob,
    SslMode,
};
use crate::vault::{decrypt_secret, encrypt_secret};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;
use url::Url;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Returns the persistent DataAnvil config directory:
/// - Windows: `%APPDATA%\DataAnvil`
/// - macOS:   `~/Library/Application Support/DataAnvil`
/// - Linux:   `$XDG_CONFIG_HOME/DataAnvil` or `~/.config/DataAnvil`
pub fn config_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            let dir = PathBuf::from(appdata).join("DataAnvil");
            if std::fs::create_dir_all(&dir).is_ok() {
                return dir;
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME") {
            let dir = PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("DataAnvil");
            if std::fs::create_dir_all(&dir).is_ok() {
                return dir;
            }
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
            if !xdg.trim().is_empty() {
                let dir = PathBuf::from(xdg).join("DataAnvil");
                if std::fs::create_dir_all(&dir).is_ok() {
                    return dir;
                }
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            let dir = PathBuf::from(home).join(".config").join("DataAnvil");
            if std::fs::create_dir_all(&dir).is_ok() {
                return dir;
            }
        }
    }
    let fallback = std::env::temp_dir().join("DataAnvil");
    let _ = std::fs::create_dir_all(&fallback);
    fallback
}

pub fn connections_file_path() -> PathBuf {
    config_dir().join("connections.json")
}

pub fn history_file_path() -> PathBuf {
    config_dir().join("history.json")
}

pub fn transfer_jobs_file_path() -> PathBuf {
    config_dir().join("transfer_jobs.json")
}

pub fn workspace_file_path() -> PathBuf {
    config_dir().join("workspace.json")
}

pub fn sample_db_path() -> PathBuf {
    config_dir().join("dataanvil_sample_ecommerce.sqlite")
}

/// Ready-to-use local Docker Compose profiles matching `docker/docker-compose.yml`.
pub fn docker_dev_profiles() -> Vec<ConnectionProfile> {
    let mut pg = ConnectionProfile::new_default(EngineKind::Postgres);
    pg.id = "docker_postgres_demo".into();
    pg.name = "Docker PostgreSQL 16".into();
    pg.environment = EnvironmentTag::Development;
    pg.host = "127.0.0.1".into();
    pg.port = 5439;
    pg.database = "dataanvil_demo".into();
    pg.username = "forge".into();
    pg.password = "ForgePass123!".into();
    pg.ssl_mode = SslMode::Prefer;
    pg.folder = "Docker Local".into();

    let mut my = ConnectionProfile::new_default(EngineKind::MySql);
    my.id = "docker_mysql_demo".into();
    my.name = "Docker MySQL 8.4".into();
    my.environment = EnvironmentTag::Development;
    my.host = "127.0.0.1".into();
    my.port = 3309;
    my.database = "dataanvil_demo".into();
    my.username = "forge".into();
    my.password = "ForgePass123!".into();
    my.ssl_mode = SslMode::Prefer;
    my.folder = "Docker Local".into();

    let mut ms = ConnectionProfile::new_default(EngineKind::MsSql);
    ms.id = "docker_mssql_demo".into();
    ms.name = "Docker SQL Server 2022".into();
    ms.environment = EnvironmentTag::Development;
    ms.host = "127.0.0.1".into();
    ms.port = 1439;
    ms.database = "dataanvil_demo".into();
    ms.username = "sa".into();
    ms.password = "ForgePass123!".into();
    ms.ssl_mode = SslMode::Prefer;
    ms.trust_server_cert = true;
    ms.folder = "Docker Local".into();

    let mut mg = ConnectionProfile::new_default(EngineKind::MongoDb);
    mg.id = "docker_mongo_demo".into();
    mg.name = "Docker MongoDB 7".into();
    mg.environment = EnvironmentTag::Development;
    mg.host = "127.0.0.1".into();
    mg.port = 27019;
    mg.database = String::new(); // Multi-DB cluster discovery (dataanvil_demo, analytics_db, audit_db)
    mg.auth.auth_source = "admin".into();
    mg.username = "forge".into();
    mg.password = "ForgePass123!".into();
    mg.ssl_mode = SslMode::Disable;
    mg.folder = "Docker Local".into();

    let mut rd = ConnectionProfile::new_default(EngineKind::Redis);
    rd.id = "docker_redis_demo".into();
    rd.name = "Docker Redis 7".into();
    rd.environment = EnvironmentTag::Development;
    rd.host = "127.0.0.1".into();
    rd.port = 6379;
    rd.database = "0".into();
    rd.ssl_mode = SslMode::Disable;
    rd.auth.mode = AuthMode::None;
    rd.folder = "Docker Local".into();

    vec![pg, my, ms, mg, rd]
}

pub fn load_connections() -> Vec<ConnectionProfile> {
    let path = connections_file_path();
    let Ok(content) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut profiles: Vec<ConnectionProfile> = serde_json::from_str(&content).unwrap_or_default();
    for p in &mut profiles {
        if !p.password.is_empty() {
            p.password = decrypt_secret(&p.password);
        }
        if !p.auth.api_key_or_token.is_empty() {
            p.auth.api_key_or_token = decrypt_secret(&p.auth.api_key_or_token);
        }
        if !p.auth.aws_session_token.is_empty() {
            p.auth.aws_session_token = decrypt_secret(&p.auth.aws_session_token);
        }
    }
    profiles
}

pub fn save_connections(profiles: &[ConnectionProfile]) -> Result<(), String> {
    let sanitized: Vec<ConnectionProfile> = profiles
        .iter()
        .map(|p| {
            let mut copy = p.clone();
            if !copy.save_password {
                copy.password.clear();
                copy.auth.api_key_or_token.clear();
                copy.auth.aws_session_token.clear();
            } else {
                if !copy.password.is_empty() {
                    copy.password = encrypt_secret(&copy.password);
                }
                if !copy.auth.api_key_or_token.is_empty() {
                    copy.auth.api_key_or_token = encrypt_secret(&copy.auth.api_key_or_token);
                }
                if !copy.auth.aws_session_token.is_empty() {
                    copy.auth.aws_session_token = encrypt_secret(&copy.auth.aws_session_token);
                }
            }
            copy
        })
        .collect();
    let json = serde_json::to_string_pretty(&sanitized)
        .map_err(|e| format!("Failed to serialize connections: {}", e))?;
    std::fs::write(connections_file_path(), json)
        .map_err(|e| format!("Failed to save connections: {}", e))
}

pub fn load_transfer_jobs() -> Vec<SavedTransferJob> {
    let Ok(content) = std::fs::read_to_string(transfer_jobs_file_path()) else {
        return Vec::new();
    };
    serde_json::from_str(&content).unwrap_or_default()
}

pub fn save_transfer_jobs(jobs: &[SavedTransferJob]) -> Result<(), String> {
    let json = serde_json::to_string_pretty(jobs)
        .map_err(|e| format!("Failed to serialize transfer jobs: {}", e))?;
    std::fs::write(transfer_jobs_file_path(), json)
        .map_err(|e| format!("Failed to save transfer jobs: {}", e))
}

pub fn load_workspace_state() -> crate::models::SavedWorkspaceState {
    let Ok(content) = std::fs::read_to_string(workspace_file_path()) else {
        return crate::models::SavedWorkspaceState::default();
    };
    serde_json::from_str(&content).unwrap_or_default()
}

pub fn save_workspace_state(state: &crate::models::SavedWorkspaceState) -> Result<(), String> {
    let json = serde_json::to_string_pretty(state)
        .map_err(|e| format!("Failed to serialize workspace state: {}", e))?;
    std::fs::write(workspace_file_path(), json)
        .map_err(|e| format!("Failed to save workspace state: {}", e))
}

pub fn export_connections_to(path: &Path, profiles: &[ConnectionProfile]) -> Result<(), String> {
    // Strip passwords and secret tokens on export for security
    let safe: Vec<ConnectionProfile> = profiles
        .iter()
        .map(|p| {
            let mut c = p.clone();
            c.password.clear();
            c.auth.api_key_or_token.clear();
            c.auth.aws_session_token.clear();
            c
        })
        .collect();
    let json = serde_json::to_string_pretty(&safe)
        .map_err(|e| format!("Failed to serialize connections: {}", e))?;
    std::fs::write(path, json).map_err(|e| format!("Failed to write {}: {}", path.display(), e))
}

pub fn import_connections_from(path: &Path) -> Result<Vec<ConnectionProfile>, String> {
    let content = std::fs::read_to_string(path)
        .map_err(|e| format!("Failed to read {}: {}", path.display(), e))?;
    serde_json::from_str::<Vec<ConnectionProfile>>(&content)
        .map_err(|e| format!("Invalid connections JSON: {}", e))
}

pub fn load_history() -> Vec<QueryHistoryEntry> {
    let Ok(content) = std::fs::read_to_string(history_file_path()) else {
        return Vec::new();
    };
    serde_json::from_str(&content).unwrap_or_default()
}

pub fn save_history(history: &[QueryHistoryEntry]) {
    let trimmed: Vec<_> = history.iter().take(200).cloned().collect();
    if let Ok(json) = serde_json::to_string_pretty(&trimmed) {
        let _ = std::fs::write(history_file_path(), json);
    }
}

/// Parses a database URI (`postgres://`, `mysql://`, `mssql://`, `sqlite://`) into a `ConnectionProfile`.
pub fn parse_connection_uri(uri: &str) -> Result<ConnectionProfile, String> {
    let trimmed = uri.trim();
    if trimmed.is_empty() {
        return Err("Connection URI is empty.".into());
    }

    // Handle direct SQLite / DuckDB file URIs
    if let Some(rest) = trimmed
        .strip_prefix("sqlite:///")
        .or_else(|| trimmed.strip_prefix("sqlite://"))
    {
        let mut p = ConnectionProfile::new_default(EngineKind::Sqlite);
        p.file_path = rest.to_string();
        p.name = Path::new(rest)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("SQLite DB")
            .to_string();
        p.environment = EnvironmentTag::Local;
        return Ok(p);
    }
    if let Some(rest) = trimmed
        .strip_prefix("duckdb:///")
        .or_else(|| trimmed.strip_prefix("duckdb://"))
    {
        let mut p = ConnectionProfile::new_default(EngineKind::DuckDb);
        p.file_path = rest.to_string();
        p.name = Path::new(rest)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("DuckDB")
            .to_string();
        p.environment = EnvironmentTag::Local;
        return Ok(p);
    }

    let parsed = Url::parse(trimmed).map_err(|e| format!("Invalid connection URI: {}", e))?;
    let scheme = parsed.scheme().to_lowercase();
    let engine = match scheme.as_str() {
        "postgres" | "postgresql" => EngineKind::Postgres,
        "aurora-pg" | "aurorapg" => EngineKind::AuroraPostgres,
        "aurora-mysql" | "auroramysql" => EngineKind::AuroraMySql,
        "supabase" => EngineKind::Supabase,
        "neon" => EngineKind::Neon,
        "alloydb" => EngineKind::AlloyDb,
        "cockroach" | "cockroachdb" => EngineKind::CockroachDb,
        "yugabyte" | "yugabytedb" => EngineKind::YugabyteDb,
        "greenplum" => EngineKind::Greenplum,
        "redshift" => EngineKind::Redshift,
        "timescale" | "timescaledb" => EngineKind::TimescaleDb,
        "questdb" => EngineKind::QuestDb,
        "mysql" => EngineKind::MySql,
        "mariadb" => EngineKind::MariaDb,
        "tidb" => EngineKind::TiDb,
        "singlestore" | "memsql" => EngineKind::SingleStore,
        "mssql" | "sqlserver" => EngineKind::MsSql,
        "azuresql" => EngineKind::AzureSql,
        "oracle" | "oraclesql" => EngineKind::Oracle,
        "clickhouse" | "clickhouses" => EngineKind::ClickHouse,
        "snowflake" => EngineKind::Snowflake,
        "bigquery" | "bq" => EngineKind::BigQuery,
        "databricks" => EngineKind::Databricks,
        "trino" | "presto" => EngineKind::Trino,
        "influxdb" | "influx" => EngineKind::InfluxDb,
        "neo4j" | "neo4j+s" | "bolt" => EngineKind::Neo4j,
        "mongodb" | "mongodb+srv" | "mongo" => EngineKind::MongoDb,
        "documentdb" | "docdb" => EngineKind::DocumentDb,
        "redis" | "rediss" | "valkey" => EngineKind::Redis,
        "elasticsearch" | "es" => EngineKind::Elasticsearch,
        "opensearch" => EngineKind::OpenSearch,
        "couchdb" => EngineKind::CouchDb,
        "cassandra" | "scylla" | "scylladb" | "cql" => EngineKind::Cassandra,
        "dynamodb" => EngineKind::DynamoDb,
        "sqlite" => EngineKind::Sqlite,
        "duckdb" => EngineKind::DuckDb,
        other => {
            return Err(format!(
                "Unsupported URI scheme '{}'. Try postgres://, mysql://, mssql://, oracle://, mongodb://, snowflake://, trino://, neo4j://, redis://, duckdb://, or sqlite://",
                other
            ));
        }
    };

    let host_lower = parsed.host_str().unwrap_or("").to_lowercase();
    let engine = if engine == EngineKind::MongoDb
        && (host_lower.contains(".docdb.amazonaws.com")
            || host_lower.contains(".docdb-elastic.amazonaws.com"))
    {
        EngineKind::DocumentDb
    } else {
        engine
    };

    let mut profile = ConnectionProfile::new_default(engine);
    if matches!(
        scheme.as_str(),
        "rediss"
            | "clickhouses"
            | "mongodb+srv"
            | "documentdb"
            | "docdb"
            | "neo4j+s"
            | "snowflake"
            | "bigquery"
            | "databricks"
    ) {
        profile.ssl_mode = SslMode::Require;
    }
    if let Some(host) = parsed.host_str() {
        profile.host = host.to_string();
    }
    if let Some(port) = parsed.port() {
        profile.port = port;
    }
    if !parsed.username().is_empty() {
        profile.username = percent_decode_uri_component(parsed.username());
    }
    if let Some(pass) = parsed.password() {
        profile.password = percent_decode_uri_component(pass);
    }
    let db = parsed.path().trim_start_matches('/');
    if !db.is_empty() {
        profile.database = percent_decode_uri_component(db);
    }

    if scheme == "mongodb+srv" {
        profile.auth.use_srv = true;
        profile.ssl_mode = SslMode::Require;
    }

    for (k, v) in parsed.query_pairs() {
        if k.eq_ignore_ascii_case("sslmode") || k.eq_ignore_ascii_case("ssl-mode") {
            profile.ssl_mode = match v.to_lowercase().as_str() {
                "disable" | "disabled" => SslMode::Disable,
                "require" | "required" => SslMode::Require,
                "verify-ca" | "verify-full" | "verify_ca" => SslMode::VerifyCa,
                _ => SslMode::Prefer,
            };
        } else if k.eq_ignore_ascii_case("tls") || k.eq_ignore_ascii_case("ssl") {
            if v.eq_ignore_ascii_case("true") || v == "1" {
                profile.ssl_mode = SslMode::Require;
            } else if v.eq_ignore_ascii_case("false") || v == "0" {
                profile.ssl_mode = SslMode::Disable;
            }
        } else if k.eq_ignore_ascii_case("trustservercertificate")
            || k.eq_ignore_ascii_case("tlsallowinvalidcertificates")
            || k.eq_ignore_ascii_case("tlsinsecure")
        {
            profile.trust_server_cert = v.eq_ignore_ascii_case("true") || v == "1";
        } else if k.eq_ignore_ascii_case("authsource") {
            profile.auth.auth_source = v.to_string();
        } else if k.eq_ignore_ascii_case("authmechanism") {
            if v.eq_ignore_ascii_case("SCRAM-SHA-1") {
                profile.auth.mode = AuthMode::ScramSha1;
            } else if v.eq_ignore_ascii_case("MONGODB-X509") {
                profile.auth.mode = AuthMode::ClientCertMtls;
            }
        } else if k.eq_ignore_ascii_case("sslrootcert") || k.eq_ignore_ascii_case("tlscafile") {
            profile.auth.ca_cert_path = v.to_string();
            if profile.ssl_mode == SslMode::Disable {
                profile.ssl_mode = SslMode::Require;
            }
        } else if k.eq_ignore_ascii_case("sslcert")
            || k.eq_ignore_ascii_case("tlscertificatekeyfile")
        {
            profile.auth.client_cert_path = v.to_string();
            profile.auth.mode = AuthMode::ClientCertMtls;
        } else if k.eq_ignore_ascii_case("sslkey") {
            profile.auth.client_key_path = v.to_string();
        } else if k.eq_ignore_ascii_case("integratedsecurity")
            && (v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("sspi"))
        {
            profile.auth.mode = AuthMode::WindowsIntegrated;
        } else if k.eq_ignore_ascii_case("awsprofile") {
            profile.auth.aws_profile = v.to_string();
            profile.auth.mode = AuthMode::AwsIam;
        } else if k.eq_ignore_ascii_case("awsregion") {
            profile.auth.aws_region = v.to_string();
        }
    }

    profile.name = if profile.database.is_empty() {
        format!("{} ({})", engine.label(), profile.host)
    } else {
        format!("{} — {}", profile.database, profile.host)
    };

    Ok(profile)
}

fn percent_decode_uri_component(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// Active local SSH tunnel handle; terminates `ssh` cleanly when dropped.
pub struct ActiveSshTunnel {
    child: Child,
    pub local_port: u16,
}

impl Drop for ActiveSshTunnel {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Opens a local SSH port-forwarding tunnel (`ssh -N -L 127.0.0.1:<local_port>:<db_host>:<db_port> ...`)
/// using Windows 11's built-in OpenSSH client.
pub fn open_ssh_tunnel(profile: &ConnectionProfile) -> Result<ActiveSshTunnel, String> {
    let cfg = &profile.ssh_tunnel;
    if cfg.ssh_host.trim().is_empty() || cfg.ssh_user.trim().is_empty() {
        return Err("SSH tunnel requires both SSH Host and SSH Username.".into());
    }

    let forward = format!(
        "127.0.0.1:{}:{}:{}",
        cfg.local_port, profile.host, profile.port
    );
    let target = format!("{}@{}", cfg.ssh_user.trim(), cfg.ssh_host.trim());

    let mut cmd = Command::new("ssh");
    cmd.args([
        "-N",
        "-L",
        &forward,
        "-p",
        &cfg.ssh_port.to_string(),
        "-o",
        "ExitOnForwardFailure=yes",
        "-o",
        "BatchMode=yes",
        "-o",
        "ConnectTimeout=8",
    ]);
    if !cfg.identity_file.trim().is_empty() {
        cmd.args(["-i", cfg.identity_file.trim()]);
    }
    cmd.arg(&target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start OpenSSH tunnel (`ssh`): {}", e))?;

    // Poll until the local forwarded port is accepting connections (up to 8s) or ssh exits early
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    let local_addr: std::net::SocketAddr = ([127, 0, 0, 1], cfg.local_port).into();
    let mut ready = false;
    while std::time::Instant::now() < deadline {
        if let Ok(Some(status)) = child.try_wait() {
            let mut stderr_msg = String::new();
            if let Some(mut err) = child.stderr.take() {
                use std::io::Read;
                let _ = err.read_to_string(&mut stderr_msg);
            }
            return Err(format!(
                "SSH tunnel exited early ({:?}): {}",
                status.code(),
                stderr_msg.trim()
            ));
        }
        if std::net::TcpStream::connect_timeout(&local_addr, Duration::from_millis(150)).is_ok() {
            ready = true;
            break;
        }
        thread::sleep(Duration::from_millis(150));
    }

    if !ready {
        let _ = child.kill();
        let _ = child.wait();
        let mut stderr_msg = String::new();
        if let Some(mut err) = child.stderr.take() {
            use std::io::Read;
            let _ = err.read_to_string(&mut stderr_msg);
        }
        let detail = if stderr_msg.trim().is_empty() {
            format!("local port 127.0.0.1:{} never opened within 8s", cfg.local_port)
        } else {
            stderr_msg.trim().to_string()
        };
        return Err(format!("SSH tunnel timed out: {}", detail));
    }

    Ok(ActiveSshTunnel {
        child,
        local_port: cfg.local_port,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_postgres_mysql_mssql_and_sqlite_uris() {
        let pg = parse_connection_uri("postgres://admin:secret@db.prod.local:5433/analytics?sslmode=require")
            .expect("pg uri");
        assert_eq!(pg.engine, EngineKind::Postgres);
        assert_eq!(pg.host, "db.prod.local");
        assert_eq!(pg.port, 5433);
        assert_eq!(pg.username, "admin");
        assert_eq!(pg.password, "secret");
        assert_eq!(pg.database, "analytics");
        assert_eq!(pg.ssl_mode, SslMode::Require);

        let my = parse_connection_uri("mysql://root:pass@127.0.0.1:3306/shop").expect("mysql uri");
        assert_eq!(my.engine, EngineKind::MySql);
        assert_eq!(my.database, "shop");

        let ms = parse_connection_uri("mssql://sa:Pass123@sql.local:1433/Sales?TrustServerCertificate=true")
            .expect("mssql uri");
        assert_eq!(ms.engine, EngineKind::MsSql);
        assert_eq!(ms.database, "Sales");
        assert!(ms.trust_server_cert);

        let sq = parse_connection_uri("sqlite:///C:/data/app.sqlite").expect("sqlite uri");
        assert_eq!(sq.engine, EngineKind::Sqlite);
        assert_eq!(sq.file_path, "C:/data/app.sqlite");

        let ch = parse_connection_uri("clickhouse://default:pass@127.0.0.1:8123/analytics")
            .expect("clickhouse uri");
        assert_eq!(ch.engine, EngineKind::ClickHouse);
        assert_eq!(ch.database, "analytics");

        let rd = parse_connection_uri("rediss://:secret@cache.internal:6379/2").expect("redis uri");
        assert_eq!(rd.engine, EngineKind::Redis);
        assert_eq!(rd.database, "2");
        assert_eq!(rd.ssl_mode, SslMode::Require);

        let cr = parse_connection_uri("cockroachdb://root@127.0.0.1:26257/defaultdb")
            .expect("cockroach uri");
        assert_eq!(cr.engine, EngineKind::CockroachDb);

        let docdb = parse_connection_uri(
            "mongodb://docadmin:p%40ss%21@mycluster.cluster-abc.us-east-1.docdb.amazonaws.com:27017/?tls=true&tlsCAFile=global-bundle.pem&replicaSet=rs0",
        )
        .expect("documentdb uri");
        assert_eq!(docdb.engine, EngineKind::DocumentDb);
        assert_eq!(docdb.username, "docadmin");
        assert_eq!(docdb.password, "p@ss!");
        assert_eq!(docdb.database, "");
        assert_eq!(docdb.ssl_mode, SslMode::Require);
        assert_eq!(docdb.auth.ca_cert_path, "global-bundle.pem");
        assert_eq!(cr.engine, EngineKind::CockroachDb);
        assert_eq!(cr.port, 26257);

        let md = parse_connection_uri("mariadb://root:pw@127.0.0.1:3306/app").expect("mariadb uri");
        assert_eq!(md.engine, EngineKind::MariaDb);
    }
}
