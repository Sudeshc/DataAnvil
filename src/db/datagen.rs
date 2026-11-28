// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

//! Realistic Mock / Synthetic Test Data Generator for SQL tables & MongoDB collections.

use crate::models::{CellValue, ForeignKeyMeta, MockColumnRule, MockGeneratorKind, TableMeta};
use std::collections::HashMap;

const FIRST_NAMES: &[&str] = &[
    "Maya", "Liam", "Sofia", "Noah", "Ava", "Ethan", "Priya", "Lucas", "Chloe", "Arjun",
    "Elena", "Mateo", "Zara", "Owen", "Nadia", "Caleb",
];
const LAST_NAMES: &[&str] = &[
    "Lin", "Patel", "Silva", "Kim", "Okafor", "Rossi", "Chen", "Walker", "Nair", "Gomez",
    "Brooks", "Kowalski", "Tanaka", "Wright", "Alvarez", "Hughes",
];
const COMPANIES: &[&str] = &[
    "Acme Cloud", "Globex Systems", "Northstar Labs", "Vertex Data", "Nimbus Tech",
    "Pulse Analytics", "Apex Robotics", "Horizon FinTech", "Quantum Grid", "Helios IO",
];
const CITIES: &[&str] = &[
    "Seattle", "Austin", "Toronto", "London", "Berlin", "Tokyo", "Bengaluru", "Sydney",
    "New York", "Dublin", "Singapore", "Amsterdam",
];
const COUNTRIES: &[&str] = &[
    "USA", "Canada", "UK", "Germany", "Japan", "India", "Australia", "Netherlands", "Ireland",
    "Singapore",
];
const STATUSES: &[&str] = &["active", "pending", "processing", "completed", "shipped", "archived"];

/// Deterministic fast PRNG (SplitMix64) so zero extra crates are needed.
struct FastRng(u64);

impl FastRng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_add(0x9E37_79B9_7F4A_7C15))
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn pick<'a>(&mut self, items: &'a [&'a str]) -> &'a str {
        items[(self.next_u64() as usize) % items.len()]
    }

    fn range_i64(&mut self, min: i64, max: i64) -> i64 {
        if max <= min {
            return min;
        }
        let span = (max - min) as u64 + 1;
        min + (self.next_u64() % span) as i64
    }
}

/// Auto-infers smart realistic generators for every column in a table.
pub fn build_default_mock_rules(table: &TableMeta, fks: &[ForeignKeyMeta]) -> Vec<MockColumnRule> {
    table
        .columns
        .iter()
        .map(|col| {
            let lower = col.name.to_lowercase();
            let ty = col.data_type.to_lowercase();
            let fk = fks.iter().find(|f| {
                f.from_table.eq_ignore_ascii_case(&table.name)
                    && f.from_column.eq_ignore_ascii_case(&col.name)
            });

            let generator = if let Some(_fk) = fk {
                MockGeneratorKind::ForeignKeySample
            } else if col.is_primary_key
                && (lower == "id"
                    || lower == "_id"
                    || ty.contains("serial")
                    || col
                        .default_value
                        .as_deref()
                        .unwrap_or("")
                        .to_lowercase()
                        .contains("nextval"))
            {
                MockGeneratorKind::SkipAutoIncrement
            } else {
                infer_generator(&lower, &ty)
            };

            MockColumnRule {
                column_name: col.name.clone(),
                data_type: col.data_type.clone(),
                generator,
                fk_target: fk.map(|f| (f.to_table.clone(), f.to_column.clone())),
                static_value: String::new(),
                min_int: 1,
                max_int: 1000,
            }
        })
        .collect()
}

fn infer_generator(name: &str, ty: &str) -> MockGeneratorKind {
    if name.contains("email") {
        MockGeneratorKind::Email
    } else if name.contains("uuid") || name.contains("guid") || ty.contains("uuid") {
        MockGeneratorKind::Uuid
    } else if name.contains("phone") || name.contains("mobile") {
        MockGeneratorKind::Phone
    } else if name.contains("company") || name.contains("org") || name.contains("vendor") {
        MockGeneratorKind::Company
    } else if name.contains("city") {
        MockGeneratorKind::City
    } else if name.contains("country") {
        MockGeneratorKind::Country
    } else if name.contains("status") || name.contains("state") || name.contains("tier") {
        MockGeneratorKind::Status
    } else if name.contains("name") || name.contains("customer") || name.contains("author") {
        MockGeneratorKind::FullName
    } else if name.contains("price")
        || name.contains("amount")
        || name.contains("total")
        || name.contains("salary")
        || name.contains("budget")
        || name.contains("cost")
        || ty.contains("dec")
        || ty.contains("num")
        || ty.contains("float")
        || ty.contains("double")
        || ty.contains("real")
    {
        MockGeneratorKind::Price
    } else if ty.contains("bool") || ty == "bit" || name.starts_with("is_") || name.starts_with("has_") {
        MockGeneratorKind::Bool
    } else if ty.contains("timestamp") || ty.contains("datetime") || name.ends_with("_at") {
        MockGeneratorKind::Timestamp
    } else if ty.contains("date") || name.contains("date") {
        MockGeneratorKind::RecentDate
    } else if ty.contains("json") || name.contains("meta") || name.contains("payload") {
        MockGeneratorKind::JsonObject
    } else if ty.contains("int") {
        MockGeneratorKind::IntRange
    } else {
        MockGeneratorKind::FullName
    }
}

/// Generates `row_count` synthetic rows given rules and optional sampled FK parent values.
pub fn generate_mock_rows(
    rules: &[MockColumnRule],
    row_count: usize,
    fk_pools: &HashMap<String, Vec<CellValue>>,
    seed: u64,
) -> (Vec<String>, Vec<Vec<CellValue>>) {
    let mut rng = FastRng::new(seed);
    let active_rules: Vec<&MockColumnRule> = rules
        .iter()
        .filter(|r| r.generator != MockGeneratorKind::SkipAutoIncrement)
        .collect();
    let cols: Vec<String> = active_rules.iter().map(|r| r.column_name.clone()).collect();
    let mut rows = Vec::with_capacity(row_count);

    for idx in 0..row_count {
        let mut row = Vec::with_capacity(active_rules.len());
        let first = rng.pick(FIRST_NAMES);
        let last = rng.pick(LAST_NAMES);

        for rule in &active_rules {
            let kind = if rule.generator == MockGeneratorKind::Auto {
                infer_generator(&rule.column_name.to_lowercase(), &rule.data_type.to_lowercase())
            } else {
                rule.generator
            };

            let val = match kind {
                MockGeneratorKind::SkipAutoIncrement => continue,
                MockGeneratorKind::FullName => CellValue::Text(format!("{} {}", first, last)),
                MockGeneratorKind::Email => CellValue::Text(format!(
                    "{}.{}.{}@example.io",
                    first.to_lowercase(),
                    last.to_lowercase(),
                    100 + (rng.next_u64() % 900) + idx as u64
                )),
                MockGeneratorKind::Uuid => {
                    let a = rng.next_u64();
                    let b = rng.next_u64();
                    CellValue::Text(format!(
                        "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
                        (a >> 32) as u32,
                        ((a >> 16) & 0xffff) as u16,
                        (a & 0x0fff) as u16,
                        (0x8000 | ((b >> 48) & 0x3fff)) as u16,
                        b & 0xffff_ffff_ffff
                    ))
                }
                MockGeneratorKind::Phone => CellValue::Text(format!(
                    "+1-{:03}-{:03}-{:04}",
                    200 + (rng.next_u64() % 799),
                    200 + (rng.next_u64() % 799),
                    rng.next_u64() % 10_000
                )),
                MockGeneratorKind::Company => CellValue::Text(rng.pick(COMPANIES).into()),
                MockGeneratorKind::City => CellValue::Text(rng.pick(CITIES).into()),
                MockGeneratorKind::Country => CellValue::Text(rng.pick(COUNTRIES).into()),
                MockGeneratorKind::Status => CellValue::Text(rng.pick(STATUSES).into()),
                MockGeneratorKind::Price => {
                    let cents = 999 + (rng.next_u64() % 249_000);
                    CellValue::Float((cents as f64) / 100.0)
                }
                MockGeneratorKind::IntRange => {
                    CellValue::Int(rng.range_i64(rule.min_int, rule.max_int))
                }
                MockGeneratorKind::Bool => CellValue::Bool(rng.next_u64().is_multiple_of(2)),
                MockGeneratorKind::RecentDate => {
                    let days_back = (rng.next_u64() % 365) as i64;
                    let d = chrono::Utc::now().date_naive() - chrono::Duration::days(days_back);
                    CellValue::Text(d.format("%Y-%m-%d").to_string())
                }
                MockGeneratorKind::Timestamp => {
                    let secs_back = (rng.next_u64() % (86400 * 180)) as i64;
                    let dt = chrono::Utc::now() - chrono::Duration::seconds(secs_back);
                    CellValue::Text(dt.format("%Y-%m-%d %H:%M:%S").to_string())
                }
                MockGeneratorKind::JsonObject => CellValue::Text(format!(
                    "{{\"source\":\"dataforge\",\"score\":{},\"verified\":{}}}",
                    rng.range_i64(50, 100),
                    rng.next_u64().is_multiple_of(2)
                )),
                MockGeneratorKind::ForeignKeySample => {
                    if let Some(pool) = fk_pools.get(&rule.column_name) {
                        if !pool.is_empty() {
                            pool[(rng.next_u64() as usize) % pool.len()].clone()
                        } else {
                            CellValue::Int(1)
                        }
                    } else {
                        CellValue::Int(1)
                    }
                }
                MockGeneratorKind::StaticValue => CellValue::Text(rule.static_value.clone()),
                MockGeneratorKind::Auto => CellValue::Text(format!("sample_{}", idx + 1)),
            };
            row.push(val);
        }
        rows.push(row);
    }

    (cols, rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::ColumnMeta;

    #[test]
    fn generates_realistic_mock_rows_and_skips_auto_pk() {
        let tbl = TableMeta {
            schema: "public".into(),
            name: "customers".into(),
            is_view: false,
            row_count_estimate: Some(0),
            columns: vec![
                ColumnMeta {
                    name: "id".into(),
                    data_type: "SERIAL".into(),
                    nullable: false,
                    is_primary_key: true,
                    is_foreign_key: false,
                    default_value: None,
                },
                ColumnMeta {
                    name: "full_name".into(),
                    data_type: "VARCHAR(100)".into(),
                    nullable: false,
                    is_primary_key: false,
                    is_foreign_key: false,
                    default_value: None,
                },
                ColumnMeta {
                    name: "email".into(),
                    data_type: "VARCHAR(150)".into(),
                    nullable: false,
                    is_primary_key: false,
                    is_foreign_key: false,
                    default_value: None,
                },
                ColumnMeta {
                    name: "total_price".into(),
                    data_type: "DECIMAL(10,2)".into(),
                    nullable: false,
                    is_primary_key: false,
                    is_foreign_key: false,
                    default_value: None,
                },
            ],
            ddl: None,
        };
        let rules = build_default_mock_rules(&tbl, &[]);
        assert_eq!(rules[0].generator, MockGeneratorKind::SkipAutoIncrement);
        assert_eq!(rules[2].generator, MockGeneratorKind::Email);
        let (cols, rows) = generate_mock_rows(&rules, 5, &HashMap::new(), 42);
        assert_eq!(cols, vec!["full_name", "email", "total_price"]);
        assert_eq!(rows.len(), 5);
        assert!(rows[0][1].display_text().contains('@'));
    }
}
