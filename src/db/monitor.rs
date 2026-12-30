// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

//! Live Server Monitor — active sessions, running queries, kill commands, and disk usage.

use crate::models::{ActiveSessionInfo, EngineKind, QueryResult, TableSizeInfo};

pub fn format_bytes_pretty(bytes: i64) -> String {
    let b = bytes.max(0) as f64;
    if b >= 1_073_741_824.0 {
        format!("{:.2} GB", b / 1_073_741_824.0)
    } else if b >= 1_048_576.0 {
        format!("{:.2} MB", b / 1_048_576.0)
    } else if b >= 1024.0 {
        format!("{:.1} KB", b / 1024.0)
    } else {
        format!("{} B", bytes.max(0))
    }
}

pub fn active_sessions_sql(engine: EngineKind) -> Option<&'static str> {
    if engine.is_postgres_wire() {
        Some(
            "SELECT pid::text AS pid, \
             COALESCE(usename, '') AS username, \
             COALESCE(datname, '') AS db, \
             COALESCE(state, 'idle') AS state, \
             COALESCE(ROUND(EXTRACT(EPOCH FROM (now() - query_start))::numeric, 1)::text, '0') AS duration_s, \
             COALESCE(wait_event_type || ':' || wait_event, client_addr::text, 'local') AS wait_info, \
             COALESCE(query, '') AS query \
             FROM pg_stat_activity \
             ORDER BY (state = 'active') DESC, query_start DESC NULLS LAST \
             LIMIT 100",
        )
    } else if engine.is_mysql_wire() {
        Some("SHOW FULL PROCESSLIST")
    } else if engine.is_tds_wire() {
        Some(
            "SELECT CAST(s.session_id AS NVARCHAR(20)) AS pid, \
             ISNULL(s.login_name, '') AS username, \
             ISNULL(DB_NAME(s.database_id), '') AS db, \
             ISNULL(r.status, s.status) AS state, \
             CAST(ISNULL(r.total_elapsed_time / 1000, 0) AS NVARCHAR(20)) AS duration_s, \
             ISNULL(r.wait_type, ISNULL(s.host_name, '')) AS wait_info, \
             ISNULL(SUBSTRING(t.text, 1, 500), '') AS query \
             FROM sys.dm_exec_sessions s \
             LEFT JOIN sys.dm_exec_requests r ON s.session_id = r.session_id \
             OUTER APPLY sys.dm_exec_sql_text(r.sql_handle) t \
             WHERE s.is_user_process = 1 \
             ORDER BY r.total_elapsed_time DESC, s.session_id ASC",
        )
    } else if engine == EngineKind::Oracle {
        Some(
            "SELECT TO_CHAR(s.sid) || ',' || TO_CHAR(s.serial#) AS pid, \
             NVL(s.username, 'BACKGROUND') AS username, \
             NVL(s.schemaname, '') AS db, \
             NVL(s.status, 'INACTIVE') AS state, \
             TO_CHAR(NVL(s.last_call_et, 0)) AS duration_s, \
             NVL(s.event, NVL(s.machine, '')) AS wait_info, \
             NVL(q.sql_text, '') AS query \
             FROM v$session s \
             LEFT JOIN v$sql q ON s.sql_id = q.sql_id AND q.child_number = 0 \
             WHERE s.type = 'USER' \
             ORDER BY (CASE WHEN s.status = 'ACTIVE' THEN 0 ELSE 1 END), s.last_call_et DESC",
        )
    } else {
        None
    }
}

pub fn table_sizes_sql(engine: EngineKind, database: &str) -> Option<String> {
    if engine.is_postgres_wire() {
        Some(
            "SELECT (schemaname || '.' || relname) AS name, \
             COALESCE(n_live_tup, 0)::bigint AS rows_est, \
             pg_total_relation_size(relid)::bigint AS size_bytes \
             FROM pg_stat_user_tables \
             ORDER BY size_bytes DESC LIMIT 50"
                .into(),
        )
    } else if engine.is_mysql_wire() {
        let db = database.replace('\'', "''");
        Some(format!(
            "SELECT TABLE_NAME AS name, \
             COALESCE(TABLE_ROWS, 0) AS rows_est, \
             COALESCE(DATA_LENGTH + INDEX_LENGTH, 0) AS size_bytes \
             FROM information_schema.TABLES \
             WHERE TABLE_SCHEMA = '{}' \
             ORDER BY size_bytes DESC LIMIT 50",
            db
        ))
    } else if engine.is_tds_wire() {
        Some(
            "SELECT (s.name + '.' + t.name) AS name, \
             SUM(CASE WHEN p.index_id IN (0, 1) THEN p.rows ELSE 0 END) AS rows_est, \
             COALESCE(SUM(au.total_pages), 0) * 8192 AS size_bytes \
             FROM sys.tables t \
             INNER JOIN sys.schemas s ON t.schema_id = s.schema_id \
             INNER JOIN sys.partitions p ON t.object_id = p.object_id \
             LEFT JOIN ( \
                 SELECT container_id, SUM(total_pages) AS total_pages \
                 FROM sys.allocation_units \
                 GROUP BY container_id \
             ) au ON p.partition_id = au.container_id \
             GROUP BY s.name, t.name \
             ORDER BY size_bytes DESC"
                .into(),
        )
    } else if engine == EngineKind::Oracle {
        Some(
            "SELECT owner || '.' || table_name AS name, \
             NVL(num_rows, 0) AS rows_est, \
             NVL(blocks, 0) * 8192 AS size_bytes \
             FROM all_tables \
             WHERE owner NOT IN ('SYS', 'SYSTEM', 'OUTLN', 'XDB', 'WMSYS', 'CTXSYS', 'MDSYS', 'ORDSYS') \
               AND ROWNUM <= 50"
                .into(),
        )
    } else {
        None
    }
}

pub fn build_kill_session_sql(engine: EngineKind, pid: &str) -> Result<String, String> {
    if engine == EngineKind::Oracle {
        let parts: Vec<String> = pid
            .split(',')
            .map(|p| p.chars().filter(|c| c.is_ascii_digit()).collect::<String>())
            .filter(|p| !p.is_empty())
            .collect();
        if parts.len() == 2 {
            return Ok(format!(
                "ALTER SYSTEM KILL SESSION '{},{}' IMMEDIATE;",
                parts[0], parts[1]
            ));
        }
        return Err(format!(
            "Invalid Oracle session 'sid,serial#': '{}'",
            pid
        ));
    }
    let clean: String = pid.chars().filter(|c| c.is_ascii_digit()).collect();
    if clean.is_empty() {
        return Err(format!("Invalid numeric session PID '{}'", pid));
    }
    if engine.is_postgres_wire() {
        Ok(format!("SELECT pg_terminate_backend({});", clean))
    } else if engine.is_mysql_wire() || engine.is_tds_wire() {
        Ok(format!("KILL {};", clean))
    } else {
        Err(format!(
            "Kill session is not supported for {}.",
            engine.label()
        ))
    }
}

pub fn parse_sessions_result(engine: EngineKind, res: &QueryResult) -> Vec<ActiveSessionInfo> {
    let cell = |row: &[crate::models::CellValue], idx: usize| -> String {
        row.get(idx)
            .map(|c| {
                let s = c.display_text();
                if s == "NULL" { String::new() } else { s }
            })
            .unwrap_or_default()
    };

    if engine.is_mysql_wire() {
        // SHOW FULL PROCESSLIST columns: Id, User, Host, db, Command, Time, State, Info
        return res
            .rows
            .iter()
            .map(|r| {
                let pid = cell(r, 0);
                ActiveSessionInfo {
                    pid,
                    user: cell(r, 1),
                    wait_or_client: cell(r, 2),
                    database: cell(r, 3),
                    state: {
                        let cmd = cell(r, 4);
                        let st = cell(r, 6);
                        if st.is_empty() { cmd } else { format!("{} ({})", cmd, st) }
                    },
                    duration_sec: format!("{}s", cell(r, 5)),
                    query: cell(r, 7),
                    can_kill: true,
                }
            })
            .collect();
    }

    res.rows
        .iter()
        .map(|r| ActiveSessionInfo {
            pid: cell(r, 0),
            user: cell(r, 1),
            database: cell(r, 2),
            state: cell(r, 3),
            duration_sec: format!("{}s", cell(r, 4)),
            wait_or_client: cell(r, 5),
            query: cell(r, 6),
            can_kill: true,
        })
        .collect()
}

pub fn parse_table_sizes_result(res: &QueryResult) -> Vec<TableSizeInfo> {
    res.rows
        .iter()
        .map(|r| {
            let name = r.first().map(|c| c.display_text()).unwrap_or_default();
            let rows_est = r
                .get(1)
                .and_then(|c| c.as_f64())
                .map(|v| v as i64)
                .unwrap_or(0);
            let size_bytes = r
                .get(2)
                .and_then(|c| c.as_f64())
                .map(|v| v as i64)
                .unwrap_or(0);
            TableSizeInfo {
                name,
                rows_est,
                size_bytes,
                size_pretty: format_bytes_pretty(size_bytes),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_kill_sql_and_formats_sizes() {
        assert_eq!(
            build_kill_session_sql(EngineKind::Postgres, "42").unwrap(),
            "SELECT pg_terminate_backend(42);"
        );
        assert_eq!(
            build_kill_session_sql(EngineKind::MySql, "19").unwrap(),
            "KILL 19;"
        );
        assert_eq!(
            build_kill_session_sql(EngineKind::MsSql, "55").unwrap(),
            "KILL 55;"
        );
        assert_eq!(
            build_kill_session_sql(EngineKind::Oracle, "142,8831").unwrap(),
            "ALTER SYSTEM KILL SESSION '142,8831' IMMEDIATE;"
        );
        assert_eq!(format_bytes_pretty(2_097_152), "2.00 MB");
    }
}
