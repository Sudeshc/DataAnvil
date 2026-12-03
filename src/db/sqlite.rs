// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::models::{
    CellValue, ColumnMeta, ForeignKeyMeta, IndexMeta, QueryResult, SchemaGraph, TableMeta,
    TriggerMeta,
};
use rusqlite::{types::ValueRef, Connection};
use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

pub fn open_sqlite(path: &str) -> Result<Connection, String> {
    let conn = if path.trim().is_empty() || path.trim() == ":memory:" {
        Connection::open_in_memory()
    } else {
        Connection::open(path)
    }
    .map_err(|e| format!("SQLite open error: {}", e))?;

    let _ = conn.execute_batch("PRAGMA foreign_keys = ON;");
    Ok(conn)
}

pub fn introspect_sqlite(conn: &Connection, db_label: &str) -> Result<SchemaGraph, String> {
    let version: String = conn
        .query_row("SELECT sqlite_version()", [], |r| r.get(0))
        .unwrap_or_else(|_| "3.x".into());

    let mut stmt = conn
        .prepare(
            "SELECT name, type, sql FROM sqlite_master
             WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%'
             ORDER BY type ASC, name ASC",
        )
        .map_err(|e| format!("SQLite schema query failed: {}", e))?;

    let raw_tables: Vec<(String, bool, Option<String>)> = stmt
        .query_map([], |row| {
            let name: String = row.get(0)?;
            let kind: String = row.get(1)?;
            let ddl: Option<String> = row.get(2)?;
            Ok((name, kind.eq_ignore_ascii_case("view"), ddl))
        })
        .map_err(|e| format!("SQLite schema map failed: {}", e))?
        .filter_map(Result::ok)
        .collect();

    // Map explicit index SQL definitions from sqlite_master
    let mut index_sql_map: HashMap<String, String> = HashMap::new();
    if let Ok(mut idx_sql_stmt) =
        conn.prepare("SELECT name, sql FROM sqlite_master WHERE type = 'index' AND sql IS NOT NULL")
    {
        if let Ok(rows) = idx_sql_stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        }) {
            for (n, s) in rows.flatten() {
                index_sql_map.insert(n, s);
            }
        }
    }

    // Triggers
    let mut triggers = Vec::new();
    if let Ok(mut trig_stmt) =
        conn.prepare("SELECT name, tbl_name FROM sqlite_master WHERE type = 'trigger' ORDER BY tbl_name, name")
    {
        if let Ok(rows) = trig_stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        }) {
            for (name, table_name) in rows.flatten() {
                triggers.push(TriggerMeta {
                    name,
                    table_name,
                    timing_event: "TRIGGER".into(),
                });
            }
        }
    }

    let mut tables = Vec::new();
    let mut foreign_keys = Vec::new();
    let mut indexes = Vec::new();

    for (table_name, is_view, table_ddl) in raw_tables {
        let escaped = table_name.replace('"', "\"\"");

        // Foreign keys
        let mut fk_cols = std::collections::HashSet::new();
        if !is_view {
            if let Ok(mut fk_stmt) =
                conn.prepare(&format!("PRAGMA foreign_key_list(\"{}\")", escaped))
            {
                let rows = fk_stmt
                    .query_map([], |r| {
                        let id: i64 = r.get(0)?;
                        let to_table: String = r.get(2)?;
                        let from_col: String = r.get(3)?;
                        let to_col: String = r.get(4)?;
                        Ok((id, to_table, from_col, to_col))
                    })
                    .ok();
                if let Some(iter) = rows {
                    for item in iter.flatten() {
                        fk_cols.insert(item.2.clone());
                        foreign_keys.push(ForeignKeyMeta {
                            name: format!("fk_{}_{}", table_name, item.0),
                            from_schema: "main".into(),
                            from_table: table_name.clone(),
                            from_column: item.2,
                            to_schema: "main".into(),
                            to_table: item.1,
                            to_column: item.3,
                        });
                    }
                }
            }

            // Indexes via PRAGMA index_list + PRAGMA index_info
            if let Ok(mut il_stmt) = conn.prepare(&format!("PRAGMA index_list(\"{}\")", escaped)) {
                let raw_idxs: Vec<(String, bool, String)> = il_stmt
                    .query_map([], |r| {
                        let name: String = r.get(1)?;
                        let unique: i64 = r.get(2)?;
                        let origin: String = r.get::<_, Option<String>>(3)?.unwrap_or_default();
                        Ok((name, unique != 0, origin))
                    })
                    .ok()
                    .map(|it| it.flatten().collect())
                    .unwrap_or_default();

                for (idx_name, is_unique, origin) in raw_idxs {
                    let idx_esc = idx_name.replace('"', "\"\"");
                    let cols: Vec<String> = conn
                        .prepare(&format!("PRAGMA index_info(\"{}\")", idx_esc))
                        .ok()
                        .and_then(|mut s| {
                            s.query_map([], |r| r.get::<_, Option<String>>(2))
                                .ok()
                                .map(|it| it.flatten().flatten().collect())
                        })
                        .unwrap_or_default();
                    let is_primary = origin.eq_ignore_ascii_case("pk");
                    let def = index_sql_map.get(&idx_name).cloned().unwrap_or_else(|| {
                        format!(
                            "CREATE {}INDEX \"{}\" ON \"{}\" ({})",
                            if is_unique { "UNIQUE " } else { "" },
                            idx_name,
                            table_name,
                            cols.join(", ")
                        )
                    });
                    indexes.push(IndexMeta {
                        name: idx_name,
                        table_schema: "main".into(),
                        table_name: table_name.clone(),
                        columns: cols,
                        is_primary,
                        is_unique,
                        method: "BTREE".into(),
                        definition: def,
                    });
                }
            }
        }

        // Columns
        let mut columns = Vec::new();
        if let Ok(mut col_stmt) = conn.prepare(&format!("PRAGMA table_info(\"{}\")", escaped)) {
            if let Ok(iter) = col_stmt.query_map([], |r| {
                let col_name: String = r.get(1)?;
                let col_type: String = r.get::<_, Option<String>>(2)?.unwrap_or_default();
                let not_null: i64 = r.get(3)?;
                let dflt: Option<String> = r.get(4)?;
                let pk: i64 = r.get(5)?;
                Ok(ColumnMeta {
                    is_foreign_key: fk_cols.contains(&col_name),
                    name: col_name,
                    data_type: if col_type.is_empty() {
                        "ANY".into()
                    } else {
                        col_type
                    },
                    nullable: not_null == 0,
                    is_primary_key: pk > 0,
                    default_value: dflt,
                })
            }) {
                columns = iter.flatten().collect();
            }
        }

        // Synthesize implicit rowid primary key index if SQLite omitted it from index_list
        let pk_cols: Vec<String> = columns
            .iter()
            .filter(|c| c.is_primary_key)
            .map(|c| c.name.clone())
            .collect();
        if !pk_cols.is_empty()
            && !indexes
                .iter()
                .any(|ix| ix.table_name == table_name && ix.is_primary)
        {
            indexes.insert(
                0,
                IndexMeta {
                    name: format!("{}_pkey", table_name),
                    table_schema: "main".into(),
                    table_name: table_name.clone(),
                    columns: pk_cols.clone(),
                    is_primary: true,
                    is_unique: true,
                    method: "ROWID/BTREE".into(),
                    definition: format!("PRIMARY KEY ({})", pk_cols.join(", ")),
                },
            );
        }

        let row_count_estimate = if !is_view {
            conn.query_row(
                &format!("SELECT COUNT(*) FROM \"{}\"", escaped),
                [],
                |r| r.get::<_, i64>(0),
            )
            .ok()
        } else {
            None
        };

        tables.push(TableMeta {
            schema: "main".into(),
            name: table_name,
            is_view,
            row_count_estimate,
            columns,
            ddl: table_ddl,
        });
    }

    Ok(SchemaGraph {
        database_name: db_label.to_string(),
        server_version: format!("SQLite {}", version),
        databases: vec!["main".into()],
        tables,
        foreign_keys,
        indexes,
        triggers,
    })
}

pub fn execute_sqlite_query(
    conn: &Connection,
    sql: &str,
    source_table: Option<String>,
) -> Result<QueryResult, String> {
    let started = Instant::now();
    let trimmed = sql.trim();
    let upper = trimmed.to_uppercase();

    // Multi-statement script execution if there are multiple statements separated by `;`
    let non_empty_stmts: Vec<&str> = trimmed
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with("--"))
        .collect();
    if non_empty_stmts.len() > 1
        && !upper.starts_with("SELECT")
        && !upper.starts_with("WITH")
        && !upper.starts_with("PRAGMA")
        && !upper.starts_with("EXPLAIN")
    {
        conn.execute_batch(trimmed)
            .map_err(|e| format!("SQLite batch error: {}", e))?;
        let elapsed_ms = started.elapsed().as_millis() as u64;
        return Ok(QueryResult {
            columns: vec!["Status".into()],
            rows: vec![vec![CellValue::Text(format!(
                "Executed {} statements successfully",
                non_empty_stmts.len()
            ))]],
            elapsed_ms,
            message: format!(
                "Executed {} statements in {} ms",
                non_empty_stmts.len(),
                elapsed_ms
            ),
            source_schema: None,
            source_table: None,
            sql: sql.to_string(),
        });
    }

    let mut stmt = conn
        .prepare(trimmed)
        .map_err(|e| format!("SQLite prepare error: {}", e))?;

    let col_count = stmt.column_count();
    if col_count == 0 {
        let affected = stmt
            .execute([])
            .map_err(|e| format!("SQLite execute error: {}", e))? as u64;
        let elapsed_ms = started.elapsed().as_millis() as u64;
        return Ok(QueryResult {
            columns: vec!["Result".into(), "Rows Affected".into()],
            rows: vec![vec![
                CellValue::Text("OK".into()),
                CellValue::Int(affected as i64),
            ]],
            elapsed_ms,
            message: format!("{} row(s) affected in {} ms", affected, elapsed_ms),
            source_schema: None,
            source_table: None,
            sql: sql.to_string(),
        });
    }

    let columns: Vec<String> = stmt.column_names().into_iter().map(String::from).collect();
    let mut rows = Vec::new();
    let mut raw_rows = stmt
        .query([])
        .map_err(|e| format!("SQLite query error: {}", e))?;

    while let Some(row) = raw_rows
        .next()
        .map_err(|e| format!("SQLite row read error: {}", e))?
    {
        let mut cells = Vec::with_capacity(col_count);
        for i in 0..col_count {
            let val = match row.get_ref_unwrap(i) {
                ValueRef::Null => CellValue::Null,
                ValueRef::Integer(v) => CellValue::Int(v),
                ValueRef::Real(v) => CellValue::Float(v),
                ValueRef::Text(bytes) => {
                    CellValue::Text(String::from_utf8_lossy(bytes).to_string())
                }
                ValueRef::Blob(b) => CellValue::Bytes(b.to_vec()),
            };
            cells.push(val);
        }
        rows.push(cells);
    }

    let elapsed_ms = started.elapsed().as_millis() as u64;
    let count = rows.len();
    Ok(QueryResult {
        columns,
        rows,
        elapsed_ms,
        message: format!("{} row(s) returned in {} ms", count, elapsed_ms),
        source_schema: Some("main".into()),
        source_table,
        sql: sql.to_string(),
    })
}

/// Creates a rich multi-table sample E-Commerce SQLite database with foreign keys, JSON fields,
/// views, and analytics data so users can immediately explore ER diagrams, charts, and profiling.
pub fn create_sample_database(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if path.exists() {
        let _ = std::fs::remove_file(path);
    }
    let conn = Connection::open(path).map_err(|e| format!("Cannot create sample DB: {}", e))?;

    let schema_and_seed = r#"
PRAGMA foreign_keys = ON;

CREATE TABLE categories (
    category_id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE,
    department TEXT NOT NULL,
    margin_target REAL NOT NULL
);

CREATE TABLE customers (
    customer_id INTEGER PRIMARY KEY AUTOINCREMENT,
    full_name TEXT NOT NULL,
    email TEXT NOT NULL UNIQUE,
    country TEXT NOT NULL,
    tier TEXT NOT NULL DEFAULT 'Standard',
    signup_date TEXT NOT NULL,
    preferences_json TEXT
);

CREATE TABLE products (
    product_id INTEGER PRIMARY KEY AUTOINCREMENT,
    category_id INTEGER NOT NULL,
    sku TEXT NOT NULL UNIQUE,
    product_name TEXT NOT NULL,
    unit_price REAL NOT NULL,
    stock_qty INTEGER NOT NULL,
    active INTEGER NOT NULL DEFAULT 1,
    specs_json TEXT,
    FOREIGN KEY (category_id) REFERENCES categories(category_id)
);

CREATE TABLE orders (
    order_id INTEGER PRIMARY KEY AUTOINCREMENT,
    customer_id INTEGER NOT NULL,
    order_date TEXT NOT NULL,
    status TEXT NOT NULL,
    payment_method TEXT NOT NULL,
    total_amount REAL NOT NULL,
    FOREIGN KEY (customer_id) REFERENCES customers(customer_id)
);

CREATE TABLE order_items (
    order_item_id INTEGER PRIMARY KEY AUTOINCREMENT,
    order_id INTEGER NOT NULL,
    product_id INTEGER NOT NULL,
    quantity INTEGER NOT NULL,
    unit_price REAL NOT NULL,
    discount_pct REAL NOT NULL DEFAULT 0.0,
    FOREIGN KEY (order_id) REFERENCES orders(order_id),
    FOREIGN KEY (product_id) REFERENCES products(product_id)
);

CREATE TABLE reviews (
    review_id INTEGER PRIMARY KEY AUTOINCREMENT,
    product_id INTEGER NOT NULL,
    customer_id INTEGER NOT NULL,
    rating INTEGER NOT NULL,
    headline TEXT NOT NULL,
    comment TEXT,
    created_at TEXT NOT NULL,
    FOREIGN KEY (product_id) REFERENCES products(product_id),
    FOREIGN KEY (customer_id) REFERENCES customers(customer_id)
);

CREATE VIEW v_category_revenue AS
SELECT
    c.name AS category,
    c.department,
    COUNT(DISTINCT oi.order_id) AS orders_count,
    SUM(oi.quantity) AS units_sold,
    ROUND(SUM(oi.quantity * oi.unit_price * (1.0 - oi.discount_pct / 100.0)), 2) AS net_revenue
FROM categories c
JOIN products p ON p.category_id = c.category_id
JOIN order_items oi ON oi.product_id = p.product_id
GROUP BY c.category_id
ORDER BY net_revenue DESC;

INSERT INTO categories (name, department, margin_target) VALUES
    ('Workstations', 'Hardware', 28.5),
    ('Monitors', 'Hardware', 24.0),
    ('Mechanical Keyboards', 'Peripherals', 42.0),
    ('Audio & Headsets', 'Peripherals', 38.0),
    ('Cloud Licenses', 'Software', 82.0),
    ('Dev Accessories', 'Peripherals', 48.0);

INSERT INTO customers (full_name, email, country, tier, signup_date, preferences_json) VALUES
    ('Aarav Patel', 'aarav.patel@example.com', 'United States', 'Enterprise', '2025-01-14', '{"theme":"dark","currency":"USD","alerts":true}'),
    ('Maya Lin', 'maya.lin@example.com', 'Canada', 'Pro', '2025-02-09', '{"theme":"dark","currency":"CAD","alerts":true}'),
    ('Liam O''Connor', 'liam.oconnor@example.com', 'United Kingdom', 'Enterprise', '2025-03-02', '{"theme":"light","currency":"GBP","alerts":false}'),
    ('Sofia Rossi', 'sofia.rossi@example.com', 'Germany', 'Pro', '2025-03-21', '{"theme":"dark","currency":"EUR","alerts":true}'),
    ('Noah Kim', 'noah.kim@example.com', 'United States', 'Standard', '2025-04-11', NULL),
    ('Elena Novak', 'elena.novak@example.com', 'Netherlands', 'Enterprise', '2025-05-05', '{"theme":"dark","currency":"EUR","beta":true}'),
    ('Lucas Silva', 'lucas.silva@example.com', 'Brazil', 'Standard', '2025-06-18', '{"theme":"light","currency":"BRL"}'),
    ('Priya Nair', 'priya.nair@example.com', 'India', 'Pro', '2025-07-22', '{"theme":"dark","currency":"INR","alerts":true}');

INSERT INTO products (category_id, sku, product_name, unit_price, stock_qty, active, specs_json) VALUES
    (1, 'WS-PRO-64', 'ForgeStation X1 (64GB / 2TB)', 2899.00, 14, 1, '{"cpu":"Ryzen 9","ram_gb":64,"nvme_tb":2}'),
    (1, 'WS-DEV-32', 'ForgeBook Air 16 (32GB)', 1849.00, 27, 1, '{"cpu":"Core Ultra 9","ram_gb":32,"display":"OLED"}'),
    (2, 'MON-4K-32', 'Clarity 32" 4K IPS 144Hz', 799.00, 42, 1, '{"resolution":"3840x2160","refresh_hz":144,"usb_c_pd":90}'),
    (2, 'MON-UW-38', 'Panorama 38" Ultrawide QHD+', 1149.00, 19, 1, '{"resolution":"3840x1600","curve":"1900R"}'),
    (3, 'KB-TACT-75', 'KeyCraft 75% Hot-Swap', 189.00, 86, 1, '{"switches":"Tactile","wireless":true,"aluminum":true}'),
    (3, 'KB-LOW-65', 'AeroType Low-Profile 65%', 149.00, 64, 1, '{"switches":"Linear","battery_hr":120}'),
    (4, 'AUD-ANC-01', 'StudioWave ANC Headphones', 329.00, 51, 1, '{"anc":true,"codecs":["LDAC","aptX"],"weight_g":255}'),
    (4, 'AUD-MIC-02', 'PodCast Pro USB-C Mic', 159.00, 38, 1, '{"pattern":"Cardioid","sample_rate":"96kHz"}'),
    (5, 'SW-CLD-YR', 'DataAnvil Team Annual Seat', 240.00, 999, 1, '{"seats":1,"sso":true,"audit_log":true}'),
    (6, 'ACC-DOCK-TB4', 'Thunderbolt 4 Pro Dock', 279.00, 45, 1, '{"ports":14,"power_w":100}');

INSERT INTO orders (customer_id, order_date, status, payment_method, total_amount) VALUES
    (1, '2026-06-04', 'Delivered', 'Corporate Card', 3698.00),
    (2, '2026-06-15', 'Delivered', 'Credit Card', 1338.00),
    (3, '2026-07-02', 'Delivered', 'Wire Transfer', 4048.00),
    (4, '2026-07-19', 'Delivered', 'Credit Card', 1078.00),
    (5, '2026-08-08', 'Delivered', 'PayPal', 338.00),
    (6, '2026-08-24', 'Delivered', 'Corporate Card', 4357.00),
    (7, '2026-09-12', 'Shipped', 'Credit Card', 488.00),
    (8, '2026-09-29', 'Delivered', 'Credit Card', 2178.00),
    (1, '2026-10-14', 'Delivered', 'Corporate Card', 2400.00),
    (3, '2026-10-28', 'Processing', 'Wire Transfer', 1948.00),
    (6, '2026-11-11', 'Delivered', 'Corporate Card', 3377.00),
    (2, '2026-11-22', 'Pending', 'Credit Card', 988.00);

INSERT INTO order_items (order_id, product_id, quantity, unit_price, discount_pct) VALUES
    (1, 1, 1, 2899.00, 0.0),
    (1, 3, 1, 799.00, 0.0),
    (2, 4, 1, 1149.00, 0.0),
    (2, 5, 1, 189.00, 0.0),
    (3, 1, 1, 2899.00, 0.0),
    (3, 4, 1, 1149.00, 0.0),
    (4, 3, 1, 799.00, 0.0),
    (4, 10, 1, 279.00, 0.0),
    (5, 5, 1, 189.00, 0.0),
    (5, 6, 1, 149.00, 0.0),
    (6, 1, 1, 2899.00, 0.0),
    (6, 3, 1, 799.00, 0.0),
    (6, 7, 2, 329.00, 0.0),
    (7, 7, 1, 329.00, 0.0),
    (7, 8, 1, 159.00, 0.0),
    (8, 2, 1, 1849.00, 0.0),
    (8, 7, 1, 329.00, 0.0),
    (9, 9, 10, 240.00, 0.0),
    (10, 4, 1, 1149.00, 0.0),
    (10, 3, 1, 799.00, 0.0),
    (11, 1, 1, 2899.00, 0.0),
    (11, 9, 2, 240.00, 0.0),
    (12, 3, 1, 799.00, 0.0),
    (12, 5, 1, 189.00, 0.0);

INSERT INTO reviews (product_id, customer_id, rating, headline, comment, created_at) VALUES
    (1, 1, 5, 'Blazing fast Rust builds', 'Compiles huge workspaces silently with zero throttling.', '2026-06-18'),
    (3, 1, 5, 'Razor sharp HiDPI text', 'Ideal for long SQL sessions and code review.', '2026-06-20'),
    (4, 2, 4, 'Great ultrawide real estate', 'Easy to keep ER diagram and SQL editor side by side.', '2026-07-01'),
    (5, 5, 5, 'Best tactile feel', 'Aluminum frame feels rock solid.', '2026-08-20'),
    (7, 6, 4, 'Strong ANC for open offices', NULL, '2026-09-04'),
    (9, 1, 5, 'Team loves the speed', 'Instant startup compared to Java-based DB tools.', '2026-10-25');
"#;

    conn.execute_batch(schema_and_seed)
        .map_err(|e| format!("Failed to seed sample DB: {}", e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_and_introspects_sample_sqlite_database() {
        let tmp = std::env::temp_dir().join("DataAnvil_unit_test_sample.sqlite");
        create_sample_database(&tmp).expect("create sample db");
        let conn = open_sqlite(&tmp.to_string_lossy()).expect("open sample db");
        let graph = introspect_sqlite(&conn, "sample").expect("introspect");

        assert!(graph.tables.len() >= 7); // 6 tables + 1 view
        assert!(graph.foreign_keys.len() >= 6);

        let res = execute_sqlite_query(
            &conn,
            "SELECT category, net_revenue FROM v_category_revenue",
            Some("v_category_revenue".into()),
        )
        .expect("query view");
        assert_eq!(res.columns, vec!["category", "net_revenue"]);
        assert!(!res.rows.is_empty());

        let _ = std::fs::remove_file(tmp);
    }
}
