// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::models::{
    CellValue, ColumnMeta, EngineKind, IndexMeta, TableMaintenanceOp,
};
use serde_json::Value;

/// Builds a dialect-accurate limited `SELECT` query (works on Oracle 11g–23ai via `ROWNUM`, MSSQL via `TOP`, others via `LIMIT`).
pub fn build_limited_select_sql(
    engine: EngineKind,
    qualified_table: &str,
    select_expr: &str,
    where_clause: &str,
    limit: usize,
) -> String {
    let where_part = if where_clause.trim().is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", where_clause.trim())
    };
    if limit == 0 {
        format!("SELECT {} FROM {}{};", select_expr, qualified_table, where_part)
    } else if engine.is_tds_wire() {
        format!(
            "SELECT TOP {} {} FROM {}{};",
            limit, select_expr, qualified_table, where_part
        )
    } else if engine == EngineKind::Oracle {
        if where_part.is_empty() && select_expr.trim() == "*" {
            format!(
                "SELECT * FROM {} WHERE ROWNUM <= {};",
                qualified_table, limit
            )
        } else {
            format!(
                "SELECT * FROM (SELECT {} FROM {}{}) WHERE ROWNUM <= {};",
                select_expr, qualified_table, where_part, limit
            )
        }
    } else {
        format!(
            "SELECT {} FROM {}{} LIMIT {};",
            select_expr, qualified_table, where_part, limit
        )
    }
}

/// Builds a multi-row batch `INSERT` statement compatible with the target dialect
/// (uses `INSERT ALL ... SELECT 1 FROM DUAL` on Oracle 11g–23ai and `VALUES (...), (...)` elsewhere).
pub fn build_batch_insert_sql(
    target_engine: EngineKind,
    qualified_table: &str,
    quoted_col_list: &str,
    chunk: &[Vec<CellValue>],
) -> String {
    if target_engine == EngineKind::Oracle {
        if chunk.len() == 1 {
            let vals = chunk[0]
                .iter()
                .map(|c| format_cell_sql_literal(c, target_engine))
                .collect::<Vec<_>>()
                .join(", ");
            return format!(
                "INSERT INTO {} ({}) VALUES ({});",
                qualified_table, quoted_col_list, vals
            );
        }
        let mut s = String::from("INSERT ALL\n");
        for row in chunk {
            let vals = row
                .iter()
                .map(|c| format_cell_sql_literal(c, target_engine))
                .collect::<Vec<_>>()
                .join(", ");
            s.push_str(&format!(
                "  INTO {} ({}) VALUES ({})\n",
                qualified_table, quoted_col_list, vals
            ));
        }
        s.push_str("SELECT 1 FROM DUAL;");
        s
    } else {
        let tuples: Vec<String> = chunk
            .iter()
            .map(|row| {
                let vals = row
                    .iter()
                    .map(|c| format_cell_sql_literal(c, target_engine))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("({})", vals)
            })
            .collect();
        format!(
            "INSERT INTO {} ({}) VALUES {};",
            qualified_table,
            quoted_col_list,
            tuples.join(", ")
        )
    }
}

/// Formats a qualified table identifier cleanly per engine (supports 3-part `catalog.schema.table`).
pub fn qualify_table(engine: EngineKind, schema: &str, table: &str) -> String {
    if schema.is_empty() || engine.is_file_based() {
        engine.quote_ident(table)
    } else {
        let quoted_schema = schema
            .split('.')
            .filter(|seg| !seg.trim().is_empty())
            .map(|seg| engine.quote_ident(seg.trim()))
            .collect::<Vec<_>>()
            .join(".");
        if quoted_schema.is_empty() {
            engine.quote_ident(table)
        } else {
            format!("{}.{}", quoted_schema, engine.quote_ident(table))
        }
    }
}

/// Auto-judges SQL column metadata from sampled NoSQL documents or SQL query rows.
///
/// - Preserves exact relational `source_meta` types when the source already provides complete
///   typed schema metadata covering all columns.
/// - For schema-less NoSQL sources (MongoDB, DocumentDB, Redis, Elasticsearch, CouchDB, DynamoDB)
///   or any dynamic fields missing from `source_meta`, scans all non-null values in `rows` to
///   infer the tightest lossless type (`BOOLEAN`, `BIGINT`, `DOUBLE PRECISION`, `JSONB`, `TEXT`,
///   or `LONGTEXT`) and auto-detects `_id` primary keys safely.
/// - If a source collection is completely empty (0 rows & 0 fields), synthesizes a clean
///   `(_id TEXT PRIMARY KEY, document JSONB)` schema so empty NoSQL collections transfer cleanly.
pub fn infer_columns_from_rows(
    col_names: &[String],
    rows: &[Vec<CellValue>],
    source_meta: &[ColumnMeta],
    source_is_schemaless: bool,
) -> Vec<ColumnMeta> {
    if col_names.is_empty() {
        if !source_meta.is_empty() && !source_is_schemaless {
            return source_meta.to_vec();
        }
        return vec![
            ColumnMeta {
                name: "_id".into(),
                data_type: "TEXT".into(),
                nullable: false,
                is_primary_key: true,
                is_foreign_key: false,
                default_value: None,
            },
            ColumnMeta {
                name: "document".into(),
                data_type: "JSONB".into(),
                nullable: true,
                is_primary_key: false,
                is_foreign_key: false,
                default_value: None,
            },
        ];
    }

    let mut out = Vec::with_capacity(col_names.len());
    for (ci, col_name) in col_names.iter().enumerate() {
        let meta_match = source_meta
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case(col_name));

        // For strongly-typed relational SQL sources, keep their declared metadata directly
        if !source_is_schemaless {
            if let Some(m) = meta_match {
                out.push(m.clone());
                continue;
            }
        }

        // Auto-judge column type from actual document/row values
        let mut has_bool = false;
        let mut has_int = false;
        let mut has_float = false;
        let mut has_json = false;
        let mut has_text = false;
        let mut has_null = false;
        let mut max_text_len = 0usize;
        let mut seen_vals = std::collections::HashSet::new();
        let mut all_unique = true;
        let mut non_null_count = 0usize;

        for row in rows {
            match row.get(ci).unwrap_or(&CellValue::Null) {
                CellValue::Null => has_null = true,
                CellValue::Bool(b) => {
                    has_bool = true;
                    non_null_count += 1;
                    if !seen_vals.insert(b.to_string()) {
                        all_unique = false;
                    }
                }
                CellValue::Int(n) => {
                    has_int = true;
                    non_null_count += 1;
                    if !seen_vals.insert(n.to_string()) {
                        all_unique = false;
                    }
                }
                CellValue::Float(f) => {
                    has_float = true;
                    non_null_count += 1;
                    if !seen_vals.insert(f.to_string()) {
                        all_unique = false;
                    }
                }
                CellValue::Text(s) => {
                    non_null_count += 1;
                    max_text_len = max_text_len.max(s.len());
                    if !seen_vals.insert(s.clone()) {
                        all_unique = false;
                    }
                    let t = s.trim();
                    if ((t.starts_with('{') && t.ends_with('}'))
                        || (t.starts_with('[') && t.ends_with(']')))
                        && serde_json::from_str::<Value>(t).is_ok()
                    {
                        has_json = true;
                    } else {
                        has_text = true;
                    }
                }
                CellValue::Bytes(b) => {
                    has_text = true;
                    non_null_count += 1;
                    max_text_len = max_text_len.max(b.len());
                    all_unique = false;
                }
            }
        }

        let inferred_type = if non_null_count == 0 {
            // Fall back to declared hint if available, else TEXT
            meta_match
                .map(|m| m.data_type.clone())
                .unwrap_or_else(|| "TEXT".into())
        } else if has_bool && !has_int && !has_float && !has_json && !has_text {
            "BOOLEAN".into()
        } else if has_int && !has_bool && !has_float && !has_json && !has_text {
            "BIGINT".into()
        } else if (has_int || has_float) && !has_bool && !has_json && !has_text {
            "DOUBLE PRECISION".into()
        } else if has_json && !has_bool && !has_int && !has_float && !has_text {
            "JSONB".into()
        } else if max_text_len > 250 {
            "LONGTEXT".into()
        } else {
            "TEXT".into()
        };

        let is_pk = col_name == "_id"
            && non_null_count > 0
            && !has_null
            && all_unique
            && max_text_len <= 180
            && !has_json;

        out.push(ColumnMeta {
            name: col_name.clone(),
            data_type: inferred_type,
            nullable: !is_pk,
            is_primary_key: is_pk,
            is_foreign_key: false,
            default_value: None,
        });
    }
    out
}

/// Generates an idempotent `CREATE SCHEMA` / `CREATE DATABASE` statement if needed before table creation.
pub fn build_create_schema_sql(target_engine: EngineKind, target_schema: &str) -> Option<String> {
    let s = target_schema.trim();
    if s.is_empty() || target_engine.is_file_based() || target_engine.is_document_store() {
        return None;
    }
    if target_engine.is_postgres_wire() {
        if s.eq_ignore_ascii_case("public") {
            return None;
        }
        Some(format!(
            "CREATE SCHEMA IF NOT EXISTS {};",
            target_engine.quote_ident(s)
        ))
    } else if target_engine.is_tds_wire() {
        if s.eq_ignore_ascii_case("dbo") {
            return None;
        }
        Some(format!(
            "IF SCHEMA_ID(N'{}') IS NULL EXEC(N'CREATE SCHEMA {}');",
            s.replace('\'', "''"),
            target_engine.quote_ident(s).replace('\'', "''")
        ))
    } else if target_engine.is_mysql_wire() || target_engine == EngineKind::ClickHouse {
        Some(format!(
            "CREATE DATABASE IF NOT EXISTS {};",
            target_engine.quote_ident(s)
        ))
    } else {
        None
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
    let is_json = up.contains("JSON") || up.contains("DOC") || up.contains("ARRAY") || up.contains("OBJECT");
    let is_long_text = up.contains("LONGTEXT") || up.contains("CLOB") || up == "TEXT" || up.contains("MAX");

    if target.is_postgres_wire() {
        if is_bool {
            "BOOLEAN".into()
        } else if is_int && !is_long_text {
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
        } else if is_int && !is_long_text {
            "BIGINT".into()
        } else if is_float {
            "DOUBLE".into()
        } else if is_date {
            "VARCHAR(64)".into()
        } else if is_json || is_long_text {
            "LONGTEXT".into()
        } else {
            "TEXT".into()
        }
    } else if target.is_tds_wire() {
        if is_bool {
            "BIT".into()
        } else if is_int && !is_long_text {
            "BIGINT".into()
        } else if is_float {
            "FLOAT".into()
        } else {
            "NVARCHAR(MAX)".into()
        }
    } else if target == EngineKind::Oracle {
        if is_bool {
            "NUMBER(1)".into()
        } else if is_int && !is_long_text {
            "NUMBER(19)".into()
        } else if is_float {
            "NUMBER".into()
        } else if is_date {
            "TIMESTAMP".into()
        } else if is_json || is_long_text {
            "CLOB".into()
        } else {
            "VARCHAR2(4000)".into()
        }
    } else if target == EngineKind::ClickHouse {
        if is_bool {
            "Nullable(Bool)".into()
        } else if is_int && !is_long_text {
            "Nullable(Int64)".into()
        } else if is_float {
            "Nullable(Float64)".into()
        } else {
            "Nullable(String)".into()
        }
    } else {
        // SQLite / DuckDB / generic SQL
        if is_int && !is_long_text {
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
        // MySQL, SQL Server & Oracle require bounded key lengths for PK columns (not TEXT/LONGTEXT/NVARCHAR(MAX)/CLOB)
        if col.is_primary_key {
            if target_engine.is_mysql_wire() && (ty == "TEXT" || ty == "LONGTEXT") {
                ty = "VARCHAR(191)".into();
            } else if target_engine.is_tds_wire() && ty == "NVARCHAR(MAX)" {
                ty = "NVARCHAR(255)".into();
            } else if target_engine == EngineKind::Oracle
                && (ty == "CLOB" || ty == "VARCHAR2(4000)")
            {
                ty = "VARCHAR2(255)".into();
            }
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
    } else if target_engine == EngineKind::Oracle {
        let inner = format!("CREATE TABLE {} (\n{}\n)", qual, defs.join(",\n"));
        format!(
            "BEGIN\n  EXECUTE IMMEDIATE '{}';\nEXCEPTION\n  WHEN OTHERS THEN IF SQLCODE != -955 THEN RAISE; END IF;\nEND;",
            inner.replace('\'', "''")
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
            if target_engine.is_tds_wire()
                || target_engine.is_file_based()
                || target_engine == EngineKind::Oracle
            {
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
        TableMaintenanceOp::DropTable => {
            if engine == EngineKind::Oracle {
                let inner = format!("DROP TABLE {} CASCADE CONSTRAINTS PURGE", qual);
                vec![format!(
                    "BEGIN EXECUTE IMMEDIATE '{}'; EXCEPTION WHEN OTHERS THEN IF SQLCODE != -942 THEN RAISE; END IF; END;",
                    inner.replace('\'', "''")
                )]
            } else {
                vec![format!("DROP TABLE IF EXISTS {};", qual)]
            }
        }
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
        assert!(my_ddl.contains("LONGTEXT") || my_ddl.contains("TEXT"));

        // Verify NoSQL document auto-schema inference (mixed types, nested JSON, _id PK, empty fallback)
        let doc_cols = vec![
            "_id".into(),
            "total_usd".into(),
            "active".into(),
            "items".into(),
            "notes".into(),
        ];
        let doc_rows = vec![
            vec![
                CellValue::Text("6b13f87813a768400c0c3405".into()),
                CellValue::Int(1299),
                CellValue::Bool(true),
                CellValue::Text(r#"[{"sku":"A1"}]"#.into()),
                CellValue::Text("hello".into()),
            ],
            vec![
                CellValue::Text("6b13f87813a768400c0c3406".into()),
                CellValue::Float(49.95),
                CellValue::Null,
                CellValue::Text(r#"[{"sku":"B2"}]"#.into()),
                CellValue::Null,
            ],
        ];
        let inferred = infer_columns_from_rows(&doc_cols, &doc_rows, &[], true);
        assert_eq!(inferred.len(), 5);
        assert!(inferred[0].is_primary_key); // _id unique non-null -> PK
        assert_eq!(inferred[1].data_type, "DOUBLE PRECISION"); // int + float widened
        assert_eq!(inferred[2].data_type, "BOOLEAN");
        assert_eq!(inferred[3].data_type, "JSONB");
        assert_eq!(inferred[4].data_type, "TEXT");
        let pg_from_mongo = build_create_table_sql(EngineKind::Postgres, "public", "orders", &inferred);
        assert!(pg_from_mongo.contains("\"items\" JSONB"));
        assert!(pg_from_mongo.contains("PRIMARY KEY (\"_id\")"));
        assert!(build_create_schema_sql(EngineKind::Postgres, "mongo_import")
            .unwrap()
            .contains("CREATE SCHEMA IF NOT EXISTS \"mongo_import\""));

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

        assert_eq!(
            qualify_table(EngineKind::Trino, "iceberg_prod.analytics", "events"),
            "\"iceberg_prod\".\"analytics\".\"events\""
        );
        assert_eq!(
            qualify_table(EngineKind::Snowflake, "PROD_DB.PUBLIC", "ORDERS"),
            "\"PROD_DB\".\"PUBLIC\".\"ORDERS\""
        );

        // Oracle 11g–23ai dialect checks (ROWNUM, INSERT ALL, idempotent CREATE/DROP TABLE)
        assert_eq!(
            build_limited_select_sql(EngineKind::Oracle, "\"HR\".\"EMP\"", "*", "", 200),
            "SELECT * FROM \"HR\".\"EMP\" WHERE ROWNUM <= 200;"
        );
        let ora_ddl = build_create_table_sql(EngineKind::Oracle, "HR", "ORDERS", &inferred);
        assert!(ora_ddl.contains("VARCHAR2(255) NOT NULL"));
        assert!(ora_ddl.contains("\"items\" CLOB"));
        assert!(ora_ddl.contains("SQLCODE != -955"));
        let ora_ins = build_batch_insert_sql(
            EngineKind::Oracle,
            "\"HR\".\"T\"",
            "\"ID\", \"FLAG\"",
            &[
                vec![CellValue::Int(1), CellValue::Bool(true)],
                vec![CellValue::Int(2), CellValue::Bool(false)],
            ],
        );
        assert!(ora_ins.starts_with("INSERT ALL\n"));
        assert!(ora_ins.ends_with("SELECT 1 FROM DUAL;"));
    }
}
