// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::models::{CellValue, EngineKind, QueryResult};

/// Exports query results to RFC-4180 compliant CSV.
pub fn to_csv(result: &QueryResult) -> String {
    let mut out = String::new();
    let escape = |s: &str| -> String {
        if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s.to_string()
        }
    };

    out.push_str(
        &result
            .columns
            .iter()
            .map(|c| escape(c))
            .collect::<Vec<_>>()
            .join(","),
    );
    out.push('\n');

    for row in &result.rows {
        let line = row
            .iter()
            .map(|cell| {
                if cell.is_null() {
                    String::new()
                } else {
                    escape(&cell.display_text())
                }
            })
            .collect::<Vec<_>>()
            .join(",");
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// Exports query results to pretty-printed JSON array of objects.
pub fn to_json(result: &QueryResult) -> String {
    let mut arr = Vec::with_capacity(result.rows.len());
    for row in &result.rows {
        let mut obj = serde_json::Map::new();
        for (idx, col) in result.columns.iter().enumerate() {
            let val = match row.get(idx) {
                Some(CellValue::Null) | None => serde_json::Value::Null,
                Some(CellValue::Bool(b)) => serde_json::Value::Bool(*b),
                Some(CellValue::Int(i)) => serde_json::Value::Number((*i).into()),
                Some(CellValue::Float(f)) => serde_json::Number::from_f64(*f)
                    .map(serde_json::Value::Number)
                    .unwrap_or(serde_json::Value::Null),
                Some(CellValue::Text(s)) => serde_json::Value::String(s.clone()),
                Some(CellValue::Bytes(b)) => {
                    serde_json::Value::String(format!("<BLOB {} bytes>", b.len()))
                }
            };
            obj.insert(col.clone(), val);
        }
        arr.push(serde_json::Value::Object(obj));
    }
    serde_json::to_string_pretty(&arr).unwrap_or_else(|_| "[]".to_string())
}

/// Exports query results to executable SQL `INSERT INTO ...` statements.
pub fn to_sql_inserts(result: &QueryResult, engine: EngineKind, table_name: &str) -> String {
    let mut out = String::new();
    let table_q = engine.quote_ident(table_name);
    let cols_q = result
        .columns
        .iter()
        .map(|c| engine.quote_ident(c))
        .collect::<Vec<_>>()
        .join(", ");

    for row in &result.rows {
        let vals = row
            .iter()
            .map(|cell| cell.to_sql_literal())
            .collect::<Vec<_>>()
            .join(", ");
        out.push_str(&format!(
            "INSERT INTO {} ({}) VALUES ({});\n",
            table_q, cols_q, vals
        ));
    }
    out
}

/// Exports query results to a GitHub-Flavored Markdown table.
pub fn to_markdown(result: &QueryResult) -> String {
    if result.columns.is_empty() {
        return String::new();
    }
    let clean = |s: &str| s.replace('|', "\\|").replace('\n', " ");
    let mut out = String::new();
    out.push_str("| ");
    out.push_str(
        &result
            .columns
            .iter()
            .map(|c| clean(c))
            .collect::<Vec<_>>()
            .join(" | "),
    );
    out.push_str(" |\n| ");
    out.push_str(
        &result
            .columns
            .iter()
            .map(|_| "---")
            .collect::<Vec<_>>()
            .join(" | "),
    );
    out.push_str(" |\n");

    for row in &result.rows {
        out.push_str("| ");
        out.push_str(
            &row.iter()
                .map(|c| clean(&c.display_text()))
                .collect::<Vec<_>>()
                .join(" | "),
        );
        out.push_str(" |\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_result() -> QueryResult {
        QueryResult {
            columns: vec!["id".into(), "name".into(), "price".into()],
            rows: vec![
                vec![
                    CellValue::Int(1),
                    CellValue::Text("Widget, Pro".into()),
                    CellValue::Float(19.99),
                ],
                vec![CellValue::Int(2), CellValue::Null, CellValue::Float(5.0)],
            ],
            elapsed_ms: 4,
            message: "2 rows".into(),
            source_schema: None,
            source_table: Some("products".into()),
            sql: "SELECT * FROM products".into(),
        }
    }

    #[test]
    fn exports_csv_json_sql_and_markdown() {
        let res = sample_result();
        let csv = to_csv(&res);
        assert!(csv.contains("\"Widget, Pro\""));
        assert!(csv.contains("2,,5"));

        let json = to_json(&res);
        assert!(json.contains("\"Widget, Pro\""));
        assert!(json.contains("\"name\": null"));

        let sql = to_sql_inserts(&res, EngineKind::Postgres, "products");
        assert!(sql.contains("INSERT INTO \"products\""));
        assert!(sql.contains("'Widget, Pro'"));

        let md = to_markdown(&res);
        assert!(md.contains("| id | name | price |"));
        assert!(md.contains("| 2 | NULL | 5 |"));
    }
}
