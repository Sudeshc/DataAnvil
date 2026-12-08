// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

//! Realistic Mock / Synthetic Test Data Generator for SQL tables & MongoDB collections.
//!
//! Automatically respects:
//! - Auto-increment / SERIAL / IDENTITY primary keys & MongoDB `_id` (skipped automatically)
//! - Foreign Key parent sampling (queries live parent keys so FK constraints stay valid)
//! - UNIQUE indexes & unique columns (appends deterministic unique tags so repeated runs never collide)
//! - `VARCHAR(N)` / `NVARCHAR(N)` / `CHAR(N)` max lengths
//! - `DECIMAL(P, S)` / `NUMERIC(P, S)` precision & scale bounds

use crate::models::{
    CellValue, ForeignKeyMeta, IndexMeta, MockColumnRule, MockGeneratorKind, TableMeta,
};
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
const STATUSES: &[&str] = &["active", "pending", "processing", "completed", "shipped", "paid"];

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

/// Parses max char length from types like `VARCHAR(16)`, `NVARCHAR(80)`, `CHAR(10)`.
fn parse_max_char_len(data_type: &str) -> Option<usize> {
    let lower = data_type.to_lowercase();
    if !(lower.contains("char") || lower.contains("string")) {
        return None;
    }
    let start = lower.find('(')?;
    let end = lower[start + 1..].find(')')?;
    let inside = lower[start + 1..start + 1 + end].trim();
    if inside == "max" {
        return None;
    }
    inside.parse::<usize>().ok().filter(|&n| n > 0)
}

/// Parses `(precision, scale)` from `DECIMAL(10, 2)` or `NUMERIC(3, 2)`.
fn parse_decimal_precision(data_type: &str) -> Option<(u32, u32)> {
    let lower = data_type.to_lowercase();
    if !(lower.contains("dec") || lower.contains("num")) {
        return None;
    }
    let start = lower.find('(')?;
    let end = lower[start + 1..].find(')')?;
    let inside = &lower[start + 1..start + 1 + end];
    let mut parts = inside.split(',').map(|s| s.trim().parse::<u32>().ok());
    let p = parts.next()??;
    let s = parts.next().flatten().unwrap_or(0);
    Some((p, s))
}

fn fit_string_len(s: String, max_len: Option<usize>) -> String {
    match max_len {
        Some(limit) if s.chars().count() > limit => s.chars().take(limit).collect(),
        _ => s,
    }
}

/// Auto-infers smart realistic generators for every column in a table.
pub fn build_default_mock_rules(
    table: &TableMeta,
    fks: &[ForeignKeyMeta],
    indexes: &[IndexMeta],
) -> Vec<MockColumnRule> {
    let pk_count = table.columns.iter().filter(|c| c.is_primary_key).count();
    let ddl_upper = table.ddl.as_deref().unwrap_or("").to_uppercase();

    let mut rules: Vec<MockColumnRule> = table
        .columns
        .iter()
        .map(|col| {
            let lower = col.name.to_lowercase();
            let ty = col.data_type.to_lowercase();
            let fk = fks.iter().find(|f| {
                f.from_table.eq_ignore_ascii_case(&table.name)
                    && f.from_column.eq_ignore_ascii_case(&col.name)
            });

            let has_unique_idx = indexes.iter().any(|ix| {
                ix.is_unique
                    && !ix.is_primary
                    && ix.table_name.eq_ignore_ascii_case(&table.name)
                    && ix.columns.iter().any(|c| c.eq_ignore_ascii_case(&col.name))
            });
            let ddl_has_unique = !ddl_upper.is_empty()
                && ddl_upper.lines().any(|line| {
                    line.contains(&col.name.to_uppercase()) && line.contains("UNIQUE")
                });
            let is_unique = has_unique_idx
                || ddl_has_unique
                || (col.is_primary_key && pk_count == 1)
                || lower == "sku"
                || lower == "code"
                || lower.ends_with("_code")
                || lower.ends_with("_no")
                || lower.ends_with("_number");

            let default_lower = col
                .default_value
                .as_deref()
                .unwrap_or("")
                .to_lowercase();

            let is_auto_pk = lower == "_id"
                || (col.is_primary_key
                    && fk.is_none()
                    && (ty.contains("serial")
                        || default_lower.contains("nextval")
                        || default_lower.contains("identity")
                        || (pk_count == 1
                            && (ty.contains("int")
                                || lower == "id"
                                || lower.ends_with("_id")))));

            let generator = if let Some(_fk) = fk {
                MockGeneratorKind::ForeignKeySample
            } else if is_auto_pk {
                MockGeneratorKind::SkipAutoIncrement
            } else {
                infer_generator(&lower, &ty)
            };

            let (min_int, max_int) = if lower.contains("rating") {
                (1, 5)
            } else if lower.contains("pct") || lower.contains("percent") {
                (0, 30)
            } else if lower == "active" || lower.starts_with("is_") || lower.starts_with("has_") {
                (0, 1)
            } else {
                (1, 1000)
            };

            MockColumnRule {
                column_name: col.name.clone(),
                data_type: col.data_type.clone(),
                generator,
                fk_target: fk.map(|f| (f.to_table.clone(), f.to_column.clone())),
                static_value: String::new(),
                min_int,
                max_int,
                is_unique,
            }
        })
        .collect();

    // For schemaless document collections (MongoDB / DocumentDB / CouchDB) where O(1) metadata
    // introspection only lists `_id`, seed realistic default document fields so Mock Data Gen works!
    if table.columns.len() == 1
        && table.columns[0].name == "_id"
        && !rules
            .iter()
            .any(|r| r.generator != MockGeneratorKind::SkipAutoIncrement)
    {
        for (fname, ftype, fgen, uniq) in [
            ("name", "String", MockGeneratorKind::FullName, false),
            ("email", "String", MockGeneratorKind::Email, true),
            ("status", "String", MockGeneratorKind::Status, false),
            ("created_at", "Date", MockGeneratorKind::Timestamp, false),
        ] {
            rules.push(MockColumnRule {
                column_name: fname.into(),
                data_type: ftype.into(),
                generator: fgen,
                fk_target: None,
                static_value: String::new(),
                min_int: 1,
                max_int: 1000,
                is_unique: uniq,
            });
        }
    }

    rules
}

fn infer_generator(name: &str, ty: &str) -> MockGeneratorKind {
    // 1. Strict SQL data type always wins over column name heuristics
    //    (e.g., `capacity_units INT` must NEVER match `city`!).
    if ty.contains("bool") || ty == "bit" {
        return MockGeneratorKind::Bool;
    }
    if ty.contains("int") || ty.contains("serial") {
        return MockGeneratorKind::IntRange;
    }
    if ty.contains("dec")
        || ty.contains("num")
        || ty.contains("float")
        || ty.contains("double")
        || ty.contains("real")
        || ty.contains("money")
    {
        return MockGeneratorKind::Price;
    }
    if ty.contains("timestamp") || ty.contains("datetime") {
        return MockGeneratorKind::Timestamp;
    }
    if ty == "date" || ty.starts_with("date ") {
        return MockGeneratorKind::RecentDate;
    }
    if ty.contains("json") {
        return MockGeneratorKind::JsonObject;
    }
    if ty.contains("uuid") || ty.contains("uniqueidentifier") {
        return MockGeneratorKind::Uuid;
    }

    // 2. For text / dynamic / NoSQL fields, infer from column name
    if name.contains("email") {
        MockGeneratorKind::Email
    } else if name.contains("uuid") || name.contains("guid") {
        MockGeneratorKind::Uuid
    } else if name == "sku"
        || name == "code"
        || name.ends_with("_code")
        || name.ends_with("_no")
        || name.ends_with("_number")
        || name.contains("slug")
    {
        MockGeneratorKind::UniqueCode
    } else if name.contains("phone") || name.contains("mobile") {
        MockGeneratorKind::Phone
    } else if name.contains("company") || name.contains("org") || name.contains("vendor") {
        MockGeneratorKind::Company
    } else if name == "city" || name.ends_with("_city") || name.starts_with("city_") {
        MockGeneratorKind::City
    } else if name.contains("country") || name.contains("region") {
        MockGeneratorKind::Country
    } else if name.contains("status")
        || name.contains("state")
        || name.contains("tier")
        || name.contains("method")
    {
        MockGeneratorKind::Status
    } else if name.ends_with("_at") {
        MockGeneratorKind::Timestamp
    } else if name.contains("date") || name.ends_with("_on") || name.contains("restocked") {
        MockGeneratorKind::RecentDate
    } else if name.contains("json")
        || name.contains("meta")
        || name.contains("payload")
        || name.contains("specs")
        || name.contains("preferences")
        || name.contains("address")
        || name.contains("shipping")
    {
        MockGeneratorKind::JsonObject
    } else if name.contains("price")
        || name.contains("amount")
        || name.contains("total")
        || name.contains("salary")
        || name.contains("budget")
        || name.contains("cost")
        || name.contains("ltv")
    {
        MockGeneratorKind::Price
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
    let run_tag = (seed.wrapping_shr(8) % 90_000) + 10_000;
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
            let max_len = parse_max_char_len(&rule.data_type);
            let uniq_seq = run_tag + idx as u64;

            let val = match kind {
                MockGeneratorKind::SkipAutoIncrement => continue,
                MockGeneratorKind::FullName => {
                    let s = if rule.is_unique {
                        format!("{} {} #{}", first, last, uniq_seq)
                    } else {
                        format!("{} {}", first, last)
                    };
                    CellValue::Text(fit_string_len(s, max_len))
                }
                MockGeneratorKind::Email => {
                    let s = format!(
                        "{}.{}.{}@example.io",
                        first.to_lowercase(),
                        last.to_lowercase(),
                        uniq_seq
                    );
                    CellValue::Text(fit_string_len(s, max_len))
                }
                MockGeneratorKind::UniqueCode => {
                    let prefix: String = rule
                        .column_name
                        .chars()
                        .filter(|c| c.is_ascii_alphabetic())
                        .take(3)
                        .collect::<String>()
                        .to_uppercase();
                    let pfx = if prefix.is_empty() { "COD" } else { &prefix };
                    let s = format!("{}-{:05}-{}", pfx, run_tag % 100_000, idx + 1);
                    CellValue::Text(fit_string_len(s, max_len))
                }
                MockGeneratorKind::Uuid => {
                    let a = rng.next_u64();
                    let b = rng.next_u64();
                    let s = format!(
                        "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
                        (a >> 32) as u32,
                        ((a >> 16) & 0xffff) as u16,
                        (a & 0x0fff) as u16,
                        (0x8000 | ((b >> 48) & 0x3fff)) as u16,
                        b & 0xffff_ffff_ffff
                    );
                    CellValue::Text(fit_string_len(s, max_len))
                }
                MockGeneratorKind::Phone => {
                    let s = format!(
                        "+1-{:03}-{:03}-{:04}",
                        200 + (rng.next_u64() % 799),
                        200 + (rng.next_u64() % 799),
                        rng.next_u64() % 10_000
                    );
                    CellValue::Text(fit_string_len(s, max_len))
                }
                MockGeneratorKind::Company => {
                    let base = rng.pick(COMPANIES);
                    let s = if rule.is_unique {
                        format!("{} #{}", base, uniq_seq)
                    } else {
                        base.to_string()
                    };
                    CellValue::Text(fit_string_len(s, max_len))
                }
                MockGeneratorKind::City => {
                    let base = rng.pick(CITIES);
                    let s = if rule.is_unique {
                        format!("{}-{}", base, uniq_seq)
                    } else {
                        base.to_string()
                    };
                    CellValue::Text(fit_string_len(s, max_len))
                }
                MockGeneratorKind::Country => {
                    let s = rng.pick(COUNTRIES).to_string();
                    CellValue::Text(fit_string_len(s, max_len))
                }
                MockGeneratorKind::Status => {
                    let s = rng.pick(STATUSES).to_string();
                    CellValue::Text(fit_string_len(s, max_len))
                }
                MockGeneratorKind::Price => {
                    let mut upper = 2499.99_f64;
                    if rule.column_name.to_lowercase().contains("rating") {
                        upper = 5.0;
                    } else if rule.column_name.to_lowercase().contains("pct")
                        || rule.column_name.to_lowercase().contains("discount")
                        || rule.column_name.to_lowercase().contains("margin")
                    {
                        upper = 45.0;
                    }
                    if let Some((prec, scale)) = parse_decimal_precision(&rule.data_type) {
                        let int_digits = prec.saturating_sub(scale);
                        let max_allowed = if int_digits == 0 {
                            0.99
                        } else {
                            10_f64.powi(int_digits.min(8) as i32) - 1.0
                        };
                        upper = upper.min(max_allowed);
                    }
                    let lo = if upper <= 5.0 { 1.0 } else { 5.0_f64.min(upper * 0.1) };
                    let frac = (rng.next_u64() % 10_000) as f64 / 10_000.0;
                    let raw = lo + frac * (upper - lo).max(0.01);
                    let rounded = (raw * 100.0).round() / 100.0;
                    CellValue::Float(rounded)
                }
                MockGeneratorKind::IntRange => {
                    if rule.is_unique {
                        CellValue::Int((run_tag as i64) * 10 + idx as i64)
                    } else {
                        CellValue::Int(rng.range_i64(rule.min_int, rule.max_int))
                    }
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
                    "{{\"source\":\"DataAnvil\",\"score\":{},\"verified\":{}}}",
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
                MockGeneratorKind::StaticValue => {
                    CellValue::Text(fit_string_len(rule.static_value.clone(), max_len))
                }
                MockGeneratorKind::Auto => {
                    CellValue::Text(fit_string_len(format!("sample_{}", uniq_seq), max_len))
                }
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
    fn generates_realistic_mock_rows_respecting_pk_unique_varchar_and_decimal() {
        let tbl = TableMeta {
            schema: "public".into(),
            name: "suppliers".into(),
            is_view: false,
            row_count_estimate: Some(0),
            size_bytes: None,
            columns: vec![
                ColumnMeta {
                    name: "supplier_id".into(),
                    data_type: "INT".into(),
                    nullable: false,
                    is_primary_key: true,
                    is_foreign_key: false,
                    default_value: None,
                },
                ColumnMeta {
                    name: "code".into(),
                    data_type: "VARCHAR(16)".into(),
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
                    name: "rating".into(),
                    data_type: "DECIMAL(3,2)".into(),
                    nullable: false,
                    is_primary_key: false,
                    is_foreign_key: false,
                    default_value: None,
                },
            ],
            ddl: None,
        };
        let rules = build_default_mock_rules(&tbl, &[], &[]);
        assert_eq!(rules[0].generator, MockGeneratorKind::SkipAutoIncrement);
        assert_eq!(rules[1].generator, MockGeneratorKind::UniqueCode);
        assert_eq!(rules[2].generator, MockGeneratorKind::Email);
        let (cols, rows) = generate_mock_rows(&rules, 10, &HashMap::new(), 42);
        assert_eq!(cols, vec!["code", "email", "rating"]);
        assert_eq!(rows.len(), 10);
        for r in &rows {
            assert!(r[0].display_text().len() <= 16);
            assert!(r[1].display_text().contains('@'));
            let rating = r[2].as_f64().unwrap();
            assert!(
                (1.0..=9.99).contains(&rating),
                "rating out of DECIMAL(3,2): {}",
                rating
            );
        }
    }
}
