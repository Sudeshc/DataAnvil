// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::models::{CellValue, QueryResult};
use serde_json::{Map, Value};
use std::collections::BTreeSet;

/// Parsed SQL-like SELECT query that can be translated to MongoDB/DocumentDB,
/// Elasticsearch DSL, CouchDB Mango `_find`, or DynamoDB Scan/Filter.
#[derive(Debug, Clone)]
pub struct ParsedSqlSelect {
    pub schema: Option<String>,
    pub collection: String,
    pub projection: Vec<String>, // empty = SELECT *
    pub filters: Vec<SqlCondition>,
    pub sort: Vec<(String, bool)>, // (field, ascending)
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    pub is_count: bool,
}

#[derive(Debug, Clone)]
pub enum SqlOp {
    Eq,
    Ne,
    Gt,
    Gte,
    Lt,
    Lte,
    Like,
    In,
    IsNull,
    IsNotNull,
}

#[derive(Debug, Clone)]
pub struct SqlCondition {
    pub field: String,
    pub op: SqlOp,
    pub value: Value,
}

/// Parses `SELECT ... FROM <collection> [WHERE ...] [ORDER BY ...] [LIMIT n] [OFFSET m]`
/// cleanly so users can write standard SQL against MongoDB, DocumentDB, Elasticsearch,
/// CouchDB, and DynamoDB!
pub fn parse_sql_select(raw_sql: &str) -> Result<ParsedSqlSelect, String> {
    let cleaned_lines: Vec<&str> = raw_sql
        .lines()
        .map(|l| l.split("--").next().unwrap_or(""))
        .collect();
    let sql = cleaned_lines.join(" ").trim().trim_end_matches(';').trim().to_string();
    let upper = sql.to_uppercase();

    if !upper.starts_with("SELECT ") {
        return Err("Not a SELECT statement".into());
    }

    let from_pos = find_keyword(&upper, "FROM", 6)
        .ok_or_else(|| "SQL SELECT is missing FROM <collection>".to_string())?;
    let select_part = sql[6..from_pos].trim();
    let after_from = sql[from_pos + 4..].trim();
    let after_from_up = after_from.to_uppercase();

    // Extract collection name (strip quotes and optional db/schema prefix)
    let coll_raw = after_from
        .split_whitespace()
        .next()
        .ok_or_else(|| "Missing collection/index/table name after FROM".to_string())?;
    let clean_ident = |s: &str| {
        s.trim()
            .trim_matches('"')
            .trim_matches('`')
            .trim_matches('[')
            .trim_matches(']')
            .to_string()
    };
    let (schema, collection) = if let Some((sch, tbl)) = coll_raw.split_once('.') {
        let s = clean_ident(sch);
        (if s.is_empty() { None } else { Some(s) }, clean_ident(tbl))
    } else {
        (None, clean_ident(coll_raw))
    };

    let is_count = select_part.to_uppercase().contains("COUNT(");
    let projection = if select_part == "*" || is_count {
        Vec::new()
    } else {
        select_part
            .split(',')
            .map(|c| {
                let first = c.split_whitespace().next().unwrap_or("");
                clean_ident(first)
            })
            .filter(|c| !c.is_empty() && c != "*")
            .collect()
    };

    let rest_start = coll_raw.len();
    let rest = after_from[rest_start..].trim();
    let rest_up = after_from_up[rest_start..].trim();

    let where_pos = find_keyword(rest_up, "WHERE", 0);
    let order_pos = find_keyword(rest_up, "ORDER BY", 0);
    let limit_pos = find_keyword(rest_up, "LIMIT", 0);
    let offset_pos = find_keyword(rest_up, "OFFSET", 0);

    let slice_until = |start: usize, candidates: &[Option<usize>]| -> &str {
        let end = candidates
            .iter()
            .filter_map(|&p| p)
            .filter(|&p| p > start)
            .min()
            .unwrap_or(rest.len());
        rest[start..end].trim()
    };

    let mut filters = Vec::new();
    if let Some(wp) = where_pos {
        let clause = slice_until(wp + 5, &[order_pos, limit_pos, offset_pos]);
        filters = parse_where_and_conditions(clause);
    }

    let mut sort = Vec::new();
    if let Some(op) = order_pos {
        let clause = slice_until(op + 8, &[limit_pos, offset_pos]);
        for part in clause.split(',') {
            let mut toks = part.split_whitespace();
            if let Some(field) = toks.next() {
                let asc = !toks
                    .next()
                    .is_some_and(|dir| dir.eq_ignore_ascii_case("DESC"));
                sort.push((clean_ident(field), asc));
            }
        }
    }

    let limit = limit_pos.and_then(|lp| {
        slice_until(lp + 5, &[offset_pos])
            .split_whitespace()
            .next()
            .and_then(|s| s.parse::<usize>().ok())
    });

    let offset = offset_pos.and_then(|op| {
        rest[op + 6..]
            .split_whitespace()
            .next()
            .and_then(|s| s.parse::<usize>().ok())
    });

    Ok(ParsedSqlSelect {
        schema,
        collection,
        projection,
        filters,
        sort,
        limit,
        offset,
        is_count,
    })
}

fn find_keyword(upper: &str, kw: &str, start: usize) -> Option<usize> {
    let bytes = upper.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let kw_len = kw.len();
    let mut i = start;
    while i + kw_len <= bytes.len() {
        let b = bytes[i];
        if b == b'\'' && !in_double {
            in_single = !in_single;
            i += 1;
            continue;
        }
        if b == b'"' && !in_single {
            in_double = !in_double;
            i += 1;
            continue;
        }
        if !in_single && !in_double && &upper[i..i + kw_len] == kw {
            let left_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric() && bytes[i - 1] != b'_';
            let right_ok = i + kw_len == bytes.len()
                || (!bytes[i + kw_len].is_ascii_alphanumeric() && bytes[i + kw_len] != b'_');
            if left_ok && right_ok {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn split_top_level_and(clause: &str) -> Vec<String> {
    let up = clause.to_uppercase();
    let mut parts = Vec::new();
    let mut last = 0;
    let mut pos = 0;
    while let Some(idx) = find_keyword(&up, "AND", pos) {
        parts.push(clause[last..idx].trim().to_string());
        last = idx + 3;
        pos = last;
    }
    let tail = clause[last..].trim();
    if !tail.is_empty() {
        parts.push(tail.to_string());
    }
    parts
}

fn parse_where_and_conditions(clause: &str) -> Vec<SqlCondition> {
    let mut out = Vec::new();
    for raw in split_top_level_and(clause) {
        let s = raw.trim().trim_start_matches('(').trim_end_matches(')').trim();
        let up = s.to_uppercase();

        if up.ends_with(" IS NOT NULL") {
            let f = clean_field(&s[..s.len() - 12]);
            out.push(SqlCondition {
                field: f,
                op: SqlOp::IsNotNull,
                value: Value::Null,
            });
            continue;
        }
        if up.ends_with(" IS NULL") {
            let f = clean_field(&s[..s.len() - 8]);
            out.push(SqlCondition {
                field: f,
                op: SqlOp::IsNull,
                value: Value::Null,
            });
            continue;
        }

        // Order matters: multi-char operators first!
        let ops: &[(&str, SqlOp)] = &[
            (" ILIKE ", SqlOp::Like),
            (" LIKE ", SqlOp::Like),
            (" IN ", SqlOp::In),
            (">=", SqlOp::Gte),
            ("<=", SqlOp::Lte),
            ("<>", SqlOp::Ne),
            ("!=", SqlOp::Ne),
            ("=", SqlOp::Eq),
            (">", SqlOp::Gt),
            ("<", SqlOp::Lt),
        ];

        for (sym, op) in ops {
            if let Some(pos) = up.find(sym) {
                let field = clean_field(&s[..pos]);
                let rhs = s[pos + sym.len()..].trim();
                let value = match op {
                    SqlOp::In => {
                        let inner = rhs.trim_start_matches('(').trim_end_matches(')');
                        Value::Array(inner.split(',').map(parse_sql_literal).collect())
                    }
                    _ => parse_sql_literal(rhs),
                };
                if !field.is_empty() {
                    out.push(SqlCondition {
                        field,
                        op: op.clone(),
                        value,
                    });
                }
                break;
            }
        }
    }
    out
}

fn clean_field(s: &str) -> String {
    let trimmed = s.trim();
    // Handle `CAST("field" AS TEXT)` emitted by visual filter bar
    let up = trimmed.to_uppercase();
    if up.starts_with("CAST(") {
        if let Some(as_pos) = up.find(" AS ") {
            return trimmed[5..as_pos]
                .trim()
                .trim_matches('"')
                .trim_matches('`')
                .to_string();
        }
    }
    trimmed
        .trim_matches('"')
        .trim_matches('`')
        .trim_matches('[')
        .trim_matches(']')
        .to_string()
}

pub fn parse_sql_literal(raw: &str) -> Value {
    let t = raw.trim();
    if t.eq_ignore_ascii_case("NULL") {
        Value::Null
    } else if t.eq_ignore_ascii_case("TRUE") {
        Value::Bool(true)
    } else if t.eq_ignore_ascii_case("FALSE") {
        Value::Bool(false)
    } else if (t.starts_with('\'') && t.ends_with('\'') && t.len() >= 2)
        || (t.starts_with('"') && t.ends_with('"') && t.len() >= 2)
    {
        Value::String(t[1..t.len() - 1].replace("''", "'"))
    } else if let Ok(i) = t.parse::<i64>() {
        Value::Number(i.into())
    } else if let Ok(f) = t.parse::<f64>() {
        serde_json::Number::from_f64(f)
            .map(Value::Number)
            .unwrap_or_else(|| Value::String(t.to_string()))
    } else {
        Value::String(t.to_string())
    }
}

/// Converts a SQL `LIKE` pattern (`%foo%`, `bar%`) to a regex pattern.
pub fn like_to_regex(pattern: &str) -> String {
    let mut out = String::new();
    let starts_wild = pattern.starts_with('%');
    let ends_wild = pattern.ends_with('%');
    if !starts_wild {
        out.push('^');
    }
    for ch in pattern.chars() {
        match ch {
            '%' => out.push_str(".*"),
            '_' => out.push('.'),
            '.' | '+' | '*' | '?' | '^' | '$' | '(' | ')' | '[' | ']' | '{' | '}' | '|' | '\\' => {
                out.push('\\');
                out.push(ch);
            }
            c => out.push(c),
        }
    }
    if !ends_wild {
        out.push('$');
    }
    out
}

/// Translates `ParsedSqlSelect` filters into a MongoDB / AWS DocumentDB JSON filter object.
pub fn to_mongo_filter(filters: &[SqlCondition]) -> Value {
    let mut map = Map::new();
    for c in filters {
        let expr = match c.op {
            SqlOp::Eq => c.value.clone(),
            SqlOp::Ne => serde_json::json!({ "$ne": c.value }),
            SqlOp::Gt => serde_json::json!({ "$gt": c.value }),
            SqlOp::Gte => serde_json::json!({ "$gte": c.value }),
            SqlOp::Lt => serde_json::json!({ "$lt": c.value }),
            SqlOp::Lte => serde_json::json!({ "$lte": c.value }),
            SqlOp::Like => {
                let rx = like_to_regex(c.value.as_str().unwrap_or(""));
                serde_json::json!({ "$regex": rx, "$options": "i" })
            }
            SqlOp::In => serde_json::json!({ "$in": c.value }),
            SqlOp::IsNull => Value::Null,
            SqlOp::IsNotNull => serde_json::json!({ "$ne": Value::Null }),
        };
        map.insert(c.field.clone(), expr);
    }
    Value::Object(map)
}

/// Translates `ParsedSqlSelect` into an Elasticsearch / OpenSearch `_search` JSON body.
pub fn to_elasticsearch_body(sel: &ParsedSqlSelect) -> Value {
    let mut must = Vec::new();
    let mut must_not = Vec::new();

    for c in &sel.filters {
        match c.op {
            SqlOp::Eq => must.push(serde_json::json!({ "match_phrase": { &c.field: c.value } })),
            SqlOp::Ne => must_not.push(serde_json::json!({ "match_phrase": { &c.field: c.value } })),
            SqlOp::Gt => must.push(serde_json::json!({ "range": { &c.field: { "gt": c.value } } })),
            SqlOp::Gte => must.push(serde_json::json!({ "range": { &c.field: { "gte": c.value } } })),
            SqlOp::Lt => must.push(serde_json::json!({ "range": { &c.field: { "lt": c.value } } })),
            SqlOp::Lte => must.push(serde_json::json!({ "range": { &c.field: { "lte": c.value } } })),
            SqlOp::Like => {
                let pat = c.value.as_str().unwrap_or("").replace('%', "*").replace('_', "?");
                must.push(serde_json::json!({
                    "wildcard": { &c.field: { "value": pat, "case_insensitive": true } }
                }));
            }
            SqlOp::In => must.push(serde_json::json!({ "terms": { &c.field: c.value } })),
            SqlOp::IsNotNull => must.push(serde_json::json!({ "exists": { "field": &c.field } })),
            SqlOp::IsNull => must_not.push(serde_json::json!({ "exists": { "field": &c.field } })),
        }
    }

    let query = if must.is_empty() && must_not.is_empty() {
        serde_json::json!({ "match_all": {} })
    } else {
        let mut b = Map::new();
        if !must.is_empty() {
            b.insert("must".into(), Value::Array(must));
        }
        if !must_not.is_empty() {
            b.insert("must_not".into(), Value::Array(must_not));
        }
        serde_json::json!({ "bool": b })
    };

    let mut body = Map::new();
    body.insert("query".into(), query);
    body.insert("size".into(), Value::Number((sel.limit.unwrap_or(200) as u64).into()));
    if let Some(off) = sel.offset {
        body.insert("from".into(), Value::Number((off as u64).into()));
    }
    if !sel.projection.is_empty() {
        body.insert(
            "_source".into(),
            Value::Array(sel.projection.iter().cloned().map(Value::String).collect()),
        );
    }
    if !sel.sort.is_empty() {
        let sorts: Vec<Value> = sel
            .sort
            .iter()
            .map(|(f, asc)| serde_json::json!({ f: if *asc { "asc" } else { "desc" } }))
            .collect();
        body.insert("sort".into(), Value::Array(sorts));
    }
    Value::Object(body)
}

/// Translates `ParsedSqlSelect` into a CouchDB Mango `_find` JSON body.
pub fn to_couchdb_mango(sel: &ParsedSqlSelect) -> Value {
    let mut selector = Map::new();
    for c in &sel.filters {
        let expr = match c.op {
            SqlOp::Eq => serde_json::json!({ "$eq": c.value }),
            SqlOp::Ne => serde_json::json!({ "$ne": c.value }),
            SqlOp::Gt => serde_json::json!({ "$gt": c.value }),
            SqlOp::Gte => serde_json::json!({ "$gte": c.value }),
            SqlOp::Lt => serde_json::json!({ "$lt": c.value }),
            SqlOp::Lte => serde_json::json!({ "$lte": c.value }),
            SqlOp::Like => {
                let rx = format!("(?i){}", like_to_regex(c.value.as_str().unwrap_or("")));
                serde_json::json!({ "$regex": rx })
            }
            SqlOp::In => serde_json::json!({ "$in": c.value }),
            SqlOp::IsNull => serde_json::json!({ "$eq": Value::Null }),
            SqlOp::IsNotNull => serde_json::json!({ "$ne": Value::Null }),
        };
        selector.insert(c.field.clone(), expr);
    }

    let mut body = Map::new();
    body.insert("selector".into(), Value::Object(selector));
    body.insert("limit".into(), Value::Number((sel.limit.unwrap_or(200) as u64).into()));
    if let Some(off) = sel.offset {
        body.insert("skip".into(), Value::Number((off as u64).into()));
    }
    if !sel.projection.is_empty() {
        body.insert(
            "fields".into(),
            Value::Array(sel.projection.iter().cloned().map(Value::String).collect()),
        );
    }
    Value::Object(body)
}

/// Evaluates `SqlCondition`s client-side on a JSON document (used by DynamoDB & fallback filters).
pub fn doc_matches_conditions(doc: &Value, filters: &[SqlCondition]) -> bool {
    for c in filters {
        let val = lookup_dot_path(doc, &c.field);
        let ok = match c.op {
            SqlOp::IsNull => val.is_none() || val == Some(&Value::Null),
            SqlOp::IsNotNull => val.is_some() && val != Some(&Value::Null),
            SqlOp::Eq => val.is_some_and(|v| json_eq(v, &c.value)),
            SqlOp::Ne => val.is_none_or(|v| !json_eq(v, &c.value)),
            SqlOp::Gt => val.is_some_and(|v| json_cmp(v, &c.value).is_some_and(|o| o.is_gt())),
            SqlOp::Gte => val.is_some_and(|v| json_cmp(v, &c.value).is_some_and(|o| o.is_ge())),
            SqlOp::Lt => val.is_some_and(|v| json_cmp(v, &c.value).is_some_and(|o| o.is_lt())),
            SqlOp::Lte => val.is_some_and(|v| json_cmp(v, &c.value).is_some_and(|o| o.is_le())),
            SqlOp::Like => val.is_some_and(|v| {
                let hay = json_scalar_string(v).to_lowercase();
                let needle = c
                    .value
                    .as_str()
                    .unwrap_or("")
                    .trim_matches('%')
                    .to_lowercase();
                hay.contains(&needle)
            }),
            SqlOp::In => {
                if let Value::Array(arr) = &c.value {
                    val.is_some_and(|v| arr.iter().any(|item| json_eq(v, item)))
                } else {
                    false
                }
            }
        };
        if !ok {
            return false;
        }
    }
    true
}

pub fn lookup_dot_path<'a>(doc: &'a Value, path: &str) -> Option<&'a Value> {
    let mut cur = doc;
    for part in path.split('.') {
        cur = cur.get(part)?;
    }
    Some(cur)
}

fn json_scalar_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn json_eq(a: &Value, b: &Value) -> bool {
    if a == b {
        return true;
    }
    if let (Some(fa), Some(fb)) = (a.as_f64(), b.as_f64()) {
        return (fa - fb).abs() < 1e-9;
    }
    json_scalar_string(a).eq_ignore_ascii_case(&json_scalar_string(b))
}

fn json_cmp(a: &Value, b: &Value) -> Option<std::cmp::Ordering> {
    if let (Some(fa), Some(fb)) = (a.as_f64(), b.as_f64()) {
        return fa.partial_cmp(&fb);
    }
    Some(json_scalar_string(a).cmp(&json_scalar_string(b)))
}

/// Converts a slice of JSON documents into a unified `QueryResult` (preserving `_id` first,
/// extracting nested objects/arrays cleanly as JSON strings so both Table Grid AND Document Tree work!).
pub fn documents_to_query_result(
    docs: &[Value],
    projection: &[String],
    elapsed_ms: u64,
    sql: String,
    source_schema: Option<String>,
    source_table: Option<String>,
    extra_note: Option<String>,
) -> QueryResult {
    let columns: Vec<String> = if !projection.is_empty() {
        projection.to_vec()
    } else {
        let mut set = BTreeSet::new();
        for d in docs {
            if let Value::Object(map) = d {
                for k in map.keys() {
                    set.insert(k.clone());
                }
            }
        }
        let mut cols = Vec::with_capacity(set.len());
        if set.remove("_id") {
            cols.push("_id".into());
        }
        if set.remove("id") {
            cols.push("id".into());
        }
        cols.extend(set);
        if cols.is_empty() && !docs.is_empty() {
            cols.push("document".into());
        }
        cols
    };

    let rows: Vec<Vec<CellValue>> = docs
        .iter()
        .map(|doc| {
            if columns.len() == 1 && columns[0] == "document" && !doc.is_object() {
                return vec![json_to_cell(doc)];
            }
            columns
                .iter()
                .map(|c| {
                    lookup_dot_path(doc, c)
                        .map(json_to_cell)
                        .unwrap_or(CellValue::Null)
                })
                .collect()
        })
        .collect();

    let message = match extra_note {
        Some(note) => format!("{} document(s) · {}", rows.len(), note),
        None => format!("{} document(s) returned", rows.len()),
    };

    QueryResult {
        columns,
        rows,
        elapsed_ms,
        message,
        sql,
        source_schema,
        source_table,
    }
}

pub fn json_to_cell(v: &Value) -> CellValue {
    match v {
        Value::Null => CellValue::Null,
        Value::Bool(b) => CellValue::Bool(*b),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                CellValue::Int(i)
            } else if let Some(f) = n.as_f64() {
                CellValue::Float(f)
            } else {
                CellValue::Text(n.to_string())
            }
        }
        Value::String(s) => CellValue::Text(s.clone()),
        Value::Array(_) | Value::Object(_) => CellValue::Text(v.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_sql_to_mongo_es_and_couchdb() {
        let sel = parse_sql_select(
            "SELECT customer.name, total, status FROM orders WHERE status = 'delivered' AND total >= 50 AND email LIKE '%acme%' ORDER BY total DESC LIMIT 25;",
        )
        .expect("parse sql select");

        assert_eq!(sel.collection, "orders");
        assert_eq!(sel.projection, vec!["customer.name", "total", "status"]);
        assert_eq!(sel.limit, Some(25));
        assert_eq!(sel.sort, vec![("total".into(), false)]);

        let mongo = to_mongo_filter(&sel.filters);
        assert_eq!(mongo["status"], "delivered");
        assert_eq!(mongo["total"]["$gte"], 50);
        assert_eq!(mongo["email"]["$options"], "i");

        let es = to_elasticsearch_body(&sel);
        assert_eq!(es["size"], 25);
        assert!(es["query"]["bool"]["must"].is_array());

        let couch = to_couchdb_mango(&sel);
        assert_eq!(couch["limit"], 25);
        assert_eq!(couch["selector"]["status"]["$eq"], "delivered");

        let qual = parse_sql_select("SELECT * FROM \"analytics_db\".\"events\" LIMIT 50;")
            .expect("qualified select");
        assert_eq!(qual.schema.as_deref(), Some("analytics_db"));
        assert_eq!(qual.collection, "events");
    }
}
