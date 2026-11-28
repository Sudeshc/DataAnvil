// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

//! Named SQL Query Parameters (`:param`, `@param`, `$1`) and Visual Query Builder.

use crate::models::{EngineKind, SchemaGraph};
use std::collections::BTreeMap;

/// Extracts unique named/positional parameters (`:name`, `@name`, `$1`) outside
/// string literals, comments, and PostgreSQL `::type` casts.
pub fn extract_sql_parameters(sql: &str) -> Vec<String> {
    let chars: Vec<char> = sql.chars().collect();
    let len = chars.len();
    let mut i = 0usize;
    let mut params = Vec::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut in_line_comment = false;
    let mut in_block_comment = false;

    while i < len {
        let ch = chars[i];
        let next = chars.get(i + 1).copied();

        if in_line_comment {
            if ch == '\n' {
                in_line_comment = false;
            }
            i += 1;
            continue;
        }
        if in_block_comment {
            if ch == '*' && next == Some('/') {
                in_block_comment = false;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if in_single {
            if ch == '\'' {
                if next == Some('\'') {
                    i += 2;
                    continue;
                }
                in_single = false;
            }
            i += 1;
            continue;
        }
        if in_double {
            if ch == '"' {
                in_double = false;
            }
            i += 1;
            continue;
        }

        if ch == '-' && next == Some('-') {
            in_line_comment = true;
            i += 2;
            continue;
        }
        if ch == '/' && next == Some('*') {
            in_block_comment = true;
            i += 2;
            continue;
        }
        if ch == '\'' {
            in_single = true;
            i += 1;
            continue;
        }
        if ch == '"' {
            in_double = true;
            i += 1;
            continue;
        }

        let prev = if i > 0 { Some(chars[i - 1]) } else { None };
        // Ignore PostgreSQL `::type` cast and MongoDB `{$regex}` / `$gt` JSON keys
        let is_param_prefix = match ch {
            ':' => prev != Some(':') && next.is_some_and(|c| c.is_ascii_alphabetic() || c == '_'),
            '@' => prev != Some('@') && next.is_some_and(|c| c.is_ascii_alphabetic() || c == '_'),
            '$' => next.is_some_and(|c| c.is_ascii_digit()),
            _ => false,
        };

        if is_param_prefix {
            let mut j = i + 1;
            while j < len && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') {
                j += 1;
            }
            let token: String = chars[i..j].iter().collect();
            if !params.contains(&token) {
                params.push(token);
            }
            i = j;
            continue;
        }

        i += 1;
    }

    params
}

/// Formats a parameter input value as a safe SQL literal (numbers, booleans, NULL stay unquoted;
/// strings get single-quoted and escaped unless already quoted).
fn format_param_value(raw: &str) -> String {
    let t = raw.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("null") {
        return "NULL".into();
    }
    if t.eq_ignore_ascii_case("true") || t.eq_ignore_ascii_case("false") {
        return t.to_uppercase();
    }
    if t.parse::<i64>().is_ok() || t.parse::<f64>().is_ok() {
        return t.to_string();
    }
    if (t.starts_with('\'') && t.ends_with('\'') && t.len() >= 2)
        || (t.starts_with('(') && t.ends_with(')'))
    {
        return t.to_string();
    }
    format!("'{}'", t.replace('\'', "''"))
}

/// Substitutes parameter tokens outside strings/comments with provided values.
pub fn substitute_sql_parameters(sql: &str, values: &BTreeMap<String, String>) -> String {
    if values.is_empty() {
        return sql.to_string();
    }
    let chars: Vec<char> = sql.chars().collect();
    let len = chars.len();
    let mut i = 0usize;
    let mut out = String::with_capacity(sql.len() + 32);
    let mut in_single = false;
    let mut in_double = false;
    let mut in_line_comment = false;
    let mut in_block_comment = false;

    while i < len {
        let ch = chars[i];
        let next = chars.get(i + 1).copied();

        if in_line_comment {
            out.push(ch);
            if ch == '\n' {
                in_line_comment = false;
            }
            i += 1;
            continue;
        }
        if in_block_comment {
            out.push(ch);
            if ch == '*' && next == Some('/') {
                out.push('/');
                in_block_comment = false;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if in_single {
            out.push(ch);
            if ch == '\'' {
                if next == Some('\'') {
                    out.push('\'');
                    i += 2;
                    continue;
                }
                in_single = false;
            }
            i += 1;
            continue;
        }
        if in_double {
            out.push(ch);
            if ch == '"' {
                in_double = false;
            }
            i += 1;
            continue;
        }

        if ch == '-' && next == Some('-') {
            out.push_str("--");
            in_line_comment = true;
            i += 2;
            continue;
        }
        if ch == '/' && next == Some('*') {
            out.push_str("/*");
            in_block_comment = true;
            i += 2;
            continue;
        }
        if ch == '\'' {
            in_single = true;
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == '"' {
            in_double = true;
            out.push(ch);
            i += 1;
            continue;
        }

        let prev = if i > 0 { Some(chars[i - 1]) } else { None };
        let is_param_prefix = match ch {
            ':' => prev != Some(':') && next.is_some_and(|c| c.is_ascii_alphabetic() || c == '_'),
            '@' => prev != Some('@') && next.is_some_and(|c| c.is_ascii_alphabetic() || c == '_'),
            '$' => next.is_some_and(|c| c.is_ascii_digit()),
            _ => false,
        };
        if is_param_prefix {
            let mut j = i + 1;
            while j < len && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') {
                j += 1;
            }
            let token: String = chars[i..j].iter().collect();
            if let Some(val) = values.get(&token) {
                out.push_str(&format_param_value(val));
            } else {
                out.push_str(&token);
            }
            i = j;
            continue;
        }

        out.push(ch);
        i += 1;
    }

    out
}

// ==================== VISUAL QUERY BUILDER ====================

#[derive(Debug, Clone)]
pub struct QbSelectColumn {
    pub table: String,
    pub column: String,
    pub aggregate: String, // "", "COUNT", "SUM", "AVG", "MIN", "MAX"
    pub alias: String,
}

#[derive(Debug, Clone)]
pub struct QbJoin {
    pub join_type: String, // "INNER JOIN", "LEFT JOIN", "RIGHT JOIN"
    pub left_table: String,
    pub left_col: String,
    pub right_table: String,
    pub right_col: String,
}

#[derive(Debug, Clone)]
pub struct QbCondition {
    pub connector: String, // "AND" / "OR"
    pub column_expr: String,
    pub operator: String, // "=", "!=", ">", "<", ">=", "<=", "LIKE", "IS NULL", "IS NOT NULL"
    pub value: String,
}

#[derive(Debug, Clone)]
pub struct QueryBuilderState {
    pub conn_id: String,
    pub base_table: String,
    pub joined_tables: Vec<String>,
    pub joins: Vec<QbJoin>,
    pub selected_cols: Vec<QbSelectColumn>,
    pub conditions: Vec<QbCondition>,
    pub group_by: String,
    pub order_by: String,
    pub order_desc: bool,
    pub limit: usize,
    pub distinct: bool,
}

impl Default for QueryBuilderState {
    fn default() -> Self {
        Self {
            conn_id: String::new(),
            base_table: String::new(),
            joined_tables: Vec::new(),
            joins: Vec::new(),
            selected_cols: Vec::new(),
            conditions: Vec::new(),
            group_by: String::new(),
            order_by: String::new(),
            order_desc: false,
            limit: 100,
            distinct: false,
        }
    }
}

impl QueryBuilderState {
    /// Auto-detects an FK join between `new_table` and any already-added table.
    pub fn add_table_with_auto_join(&mut self, table_name: &str, schema: &SchemaGraph) {
        if self.base_table.is_empty() {
            self.base_table = table_name.to_string();
            return;
        }
        if self.base_table.eq_ignore_ascii_case(table_name)
            || self
                .joined_tables
                .iter()
                .any(|t| t.eq_ignore_ascii_case(table_name))
        {
            return;
        }

        let existing: Vec<String> = std::iter::once(self.base_table.clone())
            .chain(self.joined_tables.iter().cloned())
            .collect();

        // Try matching foreign keys in either direction
        let mut found_join = None;
        for fk in &schema.foreign_keys {
            if fk.from_table.eq_ignore_ascii_case(table_name)
                && existing.iter().any(|e| e.eq_ignore_ascii_case(&fk.to_table))
            {
                found_join = Some(QbJoin {
                    join_type: "INNER JOIN".into(),
                    left_table: fk.to_table.clone(),
                    left_col: fk.to_column.clone(),
                    right_table: fk.from_table.clone(),
                    right_col: fk.from_column.clone(),
                });
                break;
            }
            if fk.to_table.eq_ignore_ascii_case(table_name)
                && existing
                    .iter()
                    .any(|e| e.eq_ignore_ascii_case(&fk.from_table))
            {
                found_join = Some(QbJoin {
                    join_type: "INNER JOIN".into(),
                    left_table: fk.from_table.clone(),
                    left_col: fk.from_column.clone(),
                    right_table: fk.to_table.clone(),
                    right_col: fk.to_column.clone(),
                });
                break;
            }
        }

        self.joined_tables.push(table_name.to_string());
        self.joins.push(found_join.unwrap_or_else(|| QbJoin {
            join_type: "LEFT JOIN".into(),
            left_table: self.base_table.clone(),
            left_col: "id".into(),
            right_table: table_name.to_string(),
            right_col: "id".into(),
        }));
    }

    pub fn build_sql(&self, engine: EngineKind) -> String {
        if self.base_table.trim().is_empty() {
            return "-- Select a base table on the left to generate SQL".into();
        }
        let q = |ident: &str| engine.quote_ident(ident);

        let distinct_kw = if self.distinct { "DISTINCT " } else { "" };
        let top_clause = if engine.is_tds_wire() && self.limit > 0 {
            format!("TOP {} ", self.limit)
        } else {
            String::new()
        };

        let select_list = if self.selected_cols.is_empty() {
            "*".to_string()
        } else {
            self.selected_cols
                .iter()
                .map(|c| {
                    let base = format!("{}.{}", q(&c.table), q(&c.column));
                    let expr = if c.aggregate.trim().is_empty() {
                        base
                    } else {
                        format!("{}({})", c.aggregate.trim(), base)
                    };
                    if c.alias.trim().is_empty() {
                        expr
                    } else {
                        format!("{} AS {}", expr, q(c.alias.trim()))
                    }
                })
                .collect::<Vec<_>>()
                .join(",\n  ")
        };

        let mut sql = format!(
            "SELECT {}{}\n  {}\nFROM {}",
            distinct_kw,
            top_clause,
            select_list,
            q(&self.base_table)
        );

        for j in &self.joins {
            sql.push_str(&format!(
                "\n{} {} ON {}.{} = {}.{}",
                j.join_type,
                q(&j.right_table),
                q(&j.left_table),
                q(&j.left_col),
                q(&j.right_table),
                q(&j.right_col)
            ));
        }

        let active_conds: Vec<&QbCondition> = self
            .conditions
            .iter()
            .filter(|c| !c.column_expr.trim().is_empty())
            .collect();
        if !active_conds.is_empty() {
            sql.push_str("\nWHERE ");
            for (idx, c) in active_conds.iter().enumerate() {
                if idx > 0 {
                    sql.push_str(&format!("\n  {} ", c.connector));
                }
                if c.operator == "IS NULL" || c.operator == "IS NOT NULL" {
                    sql.push_str(&format!("{} {}", c.column_expr.trim(), c.operator));
                } else {
                    sql.push_str(&format!(
                        "{} {} {}",
                        c.column_expr.trim(),
                        c.operator,
                        format_param_value(&c.value)
                    ));
                }
            }
        }

        if !self.group_by.trim().is_empty() {
            sql.push_str(&format!("\nGROUP BY {}", self.group_by.trim()));
        }
        if !self.order_by.trim().is_empty() {
            sql.push_str(&format!(
                "\nORDER BY {}{}",
                self.order_by.trim(),
                if self.order_desc { " DESC" } else { " ASC" }
            ));
        }
        if !engine.is_tds_wire() && self.limit > 0 {
            sql.push_str(&format!("\nLIMIT {}", self.limit));
        }
        sql.push(';');
        sql
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::ForeignKeyMeta;

    #[test]
    fn extracts_and_substitutes_named_sql_parameters() {
        let sql = "SELECT id::text, name FROM users WHERE status = :status AND age >= $1 AND note != ':ignored'";
        let params = extract_sql_parameters(sql);
        assert_eq!(params, vec![":status", "$1"]);

        let mut vals = BTreeMap::new();
        vals.insert(":status".into(), "active".into());
        vals.insert("$1".into(), "21".into());
        let bound = substitute_sql_parameters(sql, &vals);
        assert!(bound.contains("status = 'active'"));
        assert!(bound.contains("age >= 21"));
        assert!(bound.contains("':ignored'"));
    }

    #[test]
    fn visual_query_builder_auto_joins_on_fk() {
        let schema = SchemaGraph {
            foreign_keys: vec![ForeignKeyMeta {
                name: "fk_orders_cust".into(),
                from_schema: String::new(),
                from_table: "orders".into(),
                from_column: "customer_id".into(),
                to_schema: String::new(),
                to_table: "customers".into(),
                to_column: "id".into(),
            }],
            ..Default::default()
        };
        let mut qb = QueryBuilderState::default();
        qb.add_table_with_auto_join("customers", &schema);
        qb.add_table_with_auto_join("orders", &schema);
        qb.selected_cols.push(QbSelectColumn {
            table: "customers".into(),
            column: "name".into(),
            aggregate: String::new(),
            alias: String::new(),
        });
        qb.selected_cols.push(QbSelectColumn {
            table: "orders".into(),
            column: "total".into(),
            aggregate: "SUM".into(),
            alias: "revenue".into(),
        });
        qb.group_by = "\"customers\".\"name\"".into();
        let sql = qb.build_sql(EngineKind::Postgres);
        assert!(sql.contains("INNER JOIN \"orders\" ON \"customers\".\"id\" = \"orders\".\"customer_id\""));
        assert!(sql.contains("SUM(\"orders\".\"total\") AS \"revenue\""));
    }
}
