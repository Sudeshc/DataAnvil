// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

//! Visual Table & Index Designer — dialect-aware DDL generator for SQL & MongoDB.

use crate::db::transfer::qualify_table;
use crate::models::{
    DesignerColumn, DesignerFk, DesignerIndex, DesignerMode, EngineKind, ForeignKeyMeta, IndexMeta,
    TableDesignerDraft, TableMeta,
};

pub fn common_data_types(engine: EngineKind) -> &'static [&'static str] {
    if engine.is_postgres_wire() {
        &[
            "BIGSERIAL",
            "INTEGER",
            "BIGINT",
            "VARCHAR(255)",
            "TEXT",
            "BOOLEAN",
            "NUMERIC(12,2)",
            "DOUBLE PRECISION",
            "DATE",
            "TIMESTAMPTZ",
            "UUID",
            "JSONB",
        ]
    } else if engine.is_mysql_wire() {
        &[
            "BIGINT",
            "INT",
            "VARCHAR(255)",
            "TEXT",
            "TINYINT(1)",
            "DECIMAL(12,2)",
            "DOUBLE",
            "DATE",
            "DATETIME",
            "TIMESTAMP",
            "JSON",
        ]
    } else if engine.is_tds_wire() {
        &[
            "BIGINT",
            "INT",
            "NVARCHAR(255)",
            "NVARCHAR(MAX)",
            "BIT",
            "DECIMAL(12,2)",
            "FLOAT",
            "DATE",
            "DATETIME2",
            "UNIQUEIDENTIFIER",
        ]
    } else if engine == EngineKind::Oracle {
        &[
            "NUMBER(19)",
            "NUMBER(10)",
            "NUMBER(12,2)",
            "VARCHAR2(255)",
            "VARCHAR2(4000)",
            "CLOB",
            "BLOB",
            "DATE",
            "TIMESTAMP",
            "NUMBER(1)",
        ]
    } else {
        &["INTEGER", "TEXT", "REAL", "BLOB", "NUMERIC", "BOOLEAN"]
    }
}

pub fn draft_new_table(conn_id: String, engine: EngineKind, schema: String) -> TableDesignerDraft {
    if engine.is_mongo_wire() {
        return TableDesignerDraft {
            conn_id,
            engine,
            mode: DesignerMode::CreateMongoCollection,
            schema: String::new(),
            table_name: "new_collection".into(),
            columns: vec![DesignerColumn {
                original_name: None,
                name: "_id".into(),
                data_type: "ObjectId".into(),
                nullable: false,
                is_primary_key: true,
                is_unique: true,
                auto_increment: true,
                default_value: String::new(),
                drop_marked: false,
            }],
            indexes: vec![DesignerIndex {
                existing: false,
                name: "idx_created_at".into(),
                columns: "created_at".into(),
                is_unique: false,
                drop_marked: false,
            }],
            foreign_keys: Vec::new(),
        };
    }

    let id_type = if engine.is_postgres_wire() {
        "BIGSERIAL"
    } else if engine == EngineKind::Oracle {
        "NUMBER(19)"
    } else if engine == EngineKind::Sqlite {
        "INTEGER"
    } else {
        "BIGINT"
    };
    let name_type = if engine.is_tds_wire() {
        "NVARCHAR(255)"
    } else if engine == EngineKind::Oracle {
        "VARCHAR2(255)"
    } else if engine == EngineKind::Sqlite {
        "TEXT"
    } else {
        "VARCHAR(255)"
    };
    let ts_type = if engine.is_postgres_wire() {
        "TIMESTAMPTZ"
    } else if engine.is_tds_wire() {
        "DATETIME2"
    } else if engine == EngineKind::Sqlite {
        "TEXT"
    } else {
        "TIMESTAMP"
    };

    TableDesignerDraft {
        conn_id,
        engine,
        mode: DesignerMode::CreateTable,
        schema,
        table_name: "new_table".into(),
        columns: vec![
            DesignerColumn {
                original_name: None,
                name: "id".into(),
                data_type: id_type.into(),
                nullable: false,
                is_primary_key: true,
                is_unique: false,
                auto_increment: true,
                default_value: String::new(),
                drop_marked: false,
            },
            DesignerColumn {
                original_name: None,
                name: "name".into(),
                data_type: name_type.into(),
                nullable: false,
                is_primary_key: false,
                is_unique: false,
                auto_increment: false,
                default_value: String::new(),
                drop_marked: false,
            },
            DesignerColumn {
                original_name: None,
                name: "created_at".into(),
                data_type: ts_type.into(),
                nullable: false,
                is_primary_key: false,
                is_unique: false,
                auto_increment: false,
                default_value: "CURRENT_TIMESTAMP".into(),
                drop_marked: false,
            },
        ],
        indexes: Vec::new(),
        foreign_keys: Vec::new(),
    }
}

pub fn draft_alter_table(
    conn_id: String,
    engine: EngineKind,
    table: &TableMeta,
    indexes: &[IndexMeta],
    fks: &[ForeignKeyMeta],
) -> TableDesignerDraft {
    let columns = table
        .columns
        .iter()
        .map(|c| DesignerColumn {
            original_name: Some(c.name.clone()),
            name: c.name.clone(),
            data_type: c.data_type.clone(),
            nullable: c.nullable,
            is_primary_key: c.is_primary_key,
            is_unique: false,
            auto_increment: false,
            default_value: c.default_value.clone().unwrap_or_default(),
            drop_marked: false,
        })
        .collect();

    let d_indexes = indexes
        .iter()
        .filter(|ix| ix.table_name.eq_ignore_ascii_case(&table.name) && !ix.is_primary)
        .map(|ix| DesignerIndex {
            existing: true,
            name: ix.name.clone(),
            columns: ix.columns.join(", "),
            is_unique: ix.is_unique,
            drop_marked: false,
        })
        .collect();

    let d_fks = fks
        .iter()
        .filter(|fk| fk.from_table.eq_ignore_ascii_case(&table.name))
        .map(|fk| DesignerFk {
            existing: true,
            name: fk.name.clone(),
            column: fk.from_column.clone(),
            ref_table: fk.to_table.clone(),
            ref_column: fk.to_column.clone(),
            drop_marked: false,
        })
        .collect();

    TableDesignerDraft {
        conn_id,
        engine,
        mode: DesignerMode::AlterTable,
        schema: table.schema.clone(),
        table_name: table.name.clone(),
        columns,
        indexes: d_indexes,
        foreign_keys: d_fks,
    }
}

/// Generates executable DDL statements from a `TableDesignerDraft`.
/// For MongoDB, emits JSON command documents recognized by the worker (`__mongo_cmd__:...`).
pub fn build_designer_statements(draft: &TableDesignerDraft) -> Vec<String> {
    let engine = draft.engine;
    let tbl = draft.table_name.trim();
    if tbl.is_empty() {
        return Vec::new();
    }

    if engine.is_mongo_wire() {
        let mut stmts = Vec::new();
        if draft.mode == DesignerMode::CreateMongoCollection {
            stmts.push(format!(
                "db.createCollection(\"{}\")",
                tbl.replace('"', "")
            ));
        }
        for ix in &draft.indexes {
            if ix.drop_marked && ix.existing {
                stmts.push(format!(
                    "db.{}.dropIndex(\"{}\")",
                    tbl,
                    ix.name.replace('"', "")
                ));
            } else if !ix.existing && !ix.drop_marked && !ix.columns.trim().is_empty() {
                let keys: Vec<String> = ix
                    .columns
                    .split(',')
                    .map(|c| c.trim())
                    .filter(|c| !c.is_empty())
                    .map(|c| format!("\"{}\": 1", c.replace('"', "")))
                    .collect();
                if !keys.is_empty() {
                    let opts = if ix.is_unique {
                        format!(", {{ \"name\": \"{}\", \"unique\": true }}", ix.name.trim())
                    } else if !ix.name.trim().is_empty() {
                        format!(", {{ \"name\": \"{}\" }}", ix.name.trim())
                    } else {
                        String::new()
                    };
                    stmts.push(format!(
                        "db.{}.createIndex({{ {} }}{})",
                        tbl,
                        keys.join(", "),
                        opts
                    ));
                }
            }
        }
        return stmts;
    }

    let qual = qualify_table(engine, &draft.schema, tbl);
    let mut stmts = Vec::new();

    match draft.mode {
        DesignerMode::CreateTable => {
            let mut defs = Vec::new();
            let mut pk_cols = Vec::new();
            for col in draft
                .columns
                .iter()
                .filter(|c| !c.drop_marked && !c.name.trim().is_empty())
            {
                let mut line = format!("  {} {}", engine.quote_ident(col.name.trim()), col.data_type.trim());
                if col.auto_increment {
                    if engine.is_mysql_wire() {
                        line.push_str(" AUTO_INCREMENT");
                    } else if engine.is_tds_wire() {
                        line.push_str(" IDENTITY(1,1)");
                    } else if engine == EngineKind::Oracle {
                        line.push_str(" GENERATED BY DEFAULT AS IDENTITY");
                    }
                }
                // Oracle requires DEFAULT before NOT NULL
                if engine == EngineKind::Oracle && !col.default_value.trim().is_empty() {
                    line.push_str(&format!(" DEFAULT {}", col.default_value.trim()));
                }
                if !col.nullable && !(engine == EngineKind::Oracle && col.auto_increment) {
                    line.push_str(" NOT NULL");
                }
                if col.is_unique && !col.is_primary_key {
                    line.push_str(" UNIQUE");
                }
                if engine != EngineKind::Oracle && !col.default_value.trim().is_empty() {
                    line.push_str(&format!(" DEFAULT {}", col.default_value.trim()));
                }
                if col.is_primary_key {
                    pk_cols.push(engine.quote_ident(col.name.trim()));
                }
                defs.push(line);
            }
            if !pk_cols.is_empty() {
                defs.push(format!("  PRIMARY KEY ({})", pk_cols.join(", ")));
            }
            for fk in draft
                .foreign_keys
                .iter()
                .filter(|f| !f.drop_marked && !f.column.trim().is_empty() && !f.ref_table.trim().is_empty())
            {
                let cname = if fk.name.trim().is_empty() {
                    format!("fk_{}_{}", tbl, fk.column.trim())
                } else {
                    fk.name.trim().to_string()
                };
                defs.push(format!(
                    "  CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({})",
                    engine.quote_ident(&cname),
                    engine.quote_ident(fk.column.trim()),
                    engine.quote_ident(fk.ref_table.trim()),
                    engine.quote_ident(fk.ref_column.trim()),
                ));
            }
            stmts.push(format!("CREATE TABLE {} (\n{}\n);", qual, defs.join(",\n")));
        }
        DesignerMode::AlterTable => {
            for col in &draft.columns {
                if let Some(orig) = &col.original_name {
                    if col.drop_marked {
                        stmts.push(format!(
                            "ALTER TABLE {} DROP COLUMN {};",
                            qual,
                            engine.quote_ident(orig)
                        ));
                    } else if orig != col.name.trim() && !col.name.trim().is_empty() {
                        if engine.is_tds_wire() {
                            stmts.push(format!(
                                "EXEC sp_rename '{}.{}', '{}', 'COLUMN';",
                                tbl,
                                orig,
                                col.name.trim()
                            ));
                        } else {
                            stmts.push(format!(
                                "ALTER TABLE {} RENAME COLUMN {} TO {};",
                                qual,
                                engine.quote_ident(orig),
                                engine.quote_ident(col.name.trim())
                            ));
                        }
                    }
                } else if !col.drop_marked && !col.name.trim().is_empty() {
                    let mut def = format!(
                        "{} {}",
                        engine.quote_ident(col.name.trim()),
                        col.data_type.trim()
                    );
                    if !col.nullable {
                        def.push_str(" NOT NULL");
                    }
                    if !col.default_value.trim().is_empty() {
                        def.push_str(&format!(" DEFAULT {}", col.default_value.trim()));
                    }
                    if engine.is_tds_wire() || engine == EngineKind::Oracle {
                        stmts.push(format!("ALTER TABLE {} ADD {};", qual, def));
                    } else {
                        stmts.push(format!("ALTER TABLE {} ADD COLUMN {};", qual, def));
                    }
                }
            }

            for fk in &draft.foreign_keys {
                if fk.drop_marked && fk.existing && !fk.name.trim().is_empty() {
                    if engine.is_mysql_wire() {
                        stmts.push(format!(
                            "ALTER TABLE {} DROP FOREIGN KEY {};",
                            qual,
                            engine.quote_ident(fk.name.trim())
                        ));
                    } else if engine != EngineKind::Sqlite {
                        stmts.push(format!(
                            "ALTER TABLE {} DROP CONSTRAINT {};",
                            qual,
                            engine.quote_ident(fk.name.trim())
                        ));
                    }
                } else if !fk.existing
                    && !fk.drop_marked
                    && !fk.column.trim().is_empty()
                    && !fk.ref_table.trim().is_empty()
                    && engine != EngineKind::Sqlite
                {
                    let cname = if fk.name.trim().is_empty() {
                        format!("fk_{}_{}", tbl, fk.column.trim())
                    } else {
                        fk.name.trim().to_string()
                    };
                    stmts.push(format!(
                        "ALTER TABLE {} ADD CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({});",
                        qual,
                        engine.quote_ident(&cname),
                        engine.quote_ident(fk.column.trim()),
                        engine.quote_ident(fk.ref_table.trim()),
                        engine.quote_ident(fk.ref_column.trim()),
                    ));
                }
            }
        }
        DesignerMode::CreateMongoCollection => {}
    }

    // Indexes (both CreateTable and AlterTable)
    for ix in &draft.indexes {
        if ix.drop_marked && ix.existing && !ix.name.trim().is_empty() {
            if engine.is_mysql_wire() || engine.is_tds_wire() {
                stmts.push(format!(
                    "DROP INDEX {} ON {};",
                    engine.quote_ident(ix.name.trim()),
                    qual
                ));
            } else if engine == EngineKind::Oracle {
                stmts.push(format!(
                    "DROP INDEX {};",
                    engine.quote_ident(ix.name.trim())
                ));
            } else {
                stmts.push(format!(
                    "DROP INDEX IF EXISTS {};",
                    engine.quote_ident(ix.name.trim())
                ));
            }
        } else if !ix.existing && !ix.drop_marked && !ix.columns.trim().is_empty() {
            let cols: Vec<String> = ix
                .columns
                .split(',')
                .map(|c| c.trim())
                .filter(|c| !c.is_empty())
                .map(|c| engine.quote_ident(c))
                .collect();
            if !cols.is_empty() {
                let ix_name = if ix.name.trim().is_empty() {
                    format!("idx_{}_{}", tbl, ix.columns.replace(',', "_").replace(' ', ""))
                } else {
                    ix.name.trim().to_string()
                };
                let uniq = if ix.is_unique { "UNIQUE " } else { "" };
                stmts.push(format!(
                    "CREATE {}INDEX {} ON {} ({});",
                    uniq,
                    engine.quote_ident(&ix_name),
                    qual,
                    cols.join(", ")
                ));
            }
        }
    }

    stmts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_create_and_alter_ddl_with_indexes() {
        let mut draft = draft_new_table("c1".into(), EngineKind::Postgres, "public".into());
        draft.table_name = "invoices".into();
        draft.indexes.push(DesignerIndex {
            existing: false,
            name: "idx_invoices_name".into(),
            columns: "name".into(),
            is_unique: true,
            drop_marked: false,
        });
        let stmts = build_designer_statements(&draft);
        assert_eq!(stmts.len(), 2);
        assert!(stmts[0].contains("CREATE TABLE \"public\".\"invoices\""));
        assert!(stmts[1].contains("CREATE UNIQUE INDEX \"idx_invoices_name\""));

        let mg = draft_new_table("c2".into(), EngineKind::MongoDb, String::new());
        let mg_stmts = build_designer_statements(&mg);
        assert!(mg_stmts[0].contains("db.createCollection"));
        assert!(mg_stmts[1].contains("createIndex"));
    }
}
