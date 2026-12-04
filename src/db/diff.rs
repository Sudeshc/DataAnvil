// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

//! Schema & Data Diff engine + cross-dialect Migration SQL generator.

use crate::db::transfer::{
    build_create_index_sql, build_create_table_sql, format_cell_sql_literal, map_column_type,
    qualify_table,
};
use crate::models::{
    CellValue, ColumnDiffEntry, DataDiffReport, DataDiffRow, DataDiffStatus, DiffKind, EngineKind,
    FkDiffEntry, IndexDiffEntry, QueryResult, SchemaDiffReport, SchemaGraph, TableDiffEntry,
    TableMeta,
};
use std::collections::{BTreeMap, BTreeSet};

fn normalize_type(ty: &str) -> String {
    let t = ty.trim().to_lowercase();
    if t.contains("int") {
        "int".into()
    } else if t.contains("char") || t.contains("text") || t.contains("clob") {
        "text".into()
    } else if t.contains("bool") || t == "bit" {
        "bool".into()
    } else if t.contains("dec") || t.contains("num") || t.contains("money") {
        "numeric".into()
    } else if t.contains("float") || t.contains("double") || t.contains("real") {
        "float".into()
    } else if t.contains("timestamp") || t.contains("datetime") {
        "timestamp".into()
    } else if t.contains("date") {
        "date".into()
    } else if t.contains("json") {
        "json".into()
    } else if t.contains("uuid") || t.contains("uniqueidentifier") {
        "uuid".into()
    } else {
        t
    }
}

/// Compares `source` (desired) against `target` (current) and generates migration SQL
/// to bring `target` in sync with `source`.
pub fn compare_schemas(
    source_label: &str,
    source: &SchemaGraph,
    target_label: &str,
    target: &SchemaGraph,
    target_engine: EngineKind,
) -> SchemaDiffReport {
    let src_tables: BTreeMap<String, &TableMeta> = source
        .tables
        .iter()
        .filter(|t| !t.is_view)
        .map(|t| (t.name.to_lowercase(), t))
        .collect();
    let dst_tables: BTreeMap<String, &TableMeta> = target
        .tables
        .iter()
        .filter(|t| !t.is_view)
        .map(|t| (t.name.to_lowercase(), t))
        .collect();

    let all_names: BTreeSet<String> = src_tables
        .keys()
        .chain(dst_tables.keys())
        .cloned()
        .collect();

    let mut report = SchemaDiffReport {
        source_label: source_label.to_string(),
        target_label: target_label.to_string(),
        tables: Vec::new(),
        identical_tables: 0,
        migration_sql: String::new(),
    };

    let mut sql_lines = vec![
        format!("-- DataAnvil Schema Migration: {} -> {}", source_label, target_label),
        format!("-- Target Dialect: {}", target_engine.label()),
        String::new(),
    ];

    for key in all_names {
        match (src_tables.get(&key), dst_tables.get(&key)) {
            (Some(src_t), None) => {
                // Table only in source -> CREATE TABLE + indexes
                let col_diffs = src_t
                    .columns
                    .iter()
                    .map(|c| ColumnDiffEntry {
                        name: c.name.clone(),
                        kind: DiffKind::Added,
                        source_spec: format!(
                            "{}{}",
                            c.data_type,
                            if c.nullable { "" } else { " NOT NULL" }
                        ),
                        target_spec: "—".into(),
                    })
                    .collect();

                let create_sql = build_create_table_sql(
                    target_engine,
                    "",
                    &src_t.name,
                    &src_t.columns,
                );
                sql_lines.push(format!("-- Create missing table `{}`", src_t.name));
                sql_lines.push(format!("{};", create_sql));

                let mut idx_diffs = Vec::new();
                for ix in source
                    .indexes
                    .iter()
                    .filter(|i| i.table_name.eq_ignore_ascii_case(&src_t.name) && !i.is_primary)
                {
                    idx_diffs.push(IndexDiffEntry {
                        name: ix.name.clone(),
                        kind: DiffKind::Added,
                        detail: format!("({})", ix.columns.join(", ")),
                    });
                    if let Some(ix_sql) =
                        build_create_index_sql(target_engine, "", &src_t.name, ix)
                    {
                        sql_lines.push(format!("{};", ix_sql));
                    }
                }
                sql_lines.push(String::new());

                report.tables.push(TableDiffEntry {
                    table_name: src_t.name.clone(),
                    kind: DiffKind::Added,
                    column_diffs: col_diffs,
                    index_diffs: idx_diffs,
                    fk_diffs: Vec::new(),
                });
            }
            (None, Some(dst_t)) => {
                // Table only in target -> commented DROP TABLE for safety
                let qual = qualify_table(target_engine, &dst_t.schema, &dst_t.name);
                sql_lines.push(format!(
                    "-- Extra table in target (uncomment to drop): DROP TABLE {};",
                    qual
                ));
                report.tables.push(TableDiffEntry {
                    table_name: dst_t.name.clone(),
                    kind: DiffKind::Removed,
                    column_diffs: Vec::new(),
                    index_diffs: Vec::new(),
                    fk_diffs: Vec::new(),
                });
            }
            (Some(src_t), Some(dst_t)) => {
                let mut col_diffs = Vec::new();
                let mut idx_diffs = Vec::new();
                let mut fk_diffs = Vec::new();
                let qual = qualify_table(target_engine, &dst_t.schema, &dst_t.name);

                let dst_cols: BTreeMap<String, _> = dst_t
                    .columns
                    .iter()
                    .map(|c| (c.name.to_lowercase(), c))
                    .collect();
                let src_cols: BTreeMap<String, _> = src_t
                    .columns
                    .iter()
                    .map(|c| (c.name.to_lowercase(), c))
                    .collect();

                for sc in &src_t.columns {
                    let ckey = sc.name.to_lowercase();
                    let src_spec = format!(
                        "{}{}{}",
                        sc.data_type,
                        if sc.nullable { "" } else { " NOT NULL" },
                        if sc.is_primary_key { " PK" } else { "" }
                    );
                    match dst_cols.get(&ckey) {
                        None => {
                            let mapped = map_column_type(&sc.data_type, target_engine);
                            let null_sql = if sc.nullable { "" } else { " NOT NULL" };
                            let col_q = target_engine.quote_ident(&sc.name);
                            let add_stmt = if target_engine.is_tds_wire() {
                                format!("ALTER TABLE {} ADD {} {}{};", qual, col_q, mapped, null_sql)
                            } else {
                                format!(
                                    "ALTER TABLE {} ADD COLUMN {} {}{};",
                                    qual, col_q, mapped, null_sql
                                )
                            };
                            sql_lines.push(add_stmt);
                            col_diffs.push(ColumnDiffEntry {
                                name: sc.name.clone(),
                                kind: DiffKind::Added,
                                source_spec: src_spec,
                                target_spec: "missing".into(),
                            });
                        }
                        Some(dc) => {
                            let dst_spec = format!(
                                "{}{}{}",
                                dc.data_type,
                                if dc.nullable { "" } else { " NOT NULL" },
                                if dc.is_primary_key { " PK" } else { "" }
                            );
                            let same_type =
                                normalize_type(&sc.data_type) == normalize_type(&dc.data_type);
                            if !same_type || sc.nullable != dc.nullable {
                                let mapped = map_column_type(&sc.data_type, target_engine);
                                let col_q = target_engine.quote_ident(&sc.name);
                                let alter_stmt = if target_engine.is_postgres_wire() {
                                    format!(
                                        "ALTER TABLE {} ALTER COLUMN {} TYPE {};",
                                        qual, col_q, mapped
                                    )
                                } else if target_engine.is_mysql_wire() {
                                    format!(
                                        "ALTER TABLE {} MODIFY COLUMN {} {}{};",
                                        qual,
                                        col_q,
                                        mapped,
                                        if sc.nullable { " NULL" } else { " NOT NULL" }
                                    )
                                } else if target_engine.is_tds_wire() {
                                    format!(
                                        "ALTER TABLE {} ALTER COLUMN {} {}{};",
                                        qual,
                                        col_q,
                                        mapped,
                                        if sc.nullable { " NULL" } else { " NOT NULL" }
                                    )
                                } else {
                                    format!(
                                        "-- SQLite requires table rebuild to alter column {}.{} -> {}",
                                        dst_t.name, sc.name, mapped
                                    )
                                };
                                sql_lines.push(alter_stmt);
                                col_diffs.push(ColumnDiffEntry {
                                    name: sc.name.clone(),
                                    kind: DiffKind::Modified,
                                    source_spec: src_spec,
                                    target_spec: dst_spec,
                                });
                            }
                        }
                    }
                }

                for dc in &dst_t.columns {
                    if !src_cols.contains_key(&dc.name.to_lowercase()) {
                        let col_q = target_engine.quote_ident(&dc.name);
                        sql_lines.push(format!(
                            "-- Extra column in target: ALTER TABLE {} DROP COLUMN {};",
                            qual, col_q
                        ));
                        col_diffs.push(ColumnDiffEntry {
                            name: dc.name.clone(),
                            kind: DiffKind::Removed,
                            source_spec: "missing".into(),
                            target_spec: dc.data_type.clone(),
                        });
                    }
                }

                // Compare non-primary indexes by column signature
                let dst_idx_sigs: BTreeSet<String> = target
                    .indexes
                    .iter()
                    .filter(|i| i.table_name.eq_ignore_ascii_case(&dst_t.name) && !i.is_primary)
                    .map(|i| i.columns.join(",").to_lowercase())
                    .collect();
                let src_idx_sigs: BTreeSet<String> = source
                    .indexes
                    .iter()
                    .filter(|i| i.table_name.eq_ignore_ascii_case(&src_t.name) && !i.is_primary)
                    .map(|i| i.columns.join(",").to_lowercase())
                    .collect();

                for ix in source
                    .indexes
                    .iter()
                    .filter(|i| i.table_name.eq_ignore_ascii_case(&src_t.name) && !i.is_primary)
                {
                    let sig = ix.columns.join(",").to_lowercase();
                    if !dst_idx_sigs.contains(&sig) {
                        idx_diffs.push(IndexDiffEntry {
                            name: ix.name.clone(),
                            kind: DiffKind::Added,
                            detail: format!("({})", ix.columns.join(", ")),
                        });
                        if let Some(ix_sql) =
                            build_create_index_sql(target_engine, &dst_t.schema, &dst_t.name, ix)
                        {
                            sql_lines.push(format!("{};", ix_sql));
                        }
                    }
                }
                for ix in target
                    .indexes
                    .iter()
                    .filter(|i| i.table_name.eq_ignore_ascii_case(&dst_t.name) && !i.is_primary)
                {
                    let sig = ix.columns.join(",").to_lowercase();
                    if !src_idx_sigs.contains(&sig) {
                        idx_diffs.push(IndexDiffEntry {
                            name: ix.name.clone(),
                            kind: DiffKind::Removed,
                            detail: format!("({})", ix.columns.join(", ")),
                        });
                        sql_lines.push(format!(
                            "-- Extra index in target: DROP INDEX {};",
                            target_engine.quote_ident(&ix.name)
                        ));
                    }
                }

                // Compare foreign keys
                let dst_fk_sigs: BTreeSet<String> = target
                    .foreign_keys
                    .iter()
                    .filter(|f| f.from_table.eq_ignore_ascii_case(&dst_t.name))
                    .map(|f| {
                        format!(
                            "{}->{}.{}",
                            f.from_column.to_lowercase(),
                            f.to_table.to_lowercase(),
                            f.to_column.to_lowercase()
                        )
                    })
                    .collect();
                for fk in source
                    .foreign_keys
                    .iter()
                    .filter(|f| f.from_table.eq_ignore_ascii_case(&src_t.name))
                {
                    let sig = format!(
                        "{}->{}.{}",
                        fk.from_column.to_lowercase(),
                        fk.to_table.to_lowercase(),
                        fk.to_column.to_lowercase()
                    );
                    if !dst_fk_sigs.contains(&sig) {
                        fk_diffs.push(FkDiffEntry {
                            name: fk.name.clone(),
                            kind: DiffKind::Added,
                            detail: format!(
                                "{} -> {}.{}",
                                fk.from_column, fk.to_table, fk.to_column
                            ),
                        });
                        if target_engine != EngineKind::Sqlite {
                            sql_lines.push(format!(
                                "ALTER TABLE {} ADD CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({});",
                                qual,
                                target_engine.quote_ident(&fk.name),
                                target_engine.quote_ident(&fk.from_column),
                                target_engine.quote_ident(&fk.to_table),
                                target_engine.quote_ident(&fk.to_column),
                            ));
                        }
                    }
                }

                if col_diffs.is_empty() && idx_diffs.is_empty() && fk_diffs.is_empty() {
                    report.identical_tables += 1;
                } else {
                    sql_lines.push(String::new());
                    report.tables.push(TableDiffEntry {
                        table_name: src_t.name.clone(),
                        kind: DiffKind::Modified,
                        column_diffs: col_diffs,
                        index_diffs: idx_diffs,
                        fk_diffs,
                    });
                }
            }
            (None, None) => {}
        }
    }

    report.migration_sql = sql_lines.join("\n").trim().to_string();
    report
}

/// Compares two live table result sets by primary key (or first common column)
/// and produces a detailed row-level diff plus sync `INSERT` / `UPDATE` / `DELETE` SQL.
pub fn compare_table_data(
    table_name: &str,
    target_schema: &str,
    target_engine: EngineKind,
    key_col_hint: Option<&str>,
    source_res: &QueryResult,
    target_res: &QueryResult,
    elapsed_ms: u64,
) -> DataDiffReport {
    // Align common columns (preserve source order)
    let mut common_cols: Vec<(String, usize, usize)> = Vec::new();
    for (si, scol) in source_res.columns.iter().enumerate() {
        if let Some(ti) = target_res
            .columns
            .iter()
            .position(|tc| tc.eq_ignore_ascii_case(scol))
        {
            common_cols.push((scol.clone(), si, ti));
        }
    }
    if common_cols.is_empty() {
        return DataDiffReport {
            table_name: table_name.to_string(),
            elapsed_ms,
            sync_sql: "-- No matching columns found between source and target tables.".into(),
            ..Default::default()
        };
    }

    let key_idx = key_col_hint
        .and_then(|hint| {
            common_cols
                .iter()
                .position(|(c, _, _)| c.eq_ignore_ascii_case(hint))
        })
        .unwrap_or(0);
    let key_col_name = common_cols[key_idx].0.clone();

    let mut src_map: BTreeMap<String, Vec<CellValue>> = BTreeMap::new();
    for row in &source_res.rows {
        let vals: Vec<CellValue> = common_cols
            .iter()
            .map(|(_, si, _)| row.get(*si).cloned().unwrap_or(CellValue::Null))
            .collect();
        let key = vals
            .get(key_idx)
            .map(|v| v.display_text())
            .unwrap_or_default();
        src_map.insert(key, vals);
    }

    let mut dst_map: BTreeMap<String, Vec<CellValue>> = BTreeMap::new();
    for row in &target_res.rows {
        let vals: Vec<CellValue> = common_cols
            .iter()
            .map(|(_, _, ti)| row.get(*ti).cloned().unwrap_or(CellValue::Null))
            .collect();
        let key = vals
            .get(key_idx)
            .map(|v| v.display_text())
            .unwrap_or_default();
        dst_map.insert(key, vals);
    }

    let all_keys: BTreeSet<String> = src_map.keys().chain(dst_map.keys()).cloned().collect();
    let qual = qualify_table(target_engine, target_schema, table_name);
    let col_names: Vec<String> = common_cols.iter().map(|(n, _, _)| n.clone()).collect();
    let quoted_cols: String = col_names
        .iter()
        .map(|c| target_engine.quote_ident(c))
        .collect::<Vec<_>>()
        .join(", ");
    let key_q = target_engine.quote_ident(&key_col_name);

    let mut rows_out = Vec::new();
    let mut identical = 0usize;
    let mut only_src = 0usize;
    let mut only_dst = 0usize;
    let mut modified = 0usize;
    let mut sync_lines = vec![
        format!("-- DataAnvil Data Sync SQL for `{}` (key: `{}`)", table_name, key_col_name),
        String::new(),
    ];

    for k in all_keys {
        match (src_map.get(&k), dst_map.get(&k)) {
            (Some(sv), None) => {
                only_src += 1;
                let lit_vals = sv
                    .iter()
                    .map(|c| format_cell_sql_literal(c, target_engine))
                    .collect::<Vec<_>>()
                    .join(", ");
                sync_lines.push(format!(
                    "INSERT INTO {} ({}) VALUES ({});",
                    qual, quoted_cols, lit_vals
                ));
                rows_out.push(DataDiffRow {
                    key_display: k,
                    status: DataDiffStatus::OnlyInSource,
                    source_values: sv.iter().map(|c| c.display_text()).collect(),
                    target_values: vec!["—".into(); col_names.len()],
                    changed_cols: (0..col_names.len()).collect(),
                });
            }
            (None, Some(dv)) => {
                only_dst += 1;
                let key_lit = format_cell_sql_literal(&dv[key_idx], target_engine);
                sync_lines.push(format!(
                    "-- Extra row in target (uncomment to delete): DELETE FROM {} WHERE {} = {};",
                    qual, key_q, key_lit
                ));
                rows_out.push(DataDiffRow {
                    key_display: k,
                    status: DataDiffStatus::OnlyInTarget,
                    source_values: vec!["—".into(); col_names.len()],
                    target_values: dv.iter().map(|c| c.display_text()).collect(),
                    changed_cols: (0..col_names.len()).collect(),
                });
            }
            (Some(sv), Some(dv)) => {
                let mut changed = Vec::new();
                let mut sets = Vec::new();
                for i in 0..col_names.len() {
                    if sv[i].display_text() != dv[i].display_text() {
                        changed.push(i);
                        sets.push(format!(
                            "{} = {}",
                            target_engine.quote_ident(&col_names[i]),
                            format_cell_sql_literal(&sv[i], target_engine)
                        ));
                    }
                }
                if changed.is_empty() {
                    identical += 1;
                } else {
                    modified += 1;
                    let key_lit = format_cell_sql_literal(&sv[key_idx], target_engine);
                    sync_lines.push(format!(
                        "UPDATE {} SET {} WHERE {} = {};",
                        qual,
                        sets.join(", "),
                        key_q,
                        key_lit
                    ));
                    rows_out.push(DataDiffRow {
                        key_display: k,
                        status: DataDiffStatus::Modified,
                        source_values: sv.iter().map(|c| c.display_text()).collect(),
                        target_values: dv.iter().map(|c| c.display_text()).collect(),
                        changed_cols: changed,
                    });
                }
            }
            (None, None) => {}
        }
    }

    DataDiffReport {
        table_name: table_name.to_string(),
        key_column: key_col_name,
        columns: col_names,
        rows: rows_out,
        identical_count: identical,
        only_in_source: only_src,
        only_in_target: only_dst,
        modified_count: modified,
        sync_sql: sync_lines.join("\n").trim().to_string(),
        elapsed_ms,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{ColumnMeta, IndexMeta};

    #[test]
    fn compares_schemas_and_generates_migration_sql() {
        let src = SchemaGraph {
            tables: vec![
                TableMeta {
                    schema: "public".into(),
                    name: "users".into(),
                    is_view: false,
                    row_count_estimate: Some(10),
                    size_bytes: None,
                    columns: vec![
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
                            data_type: "VARCHAR(255)".into(),
                            nullable: false,
                            is_primary_key: false,
                            is_foreign_key: false,
                            default_value: None,
                        },
                    ],
                    ddl: None,
                },
                TableMeta {
                    schema: "public".into(),
                    name: "audit_logs".into(),
                    is_view: false,
                    row_count_estimate: Some(0),
                    size_bytes: None,
                    columns: vec![ColumnMeta {
                        name: "id".into(),
                        data_type: "BIGINT".into(),
                        nullable: false,
                        is_primary_key: true,
                        is_foreign_key: false,
                        default_value: None,
                    }],
                    ddl: None,
                },
            ],
            indexes: vec![IndexMeta {
                name: "idx_users_email".into(),
                table_schema: "public".into(),
                table_name: "users".into(),
                columns: vec!["email".into()],
                is_primary: false,
                is_unique: true,
                method: "btree".into(),
                definition: String::new(),
            }],
            ..Default::default()
        };

        let dst = SchemaGraph {
            tables: vec![TableMeta {
                schema: "public".into(),
                name: "users".into(),
                is_view: false,
                row_count_estimate: Some(5),
                size_bytes: None,
                columns: vec![ColumnMeta {
                    name: "id".into(),
                    data_type: "INTEGER".into(),
                    nullable: false,
                    is_primary_key: true,
                    is_foreign_key: false,
                    default_value: None,
                }],
                ddl: None,
            }],
            ..Default::default()
        };

        let report = compare_schemas("Dev PG", &src, "Prod PG", &dst, EngineKind::Postgres);
        assert_eq!(report.tables.len(), 2);
        assert!(report.migration_sql.contains("CREATE TABLE"));
        assert!(report.migration_sql.contains("audit_logs"));
        assert!(report.migration_sql.contains("ADD COLUMN \"email\""));
        assert!(report.migration_sql.contains("CREATE UNIQUE INDEX"));
    }

    #[test]
    fn compares_table_data_and_generates_sync_sql() {
        let src = QueryResult {
            columns: vec!["id".into(), "name".into()],
            rows: vec![
                vec![CellValue::Int(1), CellValue::Text("Alice Updated".into())],
                vec![CellValue::Int(2), CellValue::Text("Bob".into())],
            ],
            elapsed_ms: 1,
            message: String::new(),
            source_schema: None,
            source_table: None,
            sql: String::new(),
        };
        let dst = QueryResult {
            columns: vec!["id".into(), "name".into()],
            rows: vec![
                vec![CellValue::Int(1), CellValue::Text("Alice".into())],
                vec![CellValue::Int(3), CellValue::Text("Charlie".into())],
            ],
            elapsed_ms: 1,
            message: String::new(),
            source_schema: None,
            source_table: None,
            sql: String::new(),
        };

        let diff = compare_table_data("users", "", EngineKind::Postgres, Some("id"), &src, &dst, 4);
        assert_eq!(diff.modified_count, 1);
        assert_eq!(diff.only_in_source, 1);
        assert_eq!(diff.only_in_target, 1);
        assert!(diff.sync_sql.contains("UPDATE \"users\" SET \"name\" = 'Alice Updated' WHERE \"id\" = 1;"));
        assert!(diff.sync_sql.contains("INSERT INTO \"users\""));
    }
}
