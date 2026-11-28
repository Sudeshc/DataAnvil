// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::models::EngineKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterOp {
    Equals,
    NotEquals,
    Contains,
    StartsWith,
    GreaterThan,
    LessThan,
    GreaterOrEqual,
    LessOrEqual,
    IsNull,
    IsNotNull,
}

impl FilterOp {
    pub fn all() -> [FilterOp; 10] {
        [
            FilterOp::Equals,
            FilterOp::NotEquals,
            FilterOp::Contains,
            FilterOp::StartsWith,
            FilterOp::GreaterThan,
            FilterOp::LessThan,
            FilterOp::GreaterOrEqual,
            FilterOp::LessOrEqual,
            FilterOp::IsNull,
            FilterOp::IsNotNull,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            FilterOp::Equals => "=",
            FilterOp::NotEquals => "!=",
            FilterOp::Contains => "contains",
            FilterOp::StartsWith => "starts with",
            FilterOp::GreaterThan => ">",
            FilterOp::LessThan => "<",
            FilterOp::GreaterOrEqual => ">=",
            FilterOp::LessOrEqual => "<=",
            FilterOp::IsNull => "IS NULL",
            FilterOp::IsNotNull => "IS NOT NULL",
        }
    }

    pub fn needs_value(self) -> bool {
        !matches!(self, FilterOp::IsNull | FilterOp::IsNotNull)
    }
}

/// A single TablePlus / Beekeeper style visual filter rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisualFilterRule {
    pub enabled: bool,
    pub column: String,
    pub op: FilterOp,
    pub value: String,
}

impl VisualFilterRule {
    pub fn new(column: String) -> Self {
        Self {
            enabled: true,
            column,
            op: FilterOp::Equals,
            value: String::new(),
        }
    }
}

/// Converts enabled visual filter rules into a safe engine-aware SQL `WHERE` expression.
pub fn build_visual_where_sql(rules: &[VisualFilterRule], engine: EngineKind) -> String {
    let mut parts = Vec::new();
    for rule in rules {
        if !rule.enabled || rule.column.trim().is_empty() {
            continue;
        }
        let col_q = engine.quote_ident(&rule.column);
        if !rule.op.needs_value() {
            let clause = match rule.op {
                FilterOp::IsNull => format!("{} IS NULL", col_q),
                FilterOp::IsNotNull => format!("{} IS NOT NULL", col_q),
                _ => continue,
            };
            parts.push(clause);
            continue;
        }
        let raw = rule.value.trim();
        if raw.is_empty() {
            continue;
        }
        let escaped = raw.replace('\'', "''");
        let sql_val = if raw.parse::<i64>().is_ok() || raw.parse::<f64>().is_ok() {
            raw.to_string()
        } else {
            format!("'{}'", escaped)
        };
        let clause = match rule.op {
            FilterOp::Equals => format!("{} = {}", col_q, sql_val),
            FilterOp::NotEquals => format!("{} <> {}", col_q, sql_val),
            FilterOp::Contains => {
                if engine == EngineKind::Postgres {
                    format!("CAST({} AS TEXT) ILIKE '%{}%'", col_q, escaped)
                } else {
                    format!("{} LIKE '%{}%'", col_q, escaped)
                }
            }
            FilterOp::StartsWith => {
                if engine == EngineKind::Postgres {
                    format!("CAST({} AS TEXT) ILIKE '{}%'", col_q, escaped)
                } else {
                    format!("{} LIKE '{}%'", col_q, escaped)
                }
            }
            FilterOp::GreaterThan => format!("{} > {}", col_q, sql_val),
            FilterOp::LessThan => format!("{} < {}", col_q, sql_val),
            FilterOp::GreaterOrEqual => format!("{} >= {}", col_q, sql_val),
            FilterOp::LessOrEqual => format!("{} <= {}", col_q, sql_val),
            FilterOp::IsNull | FilterOp::IsNotNull => unreachable!(),
        };
        parts.push(clause);
    }
    parts.join(" AND ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_safe_visual_where_clauses() {
        let rules = vec![
            VisualFilterRule {
                enabled: true,
                column: "status".into(),
                op: FilterOp::Equals,
                value: "Delivered".into(),
            },
            VisualFilterRule {
                enabled: true,
                column: "total_amount".into(),
                op: FilterOp::GreaterThan,
                value: "500".into(),
            },
            VisualFilterRule {
                enabled: true,
                column: "email".into(),
                op: FilterOp::Contains,
                value: "example".into(),
            },
            VisualFilterRule {
                enabled: false,
                column: "ignored".into(),
                op: FilterOp::IsNull,
                value: String::new(),
            },
        ];

        let pg = build_visual_where_sql(&rules, EngineKind::Postgres);
        assert_eq!(
            pg,
            "\"status\" = 'Delivered' AND \"total_amount\" > 500 AND CAST(\"email\" AS TEXT) ILIKE '%example%'"
        );

        let ms = build_visual_where_sql(&rules[0..2], EngineKind::MsSql);
        assert_eq!(ms, "[status] = 'Delivered' AND [total_amount] > 500");
    }
}
