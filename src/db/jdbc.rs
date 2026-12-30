// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

//! Universal External JDBC Driver Bridge (`java` + any `.jar`).
//!
//! Enables DataAnvil to connect to **any** database engine or legacy version via official JDBC drivers:
//! Oracle (`ojdbc8.jar`/`ojdbc11.jar`/`ojdbc17.jar`), IBM DB2 (`db2jcc.jar`), SAP HANA (`ngdbc.jar`),
//! Teradata (`terajdbc.jar`), SQL Server (`mssql-jdbc.jar`), PostgreSQL, MySQL 5.x/8.x/9.x,
//! Snowflake, Trino, Databricks, BigQuery, Redshift, Hive, Spark SQL, H2, Derby, Firebird, etc.
//!
//! Speaks newline-delimited JSON-lines over stdin/stdout (no open local TCP ports, killed cleanly on drop).

use crate::connections::config_dir;
use crate::models::{
    CellValue, ColumnMeta, ConnectionProfile, EngineKind, IndexMeta, OracleConnectKind,
    OraclePrivilege, QueryResult, SchemaGraph, TableMeta,
};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::Instant;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const JDBC_BRIDGE_JAVA: &str = r#"
import java.io.*;
import java.sql.*;
import java.util.*;

public class DataAnvilJdbcBridge {
    static Connection conn = null;

    static String esc(String s) {
        if (s == null) return "null";
        StringBuilder b = new StringBuilder(s.length() + 4);
        b.append('"');
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            switch (c) {
                case '"': b.append("\\\""); break;
                case '\\': b.append("\\\\"); break;
                case '\b': b.append("\\b"); break;
                case '\f': b.append("\\f"); break;
                case '\n': b.append("\\n"); break;
                case '\r': b.append("\\r"); break;
                case '\t': b.append("\\t"); break;
                default:
                    if (c < 0x20) b.append(String.format("\\u%04x", (int)c));
                    else b.append(c);
            }
        }
        b.append('"');
        return b.toString();
    }

    static String valToJson(Object o) {
        if (o == null) return "null";
        if (o instanceof Boolean) return o.toString();
        if (o instanceof Number) return o.toString();
        if (o instanceof Clob) {
            try {
                Clob c = (Clob) o;
                long len = Math.min(c.length(), 1_048_576L);
                return esc(c.getSubString(1L, (int) len));
            } catch (Throwable t) {
                return esc("<CLOB>");
            }
        }
        if (o instanceof Blob) {
            try {
                Blob bl = (Blob) o;
                long len = bl.length();
                int take = (int) Math.min(len, 16L);
                byte[] buf = bl.getBytes(1L, take);
                StringBuilder hx = new StringBuilder("0x");
                for (byte b : buf) hx.append(String.format("%02x", b));
                hx.append(" (").append(len).append(" B)");
                return esc(hx.toString());
            } catch (Throwable t) {
                return esc("<BLOB>");
            }
        }
        return esc(String.valueOf(o));
    }

    static String unesc(String s, int[] pos) {
        if (s.charAt(pos[0]) != '"') return null;
        pos[0]++;
        StringBuilder b = new StringBuilder();
        while (pos[0] < s.length()) {
            char c = s.charAt(pos[0]++);
            if (c == '"') return b.toString();
            if (c == '\\' && pos[0] < s.length()) {
                char e = s.charAt(pos[0]++);
                switch (e) {
                    case '"': b.append('"'); break;
                    case '\\': b.append('\\'); break;
                    case 'n': b.append('\n'); break;
                    case 'r': b.append('\r'); break;
                    case 't': b.append('\t'); break;
                    case 'u':
                        if (pos[0] + 4 <= s.length()) {
                            b.append((char)Integer.parseInt(s.substring(pos[0], pos[0] + 4), 16));
                            pos[0] += 4;
                        }
                        break;
                    default: b.append(e);
                }
            } else {
                b.append(c);
            }
        }
        return b.toString();
    }

    // Parses a flat JSON object into a Map so SQL string literals containing `"op":` can never confuse field lookup!
    static Map<String, String> parseObject(String json) {
        Map<String, String> map = new HashMap<>();
        int[] p = new int[]{0};
        int len = json.length();
        while (p[0] < len && Character.isWhitespace(json.charAt(p[0]))) p[0]++;
        if (p[0] >= len || json.charAt(p[0]) != '{') return map;
        p[0]++;
        while (p[0] < len) {
            while (p[0] < len && (Character.isWhitespace(json.charAt(p[0])) || json.charAt(p[0]) == ',')) p[0]++;
            if (p[0] >= len || json.charAt(p[0]) == '}') break;
            if (json.charAt(p[0]) != '"') break;
            String key = unesc(json, p);
            while (p[0] < len && (Character.isWhitespace(json.charAt(p[0])) || json.charAt(p[0]) == ':')) p[0]++;
            if (p[0] >= len) break;
            String val;
            if (json.charAt(p[0]) == '"') {
                val = unesc(json, p);
            } else {
                int j = p[0];
                while (j < len && json.charAt(j) != ',' && json.charAt(j) != '}') j++;
                String raw = json.substring(p[0], j).trim();
                val = raw.equals("null") ? "" : raw;
                p[0] = j;
            }
            if (key != null) map.put(key, val == null ? "" : val);
        }
        return map;
    }

    static String getField(Map<String, String> m, String key) {
        String v = m.get(key);
        return v == null ? "" : v;
    }

    public static void main(String[] args) throws Exception {
        BufferedReader in = new BufferedReader(new InputStreamReader(System.in, "UTF-8"));
        PrintWriter out = new PrintWriter(new OutputStreamWriter(System.out, "UTF-8"), true);
        String line;
        while ((line = in.readLine()) != null) {
            line = line.trim();
            if (line.isEmpty()) continue;
            try {
                Map<String, String> req = parseObject(line);
                String op = getField(req, "op");
                if (op.equals("connect")) {
                    String drv = getField(req, "driver");
                    if (!drv.isEmpty()) Class.forName(drv);
                    String url = getField(req, "url");
                    String user = getField(req, "user");
                    String pass = getField(req, "password");
                    Properties props = new Properties();
                    if (!user.isEmpty()) props.setProperty("user", user);
                    if (!pass.isEmpty()) props.setProperty("password", pass);
                    String propKeys = getField(req, "prop_keys");
                    if (!propKeys.isEmpty()) {
                        for (String pk : propKeys.split("\u001f")) {
                            if (!pk.isEmpty()) props.setProperty(pk, getField(req, "p_" + pk));
                        }
                    }
                    DriverManager.setLoginTimeout(25);
                    conn = DriverManager.getConnection(url, props);
                    try { conn.setAutoCommit(true); } catch (Throwable ignored) {}
                    try { conn.setClientInfo("ApplicationName", "DataAnvil"); } catch (Throwable ignored) {}
                    DatabaseMetaData md = conn.getMetaData();
                    String ver = md.getDatabaseProductName() + " " + md.getDatabaseProductVersion();
                    out.println("{\"ok\":true,\"version\":" + esc(ver) + "}");
                } else if (op.equals("catalogs")) {
                    DatabaseMetaData md = conn.getMetaData();
                    List<String> items = new ArrayList<>();
                    try (ResultSet rs = md.getCatalogs()) {
                        while (rs.next()) {
                            String v = rs.getString(1);
                            if (v != null && !v.isEmpty()) items.add(esc(v));
                        }
                    } catch (Throwable ignored) {}
                    out.println("{\"ok\":true,\"items\":[" + String.join(",", items) + "]}");
                } else if (op.equals("schemas")) {
                    DatabaseMetaData md = conn.getMetaData();
                    String cat = getField(req, "catalog");
                    List<String> items = new ArrayList<>();
                    try (ResultSet rs = cat.isEmpty() ? md.getSchemas() : md.getSchemas(cat, null)) {
                        while (rs.next()) {
                            String v = rs.getString(1);
                            if (v != null && !v.isEmpty()) items.add(esc(v));
                        }
                    } catch (Throwable ignored) {}
                    out.println("{\"ok\":true,\"items\":[" + String.join(",", items) + "]}");
                } else if (op.equals("tables")) {
                    DatabaseMetaData md = conn.getMetaData();
                    String cat = getField(req, "catalog");
                    String sch = getField(req, "schema");
                    List<String> items = new ArrayList<>();
                    try (ResultSet rs = md.getTables(cat.isEmpty() ? null : cat, sch.isEmpty() ? null : sch, "%", new String[]{"TABLE", "VIEW"})) {
                        while (rs.next()) {
                            String tn = rs.getString("TABLE_NAME");
                            String tt = rs.getString("TABLE_TYPE");
                            String ts = rs.getString("TABLE_SCHEM");
                            boolean isV = tt != null && tt.toUpperCase().contains("VIEW");
                            items.add("{\"schema\":" + esc(ts == null ? sch : ts) + ",\"name\":" + esc(tn) + ",\"is_view\":" + isV + "}");
                        }
                    }
                    out.println("{\"ok\":true,\"tables\":[" + String.join(",", items) + "]}");
                } else if (op.equals("columns")) {
                    DatabaseMetaData md = conn.getMetaData();
                    String cat = getField(req, "catalog");
                    String sch = getField(req, "schema");
                    String tbl = getField(req, "table");
                    Set<String> pks = new HashSet<>();
                    try (ResultSet prs = md.getPrimaryKeys(cat.isEmpty() ? null : cat, sch.isEmpty() ? null : sch, tbl)) {
                        while (prs.next()) pks.add(prs.getString("COLUMN_NAME"));
                    } catch (Throwable ignored) {}
                    List<String> items = new ArrayList<>();
                    try (ResultSet rs = md.getColumns(cat.isEmpty() ? null : cat, sch.isEmpty() ? null : sch, tbl, "%")) {
                        while (rs.next()) {
                            String cn = rs.getString("COLUMN_NAME");
                            String dt = rs.getString("TYPE_NAME");
                            int nullable = rs.getInt("NULLABLE");
                            boolean pk = pks.contains(cn);
                            items.add("{\"name\":" + esc(cn) + ",\"type\":" + esc(dt) + ",\"nullable\":" + (nullable != DatabaseMetaData.columnNoNulls) + ",\"pk\":" + pk + "}");
                        }
                    }
                    out.println("{\"ok\":true,\"columns\":[" + String.join(",", items) + "]}");
                } else if (op.equals("query")) {
                    String sql = getField(req, "sql");
                    long t0 = System.currentTimeMillis();
                    try (Statement st = conn.createStatement()) {
                        st.setMaxRows(5000);
                        String toStr = getField(req, "timeout");
                        if (!toStr.isEmpty()) {
                            try { st.setQueryTimeout(Math.max(1, Integer.parseInt(toStr))); } catch (Throwable ignored) {}
                        }
                        boolean hasRs = st.execute(sql);
                        if (hasRs) {
                            try (ResultSet rs = st.getResultSet()) {
                                ResultSetMetaData rm = rs.getMetaData();
                                int ncols = rm.getColumnCount();
                                List<String> cols = new ArrayList<>();
                                for (int i = 1; i <= ncols; i++) cols.add(esc(rm.getColumnLabel(i)));
                                List<String> rows = new ArrayList<>();
                                while (rs.next()) {
                                    List<String> vals = new ArrayList<>();
                                    for (int i = 1; i <= ncols; i++) vals.add(valToJson(rs.getObject(i)));
                                    rows.add("[" + String.join(",", vals) + "]");
                                }
                                long ms = System.currentTimeMillis() - t0;
                                out.println("{\"ok\":true,\"columns\":[" + String.join(",", cols) + "],\"rows\":[" + String.join(",", rows) + "],\"ms\":" + ms + "}");
                            }
                        } else {
                            int aff = st.getUpdateCount();
                            long ms = System.currentTimeMillis() - t0;
                            out.println("{\"ok\":true,\"columns\":[],\"rows\":[],\"affected\":" + aff + ",\"ms\":" + ms + "}");
                        }
                    }
                } else if (op.equals("close")) {
                    if (conn != null) try { conn.close(); } catch (Throwable ignored) {}
                    out.println("{\"ok\":true}");
                    break;
                } else {
                    out.println("{\"ok\":false,\"error\":\"Unknown op\"}");
                }
            } catch (Throwable ex) {
                String msg = ex.getMessage() == null ? ex.getClass().getSimpleName() : ex.getMessage();
                out.println("{\"ok\":false,\"error\":" + esc(msg) + "}");
            }
        }
    }
}
"#;

/// Metadata for one-click official JDBC driver downloads from Maven Central.
#[derive(Debug, Clone, Copy)]
pub struct JdbcDriverSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub driver_class: &'static str,
    pub jar_filename: &'static str,
    pub download_url: &'static str,
}

pub const KNOWN_JDBC_DRIVERS: &[JdbcDriverSpec] = &[
    JdbcDriverSpec {
        id: "oracle",
        label: "Oracle JDBC 11 (ojdbc11)",
        driver_class: "oracle.jdbc.OracleDriver",
        jar_filename: "ojdbc11-23.6.0.24.10.jar",
        download_url: "https://repo1.maven.org/maven2/com/oracle/database/jdbc/ojdbc11/23.6.0.24.10/ojdbc11-23.6.0.24.10.jar",
    },
    JdbcDriverSpec {
        id: "postgres",
        label: "PostgreSQL JDBC",
        driver_class: "org.postgresql.Driver",
        jar_filename: "postgresql-42.7.5.jar",
        download_url: "https://repo1.maven.org/maven2/org/postgresql/postgresql/42.7.5/postgresql-42.7.5.jar",
    },
    JdbcDriverSpec {
        id: "mysql",
        label: "MySQL Connector/J",
        driver_class: "com.mysql.cj.jdbc.Driver",
        jar_filename: "mysql-connector-j-9.2.0.jar",
        download_url: "https://repo1.maven.org/maven2/com/mysql/mysql-connector-j/9.2.0/mysql-connector-j-9.2.0.jar",
    },
    JdbcDriverSpec {
        id: "mariadb",
        label: "MariaDB Connector/J",
        driver_class: "org.mariadb.jdbc.Driver",
        jar_filename: "mariadb-java-client-3.5.2.jar",
        download_url: "https://repo1.maven.org/maven2/org/mariadb/jdbc/mariadb-java-client/3.5.2/mariadb-java-client-3.5.2.jar",
    },
    JdbcDriverSpec {
        id: "mssql",
        label: "SQL Server JDBC",
        driver_class: "com.microsoft.sqlserver.jdbc.SQLServerDriver",
        jar_filename: "mssql-jdbc-12.8.1.jre11.jar",
        download_url: "https://repo1.maven.org/maven2/com/microsoft/sqlserver/mssql-jdbc/12.8.1.jre11/mssql-jdbc-12.8.1.jre11.jar",
    },
    JdbcDriverSpec {
        id: "trino",
        label: "Trino JDBC",
        driver_class: "io.trino.jdbc.TrinoDriver",
        jar_filename: "trino-jdbc-469.jar",
        download_url: "https://repo1.maven.org/maven2/io/trino/trino-jdbc/469/trino-jdbc-469.jar",
    },
    JdbcDriverSpec {
        id: "snowflake",
        label: "Snowflake JDBC",
        driver_class: "net.snowflake.client.jdbc.SnowflakeDriver",
        jar_filename: "snowflake-jdbc-3.22.0.jar",
        download_url: "https://repo1.maven.org/maven2/net/snowflake/snowflake-jdbc/3.22.0/snowflake-jdbc-3.22.0.jar",
    },
    JdbcDriverSpec {
        id: "clickhouse",
        label: "ClickHouse JDBC",
        driver_class: "com.clickhouse.jdbc.ClickHouseDriver",
        jar_filename: "clickhouse-jdbc-0.7.2.jar",
        download_url: "https://repo1.maven.org/maven2/com/clickhouse/clickhouse-jdbc/0.7.2/clickhouse-jdbc-0.7.2.jar",
    },
    JdbcDriverSpec {
        id: "duckdb",
        label: "DuckDB JDBC",
        driver_class: "org.duckdb.DuckDBDriver",
        jar_filename: "duckdb_jdbc-1.2.0.jar",
        download_url: "https://repo1.maven.org/maven2/org/duckdb/duckdb_jdbc/1.2.0/duckdb_jdbc-1.2.0.jar",
    },
    JdbcDriverSpec {
        id: "sqlite",
        label: "SQLite JDBC (xerial)",
        driver_class: "org.sqlite.JDBC",
        jar_filename: "sqlite-jdbc-3.49.1.0.jar",
        download_url: "https://repo1.maven.org/maven2/org/xerial/sqlite-jdbc/3.49.1.0/sqlite-jdbc-3.49.1.0.jar",
    },
];

pub fn jdbc_drivers_dir() -> PathBuf {
    config_dir().join("jdbc").join("drivers")
}

pub fn find_driver_for_engine(engine: EngineKind) -> Option<&'static JdbcDriverSpec> {
    let id = match engine {
        EngineKind::Oracle => "oracle",
        e if e.is_postgres_wire() => "postgres",
        EngineKind::MariaDb => "mariadb",
        e if e.is_mysql_wire() => "mysql",
        e if e.is_tds_wire() => "mssql",
        EngineKind::Trino => "trino",
        EngineKind::Snowflake => "snowflake",
        EngineKind::ClickHouse => "clickhouse",
        EngineKind::DuckDb => "duckdb",
        EngineKind::Sqlite => "sqlite",
        _ => return None,
    };
    KNOWN_JDBC_DRIVERS.iter().find(|d| d.id == id)
}

/// Lists already-downloaded `.jar` files in `%APPDATA%\DataAnvil\jdbc\drivers\`.
pub fn list_installed_jdbc_jars() -> Vec<PathBuf> {
    let dir = jdbc_drivers_dir();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut jars: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("jar"))
                .unwrap_or(false)
        })
        .collect();
    jars.sort();
    jars
}

/// Downloads an official JDBC driver JAR from Maven Central using system `curl`
/// and validates its ZIP/JAR magic bytes (`PK\x03\x04`) before atomically placing it.
pub fn download_jdbc_driver(spec: &JdbcDriverSpec) -> Result<PathBuf, String> {
    let dir = jdbc_drivers_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed to create JDBC drivers folder {}: {}", dir.display(), e))?;
    let dest = dir.join(spec.jar_filename);
    if dest.exists() {
        return Ok(dest);
    }
    let tmp = dir.join(format!("{}.part", spec.jar_filename));
    let curl_bin = if cfg!(windows) { "curl.exe" } else { "curl" };
    let mut cmd = Command::new(curl_bin);
    cmd.args([
        "-fL",
        "--silent",
        "--show-error",
        "--connect-timeout",
        "15",
        "--max-time",
        "180",
        "-o",
    ])
    .arg(&tmp)
    .arg(spec.download_url);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd
        .output()
        .map_err(|e| format!("Failed to launch `{}` to download {}: {}", curl_bin, spec.jar_filename, e))?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!(
            "Download failed for {}: {}",
            spec.jar_filename,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }

    let bytes = std::fs::read(&tmp)
        .map_err(|e| format!("Failed to verify downloaded JAR: {}", e))?;
    if bytes.len() < 4096 || &bytes[..4] != b"PK\x03\x04" {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!(
            "Downloaded file for {} is not a valid JAR archive ({} bytes).",
            spec.jar_filename,
            bytes.len()
        ));
    }

    std::fs::rename(&tmp, &dest)
        .map_err(|e| format!("Failed to finalize JAR {}: {}", dest.display(), e))?;
    Ok(dest)
}

/// Detects an installed `java` executable (honors optional custom path, then `JAVA_HOME`, then `PATH`).
pub fn detect_java_binary(custom_path: &str) -> Option<String> {
    if !custom_path.trim().is_empty() && Path::new(custom_path.trim()).exists() {
        return Some(custom_path.trim().to_string());
    }
    if let Ok(jh) = std::env::var("JAVA_HOME") {
        let exe = if cfg!(windows) { "java.exe" } else { "java" };
        let cand = Path::new(jh.trim()).join("bin").join(exe);
        if cand.exists() {
            return Some(cand.to_string_lossy().to_string());
        }
    }
    let probe = if cfg!(windows) { "java.exe" } else { "java" };
    let mut cmd = Command::new(probe);
    cmd.arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.status().ok().map(|_| probe.to_string())
}

/// Returns a helpful probe string (e.g., `"Java 21.0.2 found"` or install guidance).
pub fn probe_java_version(custom_path: &str) -> Result<String, String> {
    let java = detect_java_binary(custom_path).ok_or_else(|| {
        "Java runtime (`java`) not found. Install Eclipse Temurin JDK 11+ (e.g., `winget install EclipseAdoptium.Temurin.21.JDK`) or set a custom `java` path."
            .to_string()
    })?;
    let mut cmd = Command::new(&java);
    cmd.arg("-version");
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd
        .output()
        .map_err(|e| format!("Failed to invoke `{}`: {}", java, e))?;
    let text = format!(
        "{} {}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    let first = text.lines().next().unwrap_or("Java detected").trim();
    Ok(format!("{} ({})", first, java))
}

/// Builds a standard JDBC URL for any `ConnectionProfile` (or returns `jdbc_url_override` verbatim).
pub fn build_default_jdbc_url(profile: &ConnectionProfile) -> String {
    if !profile.auth.jdbc_url_override.trim().is_empty() {
        return profile.auth.jdbc_url_override.trim().to_string();
    }
    let host = profile.host.trim();
    let port = if profile.port == 0 {
        profile.engine.default_port()
    } else {
        profile.port
    };
    let db = profile.database.trim();
    match profile.engine {
        EngineKind::Oracle => match profile.auth.oracle_connect_kind {
            OracleConnectKind::Sid => format!("jdbc:oracle:thin:@{}:{}:{}", host, port, db),
            OracleConnectKind::TnsDescriptor => format!("jdbc:oracle:thin:@{}", db),
            OracleConnectKind::TnsAlias => {
                if !profile.auth.tns_admin_path.trim().is_empty() {
                    format!(
                        "jdbc:oracle:thin:@{}?TNS_ADMIN={}",
                        db,
                        profile.auth.tns_admin_path.trim()
                    )
                } else {
                    format!("jdbc:oracle:thin:@{}", db)
                }
            }
            OracleConnectKind::ServiceName => {
                let svc = if db.is_empty() { "FREEPDB1" } else { db };
                format!("jdbc:oracle:thin:@//{}:{}/{}", host, port, svc)
            }
        },
        e if e.is_postgres_wire() => format!("jdbc:postgresql://{}:{}/{}", host, port, db),
        e if e.is_mysql_wire() => {
            let scheme = if e == EngineKind::MariaDb { "mariadb" } else { "mysql" };
            format!("jdbc:{}://{}:{}/{}", scheme, host, port, db)
        }
        e if e.is_tds_wire() => {
            let mut u = format!("jdbc:sqlserver://{}:{}", host, port);
            if !db.is_empty() {
                u.push_str(&format!(";databaseName={}", db));
            }
            if profile.trust_server_cert {
                u.push_str(";trustServerCertificate=true");
            }
            u
        }
        EngineKind::Trino => format!("jdbc:trino://{}:{}/{}", host, port, db),
        EngineKind::Snowflake => format!("jdbc:snowflake://{}/?db={}", host, db),
        EngineKind::Databricks => format!(
            "jdbc:databricks://{}:443/default;transportMode=http;ssl=1;httpPath={}",
            host, db
        ),
        EngineKind::ClickHouse => format!("jdbc:clickhouse://{}:{}/{}", host, port, db),
        EngineKind::Sqlite => format!("jdbc:sqlite:{}", profile.file_path.trim()),
        EngineKind::DuckDb => format!("jdbc:duckdb:{}", profile.file_path.trim()),
        _ => format!("jdbc:{}://{}:{}/{}", profile.engine.short_badge().to_lowercase(), host, port, db),
    }
}

/// Expands jar paths (files and directories) into a single JVM classpath string.
fn expand_jdbc_classpath(jar_spec: &str) -> String {
    let split_sep = if cfg!(windows) { ';' } else { ':' };
    let join_sep = if cfg!(windows) { ";" } else { ":" };
    let mut parts: Vec<String> = Vec::new();
    for raw in jar_spec.split(split_sep) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let p = Path::new(trimmed);
        if p.is_dir() {
            if let Ok(entries) = std::fs::read_dir(p) {
                for ent in entries.flatten() {
                    let ep = ent.path();
                    if ep
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.eq_ignore_ascii_case("jar"))
                        .unwrap_or(false)
                    {
                        parts.push(ep.to_string_lossy().to_string());
                    }
                }
            }
        } else {
            parts.push(trimmed.to_string());
        }
    }
    parts.join(join_sep)
}

fn ensure_bridge_java_target(java_bin: &str) -> Result<(PathBuf, bool), String> {
    let dir = config_dir().join("jdbc");
    std::fs::create_dir_all(&dir).map_err(|e| format!("Failed to create JDBC dir: {}", e))?;
    let java_file = dir.join("DataAnvilJdbcBridge.java");
    let class_file = dir.join("DataAnvilJdbcBridge.class");
    let needs_write = std::fs::read_to_string(&java_file)
        .map(|existing| existing != JDBC_BRIDGE_JAVA)
        .unwrap_or(true);
    if needs_write {
        let _ = std::fs::remove_file(&class_file);
        std::fs::write(&java_file, JDBC_BRIDGE_JAVA)
            .map_err(|e| format!("Failed to write JDBC bridge source: {}", e))?;
    }
    // Pre-compile once to `.class` if `javac` is available (skips ~1.5s JEP-330 compile on every connect!)
    if !class_file.exists() {
        let javac_cand = Path::new(java_bin)
            .parent()
            .map(|p| p.join(if cfg!(windows) { "javac.exe" } else { "javac" }))
            .filter(|p| p.exists())
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| if cfg!(windows) { "javac.exe" } else { "javac" }.to_string());
        let mut jc = Command::new(javac_cand);
        jc.arg("-d")
            .arg(&dir)
            .arg(&java_file)
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        jc.creation_flags(CREATE_NO_WINDOW);
        let _ = jc.status();
    }
    if class_file.exists() {
        Ok((dir, true))
    } else {
        Ok((java_file, false))
    }
}

/// Live external JDBC session backed by a lightweight `java` subprocess.
pub struct JdbcSession {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    server_version: String,
    default_db: String,
    engine: EngineKind,
    query_timeout_secs: u64,
}

impl Drop for JdbcSession {
    fn drop(&mut self) {
        let _ = writeln!(self.stdin, "{{\"op\":\"close\"}}");
        let _ = self.stdin.flush();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl JdbcSession {
    pub fn connect(profile: &ConnectionProfile) -> Result<Self, String> {
        let java = detect_java_binary(&profile.auth.java_path).ok_or_else(|| {
            "JDBC Driver Mode requires Java 11+ (`java` not found in PATH or JAVA_HOME). Install Eclipse Temurin JDK 11+ or switch Driver Mode to Native Rust."
                .to_string()
        })?;
        let (bridge_target, is_compiled_class) = ensure_bridge_java_target(&java)?;
        let cp = expand_jdbc_classpath(&profile.auth.jdbc_jar_paths);
        let join_sep = if cfg!(windows) { ";" } else { ":" };

        let mut cmd = Command::new(&java);
        if is_compiled_class {
            let full_cp = if cp.is_empty() {
                bridge_target.to_string_lossy().to_string()
            } else {
                format!("{}{}{}", bridge_target.to_string_lossy(), join_sep, cp)
            };
            cmd.arg("-cp").arg(full_cp).arg("DataAnvilJdbcBridge");
        } else {
            if !cp.is_empty() {
                cmd.arg("-cp").arg(&cp);
            }
            cmd.arg(&bridge_target);
        }
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed to start JDBC bridge (`{}`): {}", java, e))?;
        let stdin = child.stdin.take().ok_or("Failed to open JDBC stdin")?;
        let stdout = BufReader::new(child.stdout.take().ok_or("Failed to open JDBC stdout")?);

        let mut sess = Self {
            child,
            stdin,
            stdout,
            server_version: format!("JDBC ({})", profile.engine.label()),
            default_db: profile.database.trim().to_string(),
            engine: profile.engine,
            query_timeout_secs: profile.query_timeout_secs,
        };

        let url = build_default_jdbc_url(profile);
        let mut req = json!({
            "op": "connect",
            "url": url,
            "driver": profile.auth.jdbc_driver_class.trim(),
            "user": profile.username.trim(),
            "password": profile.password,
        });

        // Pass Oracle privilege & TNS_ADMIN + arbitrary DBeaver-style driver_properties
        let mut extra_keys: Vec<String> = Vec::new();
        if let Some(obj) = req.as_object_mut() {
            if profile.engine == EngineKind::Oracle && profile.auth.oracle_privilege != OraclePrivilege::Default {
                let role_str = match profile.auth.oracle_privilege {
                    OraclePrivilege::SysDba => "SYSDBA",
                    OraclePrivilege::SysOper => "SYSOPER",
                    OraclePrivilege::SysBackup => "SYSBACKUP",
                    OraclePrivilege::SysDg => "SYSDG",
                    OraclePrivilege::SysKm => "SYSKM",
                    OraclePrivilege::SysAsm => "SYSASM",
                    OraclePrivilege::SysRac => "SYSRAC",
                    OraclePrivilege::Default => "",
                };
                if !role_str.is_empty() {
                    extra_keys.push("internal_logon".into());
                    obj.insert("p_internal_logon".into(), Value::String(role_str.to_string()));
                }
            }
            for (k, v) in &profile.auth.driver_properties {
                if !k.trim().is_empty() {
                    extra_keys.push(k.trim().to_string());
                    obj.insert(format!("p_{}", k.trim()), Value::String(v.clone()));
                }
            }
            if !extra_keys.is_empty() {
                obj.insert("prop_keys".into(), Value::String(extra_keys.join("\u{001f}")));
            }
        }

        let reply = sess.roundtrip(&req)?;
        if let Some(v) = reply.get("version").and_then(|v| v.as_str()) {
            sess.server_version = format!("{} (JDBC)", v);
        }
        Ok(sess)
    }

    fn roundtrip(&mut self, req: &Value) -> Result<Value, String> {
        let line = serde_json::to_string(req).map_err(|e| e.to_string())?;
        writeln!(self.stdin, "{}", line).map_err(|e| format!("JDBC bridge write error: {}", e))?;
        self.stdin
            .flush()
            .map_err(|e| format!("JDBC bridge flush error: {}", e))?;
        let mut resp = String::new();
        let n = self
            .stdout
            .read_line(&mut resp)
            .map_err(|e| format!("JDBC bridge read error: {}", e))?;
        if n == 0 {
            return Err("JDBC bridge process exited unexpectedly. Verify Java 11+ and your JDBC driver `.jar` path.".into());
        }
        let val: Value = serde_json::from_str(resp.trim())
            .map_err(|e| format!("Invalid JDBC bridge JSON ({}): {}", resp.trim(), e))?;
        if !val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
            let msg = val
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("Unknown JDBC error");
            return Err(format!("JDBC error: {}", msg));
        }
        Ok(val)
    }

    pub fn introspect(&mut self) -> Result<SchemaGraph, String> {
        let cats = self
            .roundtrip(&json!({ "op": "catalogs" }))
            .ok()
            .and_then(|v| {
                v.get("items").and_then(|a| a.as_array()).map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect::<Vec<_>>()
                })
            })
            .unwrap_or_default();
        let schemas = self
            .roundtrip(&json!({ "op": "schemas", "catalog": "" }))
            .ok()
            .and_then(|v| {
                v.get("items").and_then(|a| a.as_array()).map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect::<Vec<_>>()
                })
            })
            .unwrap_or_default();
        Ok(SchemaGraph {
            database_name: if self.default_db.is_empty() {
                self.engine.label().to_string()
            } else {
                self.default_db.clone()
            },
            server_version: self.server_version.clone(),
            databases: if !cats.is_empty() { cats } else { schemas.clone() },
            schemas,
            catalog_schemas: Default::default(),
            tables: Vec::new(),
            foreign_keys: Vec::new(),
            indexes: Vec::new(),
            triggers: Vec::new(),
        })
    }

    pub fn list_catalog_schemas(&mut self, catalog: &str) -> Result<Vec<String>, String> {
        let v = self.roundtrip(&json!({ "op": "schemas", "catalog": catalog }))?;
        Ok(v.get("items")
            .and_then(|a| a.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default())
    }

    pub fn list_schema_tables(&mut self, target_key: &str) -> Result<Vec<TableMeta>, String> {
        let (cat, sch) = match target_key.split_once('.') {
            Some((c, s)) => (c, s),
            None => ("", target_key),
        };
        let v = self.roundtrip(&json!({ "op": "tables", "catalog": cat, "schema": sch }))?;
        Ok(v.get("tables")
            .and_then(|a| a.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|t| {
                        let name = t.get("name")?.as_str()?.to_string();
                        let schema = t
                            .get("schema")
                            .and_then(|s| s.as_str())
                            .unwrap_or(target_key)
                            .to_string();
                        let is_view = t.get("is_view").and_then(|b| b.as_bool()).unwrap_or(false);
                        Some(TableMeta {
                            schema,
                            name,
                            is_view,
                            row_count_estimate: None,
                            size_bytes: None,
                            columns: Vec::new(),
                            ddl: None,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    pub fn list_table_columns(
        &mut self,
        schema: &str,
        table: &str,
    ) -> Result<(Vec<ColumnMeta>, Vec<IndexMeta>), String> {
        let (cat, sch) = match schema.split_once('.') {
            Some((c, s)) => (c, s),
            None => ("", schema),
        };
        let v = self.roundtrip(&json!({
            "op": "columns",
            "catalog": cat,
            "schema": sch,
            "table": table
        }))?;
        let cols = v
            .get("columns")
            .and_then(|a| a.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|c| {
                        Some(ColumnMeta {
                            name: c.get("name")?.as_str()?.to_string(),
                            data_type: c.get("type").and_then(|x| x.as_str()).unwrap_or("VARCHAR").to_string(),
                            nullable: c.get("nullable").and_then(|x| x.as_bool()).unwrap_or(true),
                            is_primary_key: c.get("pk").and_then(|x| x.as_bool()).unwrap_or(false),
                            is_foreign_key: false,
                            default_value: None,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok((cols, Vec::new()))
    }

    pub fn execute_query(
        &mut self,
        sql: &str,
        src_schema: Option<String>,
        src_table: Option<String>,
    ) -> Result<QueryResult, String> {
        let started = Instant::now();
        let trimmed_raw = sql.trim().trim_end_matches('/').trim();
        let trimmed = if crate::db::oracle::is_plsql_block(trimmed_raw) {
            if trimmed_raw.ends_with(';') {
                trimmed_raw.to_string()
            } else {
                format!("{};", trimmed_raw)
            }
        } else {
            trimmed_raw.trim_end_matches(';').trim().to_string()
        };
        let v = self.roundtrip(&json!({
            "op": "query",
            "sql": trimmed,
            "timeout": if self.query_timeout_secs == 0 { 120 } else { self.query_timeout_secs.max(5) }.to_string()
        }))?;
        let columns: Vec<String> = v
            .get("columns")
            .and_then(|a| a.as_array())
            .map(|arr| arr.iter().filter_map(|c| c.as_str().map(String::from)).collect())
            .unwrap_or_default();
        let rows: Vec<Vec<CellValue>> = v
            .get("rows")
            .and_then(|a| a.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|r| r.as_array())
                    .map(|row| row.iter().map(crate::db::sql_to_nosql::json_to_cell).collect())
                    .collect()
            })
            .unwrap_or_default();
        let elapsed_ms = v
            .get("ms")
            .and_then(|x| x.as_u64())
            .unwrap_or_else(|| started.elapsed().as_millis() as u64);
        let message = if !columns.is_empty() {
            format!("{} row(s) returned (JDBC)", rows.len())
        } else {
            let aff = v.get("affected").and_then(|x| x.as_i64()).unwrap_or(0);
            format!("{} row(s) affected (JDBC)", aff)
        };
        Ok(QueryResult {
            columns,
            rows,
            elapsed_ms,
            message,
            sql: sql.to_string(),
            source_schema: src_schema,
            source_table: src_table,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_jdbc_urls_for_all_major_engines() {
        let mut ora = ConnectionProfile::new_default(EngineKind::Oracle);
        ora.host = "ora.corp".into();
        ora.port = 1521;
        ora.database = "ORCLPDB1".into();
        assert_eq!(build_default_jdbc_url(&ora), "jdbc:oracle:thin:@//ora.corp:1521/ORCLPDB1");

        ora.auth.oracle_connect_kind = OracleConnectKind::Sid;
        ora.database = "XE".into();
        assert_eq!(build_default_jdbc_url(&ora), "jdbc:oracle:thin:@ora.corp:1521:XE");

        let mut pg = ConnectionProfile::new_default(EngineKind::Postgres);
        pg.host = "pg.local".into();
        pg.port = 5432;
        pg.database = "app".into();
        assert_eq!(build_default_jdbc_url(&pg), "jdbc:postgresql://pg.local:5432/app");

        let mut ms = ConnectionProfile::new_default(EngineKind::MsSql);
        ms.host = "sql.corp".into();
        ms.port = 1433;
        ms.database = "Sales".into();
        assert_eq!(
            build_default_jdbc_url(&ms),
            "jdbc:sqlserver://sql.corp:1433;databaseName=Sales;trustServerCertificate=true"
        );

        let ora_spec = find_driver_for_engine(EngineKind::Oracle).expect("oracle jdbc spec");
        assert_eq!(ora_spec.driver_class, "oracle.jdbc.OracleDriver");
        assert!(ora_spec.download_url.starts_with("https://repo1.maven.org/"));
        assert!(find_driver_for_engine(EngineKind::Trino).is_some());
    }
}
