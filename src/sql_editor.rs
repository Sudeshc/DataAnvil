// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::models::{SchemaGraph, SqlSnippet};
use crate::theme::StudioPalette;
use egui::text::LayoutJob;
use egui::{FontFamily, FontId, TextFormat};
use std::collections::BTreeSet;

const SQL_KEYWORDS: &[&str] = &[
    "SELECT", "FROM", "WHERE", "JOIN", "INNER", "LEFT", "RIGHT", "FULL", "OUTER", "CROSS", "ON",
    "AS", "AND", "OR", "NOT", "IN", "IS", "NULL", "TRUE", "FALSE", "ORDER", "BY", "GROUP",
    "HAVING", "LIMIT", "OFFSET", "TOP", "DISTINCT", "UNION", "ALL", "EXCEPT", "INTERSECT",
    "INSERT", "INTO", "VALUES", "UPDATE", "SET", "DELETE", "CREATE", "TABLE", "VIEW", "INDEX",
    "DROP", "ALTER", "ADD", "COLUMN", "PRIMARY", "KEY", "FOREIGN", "REFERENCES", "UNIQUE",
    "DEFAULT", "CHECK", "CONSTRAINT", "CASE", "WHEN", "THEN", "ELSE", "END", "WITH", "RECURSIVE",
    "OVER", "PARTITION", "ASC", "DESC", "BETWEEN", "LIKE", "ILIKE", "EXISTS", "EXPLAIN", "PRAGMA",
    "BEGIN", "COMMIT", "ROLLBACK", "TRANSACTION", "RETURNING", "TRUNCATE",
];

const SQL_FUNCTIONS: &[&str] = &[
    "COUNT", "SUM", "AVG", "MIN", "MAX", "ROUND", "COALESCE", "NULLIF", "CAST", "CONVERT",
    "LOWER", "UPPER", "TRIM", "SUBSTR", "SUBSTRING", "LENGTH", "REPLACE", "CONCAT", "NOW",
    "CURRENT_TIMESTAMP", "CURRENT_DATE", "DATE", "STRFTIME", "EXTRACT", "ROW_NUMBER", "RANK",
    "DENSE_RANK", "LAG", "LEAD", "JSON_EXTRACT", "JSONB_BUILD_OBJECT", "ABS", "CEIL", "FLOOR",
];

/// Produces a syntax-highlighted `LayoutJob` for the SQL editor.
pub fn highlight_sql(text: &str, p: &StudioPalette, wrap_width: f32) -> LayoutJob {
    let mut job = LayoutJob {
        wrap: egui::text::TextWrapping {
            max_width: wrap_width,
            ..Default::default()
        },
        ..Default::default()
    };

    let font = FontId::new(13.0, FontFamily::Monospace);
    let make_fmt = |color| TextFormat {
        font_id: font.clone(),
        color,
        ..Default::default()
    };

    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    while i < len {
        let start = i;
        let b = bytes[i];

        // Single-line comment `-- ...`
        if b == b'-' && i + 1 < len && bytes[i + 1] == b'-' {
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            job.append(&text[start..i], 0.0, make_fmt(p.syn_comment));
            continue;
        }

        // Block comment `/* ... */`
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(len);
            job.append(&text[start..i], 0.0, make_fmt(p.syn_comment));
            continue;
        }

        // Single-quoted string literal
        if b == b'\'' {
            i += 1;
            while i < len {
                if bytes[i] == b'\'' {
                    i += 1;
                    if i < len && bytes[i] == b'\'' {
                        i += 1;
                        continue;
                    }
                    break;
                }
                i += 1;
            }
            job.append(&text[start..i], 0.0, make_fmt(p.syn_string));
            continue;
        }

        // Quoted identifier (`"`, `` ` ``, `[...]`)
        if b == b'"' || b == b'`' || b == b'[' {
            let close = if b == b'[' { b']' } else { b };
            i += 1;
            while i < len && bytes[i] != close {
                i += 1;
            }
            if i < len {
                i += 1;
            }
            job.append(&text[start..i], 0.0, make_fmt(p.syn_ident));
            continue;
        }

        // Numbers
        if b.is_ascii_digit() {
            while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            job.append(&text[start..i], 0.0, make_fmt(p.syn_number));
            continue;
        }

        // Words (keywords, functions, identifiers)
        if b.is_ascii_alphabetic() || b == b'_' {
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &text[start..i];
            let upper = word.to_uppercase();
            let color = if SQL_KEYWORDS.contains(&upper.as_str()) {
                p.syn_keyword
            } else if SQL_FUNCTIONS.contains(&upper.as_str()) {
                p.syn_function
            } else {
                p.syn_ident
            };
            job.append(word, 0.0, make_fmt(color));
            continue;
        }

        // Operators & punctuation
        if matches!(
            b,
            b'=' | b'<' | b'>' | b'!' | b'+' | b'-' | b'*' | b'/' | b'%' | b',' | b';' | b'(' | b')' | b'.'
        ) {
            i += 1;
            job.append(&text[start..i], 0.0, make_fmt(p.syn_operator));
            continue;
        }

        // Whitespace / UTF-8 char
        let ch_len = text[i..].chars().next().map(char::len_utf8).unwrap_or(1);
        i += ch_len;
        job.append(&text[start..i], 0.0, make_fmt(p.syn_ident));
    }

    job
}

/// Pretty-prints SQL statements cleanly across clauses and uppercases SQL keywords.
pub fn format_sql(input: &str) -> String {
    let collapsed: String = input
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if collapsed.is_empty() {
        return String::new();
    }

    let major_clauses = [
        "LEFT OUTER JOIN",
        "RIGHT OUTER JOIN",
        "FULL OUTER JOIN",
        "LEFT JOIN",
        "RIGHT JOIN",
        "INNER JOIN",
        "CROSS JOIN",
        "GROUP BY",
        "ORDER BY",
        "UNION ALL",
        "INSERT INTO",
        "DELETE FROM",
        "SELECT",
        "FROM",
        "WHERE",
        "JOIN",
        "HAVING",
        "LIMIT",
        "OFFSET",
        "VALUES",
        "SET",
        "UNION",
    ];

    let mut out = String::with_capacity(collapsed.len() + 32);
    let words: Vec<&str> = collapsed.split(' ').collect();
    let mut i = 0usize;

    while i < words.len() {
        // Check multi-word clauses first
        let mut matched_clause: Option<(usize, &str)> = None;
        for &clause in &major_clauses {
            let parts: Vec<&str> = clause.split(' ').collect();
            if i + parts.len() <= words.len() {
                let matches = parts
                    .iter()
                    .enumerate()
                    .all(|(k, p)| words[i + k].eq_ignore_ascii_case(p));
                if matches {
                    matched_clause = Some((parts.len(), clause));
                    break;
                }
            }
        }

        if let Some((count, clause)) = matched_clause {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(clause);
            i += count;
            if i < words.len() {
                out.push(' ');
            }
            continue;
        }

        let w = words[i];
        let upper = w.to_uppercase();
        if upper == "AND" || upper == "OR" {
            out.push_str("\n  ");
            out.push_str(&upper);
        } else if SQL_KEYWORDS.contains(&upper.as_str()) {
            out.push_str(&upper);
        } else {
            out.push_str(w);
        }

        if w.ends_with(';') && i + 1 < words.len() {
            out.push_str("\n\n");
        } else if i + 1 < words.len() {
            out.push(' ');
        }
        i += 1;
    }

    out.trim().to_string()
}

/// Autocomplete suggestion item with category badge.
#[derive(Debug, Clone)]
pub struct AutocompleteItem {
    pub insert_text: String,
    pub kind: &'static str,
    pub detail: String,
}

/// Computes context-aware autocomplete suggestions from the active word at cursor + live schema.
pub fn autocomplete_suggestions(
    sql: &str,
    schema: &SchemaGraph,
) -> (String, Vec<AutocompleteItem>) {
    // Extract trailing identifier token (including optional `table.col` prefix)
    let token_start = sql
        .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'))
        .map(|idx| idx + 1)
        .unwrap_or(0);
    let prefix = &sql[token_start..];
    if prefix.is_empty() {
        return (String::new(), Vec::new());
    }

    let mut results = Vec::new();
    let mut seen = BTreeSet::new();

    if let Some((tbl_prefix, col_prefix)) = prefix.rsplit_once('.') {
        let col_lower = col_prefix.to_lowercase();
        for tbl in &schema.tables {
            if tbl.name.eq_ignore_ascii_case(tbl_prefix)
                || tbl.qualified_key().eq_ignore_ascii_case(tbl_prefix)
            {
                for col in &tbl.columns {
                    if col.name.to_lowercase().starts_with(&col_lower)
                        && seen.insert(col.name.clone())
                    {
                        results.push(AutocompleteItem {
                            insert_text: format!("{}.{}", tbl_prefix, col.name),
                            kind: "COL",
                            detail: format!("{} ({})", tbl.name, col.data_type),
                        });
                    }
                }
            }
        }
        return (prefix.to_string(), results);
    }

    let lower = prefix.to_lowercase();

    // 1. Tables & Views first
    for tbl in &schema.tables {
        if tbl.name.to_lowercase().contains(&lower) && seen.insert(tbl.name.clone()) {
            results.push(AutocompleteItem {
                insert_text: tbl.name.clone(),
                kind: if tbl.is_view { "VIEW" } else { "TBL" },
                detail: format!("{} cols", tbl.columns.len()),
            });
        }
    }

    // 2. Columns across schema
    for tbl in &schema.tables {
        for col in &tbl.columns {
            if col.name.to_lowercase().starts_with(&lower) && seen.insert(col.name.clone()) {
                results.push(AutocompleteItem {
                    insert_text: col.name.clone(),
                    kind: "COL",
                    detail: format!("{}.{} ({})", tbl.name, col.name, col.data_type),
                });
            }
        }
    }

    // 3. SQL Keywords & Functions
    for &kw in SQL_KEYWORDS {
        if kw.to_lowercase().starts_with(&lower) && seen.insert(kw.to_string()) {
            results.push(AutocompleteItem {
                insert_text: kw.to_string(),
                kind: "KW",
                detail: "SQL keyword".into(),
            });
        }
    }
    for &fn_name in SQL_FUNCTIONS {
        if fn_name.to_lowercase().starts_with(&lower) && seen.insert(fn_name.to_string()) {
            results.push(AutocompleteItem {
                insert_text: format!("{}()", fn_name),
                kind: "FN",
                detail: "SQL function".into(),
            });
        }
    }

    results.truncate(12);
    (prefix.to_string(), results)
}

/// Curated starter snippets so users can run analytics & diagnostics in 1 click.
pub fn default_snippets() -> Vec<SqlSnippet> {
    vec![
        SqlSnippet {
            title: "Category Revenue Breakdown".into(),
            category: "Analytics".into(),
            description: "Net revenue and units sold grouped by product category (great for Auto-Charts!)".into(),
            sql: "SELECT category, orders_count, units_sold, net_revenue\nFROM v_category_revenue\nORDER BY net_revenue DESC;".into(),
        },
        SqlSnippet {
            title: "Monthly Revenue Trend".into(),
            category: "Analytics".into(),
            description: "Monthly sales trend across orders (ideal for Line/Area chart)".into(),
            sql: "SELECT\n  SUBSTR(order_date, 1, 7) AS month,\n  COUNT(*) AS orders,\n  ROUND(SUM(total_amount), 2) AS revenue\nFROM orders\nGROUP BY SUBSTR(order_date, 1, 7)\nORDER BY month ASC;".into(),
        },
        SqlSnippet {
            title: "Top Customers by Spend".into(),
            category: "Analytics".into(),
            description: "Ranks customers by total order value and tier".into(),
            sql: "SELECT\n  c.full_name,\n  c.country,\n  c.tier,\n  COUNT(o.order_id) AS order_count,\n  ROUND(SUM(o.total_amount), 2) AS lifetime_spend\nFROM customers c\nLEFT JOIN orders o ON o.customer_id = c.customer_id\nGROUP BY c.customer_id\nORDER BY lifetime_spend DESC;".into(),
        },
        SqlSnippet {
            title: "Product Catalog & Ratings".into(),
            category: "Analytics".into(),
            description: "Products with stock, unit price, average rating, and JSON specs".into(),
            sql: "SELECT\n  p.product_id,\n  p.sku,\n  p.product_name,\n  c.name AS category,\n  p.unit_price,\n  p.stock_qty,\n  ROUND(AVG(r.rating), 2) AS avg_rating,\n  p.specs_json\nFROM products p\nJOIN categories c ON c.category_id = p.category_id\nLEFT JOIN reviews r ON r.product_id = p.product_id\nGROUP BY p.product_id\nORDER BY p.unit_price DESC;".into(),
        },
        SqlSnippet {
            title: "Inspect Orders (Editable Grid)".into(),
            category: "Table CRUD".into(),
            description: "Single-table SELECT that unlocks inline cell editing, insert, and delete".into(),
            sql: "SELECT *\nFROM orders\nORDER BY order_id DESC\nLIMIT 100;".into(),
        },
        SqlSnippet {
            title: "Customer JSON Preferences".into(),
            category: "Diagnostics".into(),
            description: "Inspect JSON metadata cells using the right-hand Cell Inspector".into(),
            sql: "SELECT customer_id, full_name, email, tier, preferences_json\nFROM customers\nORDER BY customer_id;".into(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{ColumnMeta, TableMeta};

    #[test]
    fn formats_sql_cleanly() {
        let formatted = format_sql("select id, name from customers where tier = 'Pro' and country = 'US' order by id desc limit 10;");
        assert!(formatted.contains("SELECT id, name"));
        assert!(formatted.contains("\nFROM customers"));
        assert!(formatted.contains("\nWHERE"));
        assert!(formatted.contains("\n  AND"));
        assert!(formatted.contains("\nORDER BY"));
    }

    #[test]
    fn autocomplete_matches_tables_and_columns() {
        let schema = SchemaGraph {
            tables: vec![TableMeta {
                schema: "main".into(),
                name: "customers".into(),
                is_view: false,
                row_count_estimate: Some(10),
                size_bytes: None,
                ddl: None,
                columns: vec![ColumnMeta {
                    name: "customer_id".into(),
                    data_type: "INTEGER".into(),
                    nullable: false,
                    is_primary_key: true,
                    is_foreign_key: false,
                    default_value: None,
                }],
            }],
            ..Default::default()
        };

        let (pfx, items) = autocomplete_suggestions("SELECT * FROM cust", &schema);
        assert_eq!(pfx, "cust");
        assert!(items.iter().any(|i| i.insert_text == "customers"));

        let (pfx2, items2) = autocomplete_suggestions("SELECT customers.cust", &schema);
        assert_eq!(pfx2, "customers.cust");
        assert!(items2.iter().any(|i| i.insert_text == "customers.customer_id"));
    }
}
