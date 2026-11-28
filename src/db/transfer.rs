// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::models::{
    CellValue, ColumnMeta, EngineKind, IndexMeta, TableMaintenanceOp,
};
use serde_json::Value;

/// Formats a qualified table identifier cleanly per engine.
pub fn qualify_table(engine: EngineKind, schema: &str, table: &str) -> String {
    if schema.is_empty() || engine.is_file_based() || engine.is_mongo_wire() {
        engine.quote_ident(table)
    } else {
        format!("{}.{}", engine.quote_ident(schema), engine.quote_ident(table))
    }
}

/// Maps a column data type from any source database into a clean target-engine SQL type.
pub fn map_column_type(src_type: &str, target: EngineKind) -> String {
    let up = src_type.trim().to_uppercase();
    let is_int = up.contains("INT") || up.contains("SERIAL") || up.contains("LONG");
    let is_float = up.contains("FLOAT")
        || up.contains("DOUBLE")
        || up.contains("REAL")
        || up.contains("DEC")
        || up.contains("NUM");
    let is_bool = up.contains("BOOL") || up == "BIT";
    let is_date = up.contains("TIMESTAMP") || up.contains("DATETIME") || up == "DATE";
    let is_json = up.contains("JSON") || up.contains("DOC") || up.contains("ARRAY");

    if target.is_postgres_wire() {
        if is_bool {
            "BOOLEAN".into()
        } else if is_int {
            "BIGINT".into()
        } else if is_float {
            "DOUBLE PRECISION".into()
        } else if is_json {
            "JSONB".into()
        } else {
            "TEXT".into()
        }
    } else if target.is_mysql_wire() {
        if is_bool {
            "TINYINT(1)".into()
        } else if is_int {
            "BIGINT".into()
        } else if is_float {
            "DOUBLE".into()
        } else if is_date {
            "VARCHAR(64)".into()
        } else if is_json {
            "TEXT".into()
        } else {
            "VARCHAR(255)".into()
        }
    } else if target.is_tds_wire() {
        if is_bool {
            "BIT".into()
        } else if is_int {
            "BIGINT".into()
        } else if is_float {
            "FLOAT".into()
        } else {
            "NVARCHAR(450)".into()
        }
    } else if target == EngineKind::ClickHouse {
        if is_bool {
            "Nullable(Bool)".into()
        } else if is_int {
            "Nullable(Int64)".into()
        } else if is_float {
            "Nullable(Float64)".into()
        } else {
            "Nullable(String)".into()
        }
    } else {
        // SQLite / DuckDB / generic SQL
        if is_int {
            "INTEGER".into()
        } else if is_float {
            "REAL".into()
        } else {
            "TEXT".into()
        }
    }
}

/// Generates a target-engine `CREATE TABLE` DDL statement from source columns.
pub fn build_create_table_sql(
    target_engine: EngineKind,
    target_schema: &str,
    target_table: &str,
    columns: &[ColumnMeta],
) -> String {
    let qual = qualify_table(target_engine, target_schema, target_table);
    let mut defs = Vec::new();
    let mut pks = Vec::new();

    for col in columns {
        let mut ty = map_column_type(&col.data_type, target_engine);
        // MySQL requires bounded key length for PK/indexed text columns
        if target_engine.is_mysql_wire() && col.is_primary_key && ty == "TEXT" {
            ty = "VARCHAR(191)".into();
        }
        let null_sql = if col.is_primary_key { " NOT NULL" } else { "" };
        defs.push(format!("  {} {}{}", target_engine.quote_ident(&col.name), ty, null_sql));
        if col.is_primary_key {
            pks.push(target_engine.quote_ident(&col.name));
        }
    }

    if !pks.is_empty() && target_engine != EngineKind::ClickHouse {
        defs.push(format!("  PRIMARY KEY ({})", pks.join(", ")));
    }

    if target_engine.is_tds_wire() {
        format!(
            "IF OBJECT_ID(N'{}', N'U') IS NULL\nCREATE TABLE {} (\n{}\n);",
            qual.replace('\'', "''"),
            qual,
            defs.join(",\n")
        )
    } else if target_engine == EngineKind::ClickHouse {
        let order_col = columns
            .first()
            .map(|c| target_engine.quote_ident(&c.name))
            .unwrap_or_else(|| "tuple()".into());
        format!(
            "CREATE TABLE IF NOT EXISTS {} (\n{}\n) ENGINE = MergeTree() ORDER BY ({});",
            qual,
            defs.join(",\n"),
            order_col
        )
    } else {
        format!("CREATE TABLE IF NOT EXISTS {} (\n{}\n);", qual, defs.join(",\n"))
    }
}

/// Generates a target-engine `CREATE [UNIQUE] INDEX` statement for a copied table.
pub fn build_create_index_sql(
    target_engine: EngineKind,
    target_schema: &str,
    target_table: &str,
    idx: &IndexMeta,
) -> Option<String> {
    if idx.is_primary || idx.columns.is_empty() || target_engine == EngineKind::ClickHouse {
        return None;
    }
    let qual = qualify_table(target_engine, target_schema, target_table);
    let safe_ix_name = format!(
        "idx_{}_{}",
        target_table
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect::<String>(),
        idx.name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect::<String>()
    );
    let truncated_name: String = safe_ix_name.chars().take(58).collect();
    let cols: Vec<String> = idx
        .columns
        .iter()
        .map(|c| target_engine.quote_ident(c))
        .collect();
    let uniq = if idx.is_unique { "UNIQUE " } else { "" };

    if target_engine.is_postgres_wire() || target_engine.is_file_based() {
        Some(format!(
            "CREATE {}INDEX IF NOT EXISTS {} ON {} ({});",
            uniq,
            target_engine.quote_ident(&truncated_name),
            qual,
            cols.join(", ")
        ))
    } else {
        Some(format!(
            "CREATE {}INDEX {} ON {} ({});",
            uniq,
            target_engine.quote_ident(&truncated_name),
            qual,
            cols.join(", ")
        ))
    }
}

/// Formats a `CellValue` as a safe SQL literal for target INSERT batches.
pub fn format_cell_sql_literal(cell: &CellValue, target_engine: EngineKind) -> String {
    match cell {
        CellValue::Null => "NULL".into(),
        CellValue::Bool(b) => {
            if target_engine.is_tds_wire() || target_engine.is_file_based() {
                if *b { "1".into() } else { "0".into() }
            } else if *b {
                "TRUE".into()
            } else {
                "FALSE".into()
            }
        }
        CellValue::Int(i) => i.to_string(),
        CellValue::Float(f) => {
            if f.is_finite() {
                f.to_string()
            } else {
                "NULL".into()
            }
        }
        CellValue::Text(s) => format!("'{}'", s.replace('\'', "''")),
        CellValue::Bytes(b) => format!("'<{} bytes>'", b.len()),
    }
}

/// Generates engine-appropriate SQL statements for Clear Data, Truncate, Reset Identity, or Drop.
pub fn build_maintenance_sql(
    engine: EngineKind,
    schema: &str,
    table: &str,
    op: TableMaintenanceOp,
) -> Vec<String> {
    let qual = qualify_table(engine, schema, table);
    match op {
        TableMaintenanceOp::ClearData => vec![format!("DELETE FROM {};", qual)],
        TableMaintenanceOp::Truncate => {
            if engine.is_file_based() {
                vec![format!("DELETE FROM {};", qual)]
            } else if engine.is_postgres_wire() {
                vec![format!("TRUNCATE TABLE {} CASCADE;", qual)]
            } else {
                vec![format!("TRUNCATE TABLE {};", qual)]
            }
        }
        TableMaintenanceOp::ResetIdentity => {
            if engine.is_postgres_wire() {
                vec![format!("TRUNCATE TABLE {} RESTART IDENTITY CASCADE;", qual)]
            } else if engine.is_mysql_wire() {
                vec![
                    format!("TRUNCATE TABLE {};", qual),
                    format!("ALTER TABLE {} AUTO_INCREMENT = 1;", qual),
                ]
            } else if engine.is_tds_wire() {
                vec![
                    format!("DELETE FROM {};", qual),
                    format!("DBCC CHECKIDENT ('{}', RESEED, 0);", qual.replace('\'', "''")),
                ]
            } else if engine == EngineKind::Sqlite {
                vec![
                    format!("DELETE FROM {};", qual),
                    format!(
                        "DELETE FROM sqlite_sequence WHERE name = '{}';",
                        table.replace('\'', "''")
                    ),
                ]
            } else {
                vec![format!("TRUNCATE TABLE {};", qual)]
            }
        }
        TableMaintenanceOp::DropTable => vec![format!("DROP TABLE IF EXISTS {};", qual)],
    }
}

/// Parses a CSV file (RFC 4180 quoted fields supported) into `(columns, rows)`.
pub fn parse_csv_content(content: &str) -> Result<(Vec<String>, Vec<Vec<CellValue>>), String> {
    let mut lines = content.lines().filter(|l| !l.trim().is_empty());
    let Some(header_line) = lines.next() else {
        return Err("CSV file is empty.".into());
    };
    let columns: Vec<String> = parse_csv_line(header_line)
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if columns.is_empty() {
        return Err("CSV header row has no column names.".into());
    }

    let mut rows = Vec::new();
    for line in lines {
        let vals = parse_csv_line(line);
        let mut row = Vec::with_capacity(columns.len());
        for i in 0..columns.len() {
            let raw = vals.get(i).map(|s| s.as_str()).unwrap_or("").trim();
            if raw.is_empty() || raw.eq_ignore_ascii_case("NULL") {
                row.push(CellValue::Null);
            } else if let Ok(n) = raw.parse::<i64>() {
                row.push(CellValue::Int(n));
            } else if let Ok(f) = raw.parse::<f64>() {
                row.push(CellValue::Float(f));
            } else if raw.eq_ignore_ascii_case("true") {
                row.push(CellValue::Bool(true));
            } else if raw.eq_ignore_ascii_case("false") {
                row.push(CellValue::Bool(false));
            } else {
                row.push(CellValue::Text(raw.to_string()));
            }
        }
        rows.push(row);
    }
    Ok((columns, rows))
}

fn parse_csv_line(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(ch);
            }
        } else if ch == '"' {
            in_quotes = true;
        } else if ch == ',' {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(ch);
        }
    }
    out.push(cur);
    out
}

/// Parses a JSON array of objects (or NDJSON) into `(columns, rows)`.
pub fn parse_json_content(content: &str) -> Result<(Vec<String>, Vec<Vec<CellValue>>), String> {
    let trimmed = content.trim();
    let docs: Vec<Value> = if trimmed.starts_with('[') {
        serde_json::from_str(trimmed).map_err(|e| format!("Invalid JSON array: {}", e))?
    } else if trimmed.starts_with('{') {
        // Support single JSON object or NDJSON lines
        if let Ok(single) = serde_json::from_str::<Value>(trimmed) {
            vec![single]
        } else {
            trimmed
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(|l| serde_json::from_str::<Value>(l).map_err(|e| format!("Invalid NDJSON: {}", e)))
                .collect::<Result<Vec<_>, _>>()?
        }
    } else {
        return Err("JSON file must contain an array of objects `[...]` or NDJSON lines.".into());
    };

    let mut col_set = std::collections::BTreeSet::new();
    for d in &docs {
        if let Value::Object(m) = d {
            for k in m.keys() {
                col_set.insert(k.clone());
            }
        }
    }
    let columns: Vec<String> = col_set.into_iter().collect();
    if columns.is_empty() {
        return Err("JSON file contains no object fields.".into());
    }

    let rows: Vec<Vec<CellValue>> = docs
        .iter()
        .map(|d| {
            columns
                .iter()
                .map(|c| {
                    d.get(c)
                        .map(crate::db::sql_to_nosql::json_to_cell)
                        .unwrap_or(CellValue::Null)
                })
                .collect()
        })
        .collect();

    Ok((columns, rows))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_cross_engine_ddl_indexes_and_maintenance() {
        let cols = vec![
            ColumnMeta {
                name: "id".into(),
                data_type: "INTEGER".into(),
                nullable: false,
                is_primary_key: true,
                is_foreign_key: false,
                default_value: None,
            },
            ColumnMeta {
                name: "email".into(),
                data_type: "TEXT".into(),
                nullable: true,
                is_primary_key: false,
                is_foreign_key: false,
                default_value: None,
            },
        ];

        let pg_ddl = build_create_table_sql(EngineKind::Postgres, "public", "users_copy", &cols);
        assert!(pg_ddl.contains("CREATE TABLE IF NOT EXISTS \"public\".\"users_copy\""));
        assert!(pg_ddl.contains("PRIMARY KEY (\"id\")"));

        let my_ddl = build_create_table_sql(EngineKind::MySql, "demo", "users_copy", &cols);
        assert!(my_ddl.contains("`demo`.`users_copy`"));
        assert!(my_ddl.contains("VARCHAR(255)"));

        let ix = IndexMeta {
            name: "idx_email".into(),
            table_schema: "public".into(),
            table_name: "users".into(),
            columns: vec!["email".into()],
            is_primary: false,
            is_unique: true,
            method: "BTREE".into(),
            definition: String::new(),
        };
        let ix_sql = build_create_index_sql(EngineKind::Postgres, "public", "users_copy", &ix)
            .expect("index sql");
        assert!(ix_sql.contains("CREATE UNIQUE INDEX IF NOT EXISTS"));

        let reset_pg = build_maintenance_sql(
            EngineKind::Postgres,
            "public",
            "users",
            TableMaintenanceOp::ResetIdentity,
        );
        assert!(reset_pg[0].contains("RESTART IDENTITY CASCADE"));

        let (csv_cols, csv_rows) =
            parse_csv_content("id,name,active\n1,\"Alice, Inc.\",true\n2,Bob,false\n").expect("csv");
        assert_eq!(csv_cols, vec!["id", "name", "active"]);
        assert_eq!(csv_rows.len(), 2);
        assert_eq!(csv_rows[0][1].display_text(), "Alice, Inc.");
    }
}
