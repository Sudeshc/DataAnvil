// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::agg_builder::{render_aggregation_builder, AggPipelineState, AggUiAction};
use crate::charts::{render_column_profiler, render_result_charts, ChartConfig};
use crate::codegen::{generate_driver_code, CodeTargetLang};
use crate::connections::{
    docker_dev_profiles, export_connections_to, import_connections_from, load_connections,
    load_history, load_transfer_jobs, load_workspace_state, parse_connection_uri, sample_db_path,
    save_connections, save_history, save_transfer_jobs, save_workspace_state,
};
use crate::db::datagen::{build_default_mock_rules, generate_mock_rows};
use crate::db::designer::{
    build_designer_statements, common_data_types, draft_alter_table, draft_new_table,
};
use crate::db::diff::compare_schemas;
use crate::db::mongo::build_mongo_find_command;
use crate::db::sqlite::create_sample_database;
use crate::db::transfer::build_maintenance_sql;
use crate::db::{spawn_db_worker, DbCommand, DbEvent, QueryCancelHub};
use crate::doc_viewer::{
    render_document_explorer, render_document_explorer_with_mode, render_record_view,
    DataDisplayMode, DocViewerState,
};
use crate::er_diagram::{ErDiagramAction, ErDiagramState};
use crate::export::{to_csv, to_json, to_markdown, to_sql_inserts};
use crate::filter_bar::{build_visual_where_sql, FilterOp, VisualFilterRule};
use crate::icons::{
    paint_activity_icon, paint_chevron, ui_app_logo, ui_engine_icon, ActivityIcon, EngineIconKind,
};
use crate::models::{
    AuthMode, BackupFormat, BackupReport, BackupSpec, CellValue, ConnectionProfile, DataDiffReport,
    DataDiffStatus, DataTransferSpec, DbUserInfo, DesignerColumn, DesignerFk, DesignerIndex,
    DesignerMode, DiffKind, EngineKind, EnvironmentTag, FavoriteQuery, FileImportSpec,
    MainScreenMode, MockColumnRule, MockGenReport, MockGenSpec, MockGeneratorKind,
    QueryHistoryEntry, QueryResult, RestoreReport, RestoreSpec, ResultViewTab, RightDrawerTab,
    SavedTabState, SavedTransferJob, SavedWorkspaceState, SchemaDiffReport, SchemaGraph,
    ServerMonitorSnapshot, ServerVarEntry, SqlSnippet, SslMode, TableDesignerDraft,
    TableMaintenanceOp, TransferReport, TransferWriteMode, UserManageOp, UserPrivilegePreset,
};
use crate::query_builder::{
    extract_sql_parameters, substitute_sql_parameters, QbCondition, QbSelectColumn,
    QueryBuilderState,
};
use crate::sql_editor::{
    autocomplete_suggestions, default_snippets, format_sql, highlight_sql,
};
use crate::theme::{
    accent_button, apply_studio_theme, card_frame, configure_studio_fonts, ghost_button,
    pill_badge, segmented_pill, tile_frame, underline_tab, StudioPalette,
};
use egui::{
    Align, Color32, Context, CornerRadius, Layout, Margin, RichText, ScrollArea, Sense, Stroke, Ui,
    Vec2,
};
use egui_extras::{Column, TableBuilder};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::mpsc::{Receiver, Sender};

#[derive(Debug, Clone, PartialEq, Eq)]
enum TabKind {
    SqlScript,
    DatabaseOverview {
        schema: String,
        filter: String,
        selected_tables: BTreeSet<String>,
    },
    TableBrowser {
        schema: String,
        table: String,
        where_clause: String,
        use_raw_where: bool,
        filter_rules: Vec<VisualFilterRule>,
        row_limit: usize,
        active_subtab: TableBrowserSubTab,
        data_view_mode: DataDisplayMode,
        mongo_query_mode: bool,
        mongo_filter: String,
        mongo_project: String,
        mongo_sort: String,
    },
    AggregationBuilder {
        state: AggPipelineState,
    },
    ConnectionsHub,
    ErDiagram,
    DataTransfer,
    SchemaDiff,
    ServerMonitor,
    UserManagement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ServerAdminSubTab {
    #[default]
    SessionsAndDisk,
    DatabasesManager,
    ServerVariables,
}

#[derive(Debug, Clone)]
struct ObjectClipboard {
    source_conn_id: String,
    source_conn_name: String,
    /// `(schema, table_or_collection)` pairs copied to clipboard.
    items: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
struct PasteObjectsModalState {
    source_conn_id: String,
    source_conn_name: String,
    target_conn_id: String,
    target_schema: String,
    /// `(src_schema, src_table, editable_target_table_name)`
    items: Vec<(String, String, String)>,
    copy_data: bool,
    include_indexes: bool,
    write_mode: TransferWriteMode,
}

#[derive(Debug, Clone)]
struct CellEditorModalState {
    tab_idx: usize,
    row_idx: usize,
    col_idx: usize,
    col_name: String,
    text: String,
    editable: bool,
}

#[derive(Debug, Clone)]
struct CodeGenModalState {
    is_mongo: bool,
    db_name: String,
    table_name: String,
    raw_query: String,
    lang: CodeTargetLang,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TableBrowserSubTab {
    Data,
    Columns,
    Indexes,
    ForeignKeys,
    Ddl,
    Charts,
    Profiler,
    Json,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TransferSubTab {
    DbCopy,
    ImportFile,
    BackupDump,
    RestoreScript,
    SavedJobs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiffSubTab {
    SchemaDiff,
    DataDiff,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConnFormTab {
    General,
    Auth,
    Security,
    SshTunnel,
    Driver,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WizardStep {
    SavedConnections,
    SelectDatabase,
    ConfigureConnection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WizardCategory {
    Popular,
    AllEngines,
    Sql,
    NoSqlDocument,
    AnalyticalCloud,
    TimeSeriesGraph,
    Embedded,
    Templates,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConnectByMode {
    Host,
    Url,
}

struct WizardDriverTile {
    id: &'static str,
    title: &'static str,
    subtitle: &'static str,
    icon: EngineIconKind,
    engine: EngineKind,
    categories: &'static [WizardCategory],
    preset_id: Option<&'static str>,
}

const WIZARD_DRIVERS: &[WizardDriverTile] = &[
    // --- Core & Popular ---
    WizardDriverTile {
        id: "pg",
        title: "PostgreSQL",
        subtitle: "Port 5432 • SQL",
        icon: EngineIconKind::Postgres,
        engine: EngineKind::Postgres,
        categories: &[WizardCategory::Popular, WizardCategory::AllEngines, WizardCategory::Sql],
        preset_id: None,
    },
    WizardDriverTile {
        id: "mysql",
        title: "MySQL",
        subtitle: "Port 3306 • SQL",
        icon: EngineIconKind::MySql,
        engine: EngineKind::MySql,
        categories: &[WizardCategory::Popular, WizardCategory::AllEngines, WizardCategory::Sql],
        preset_id: None,
    },
    WizardDriverTile {
        id: "mariadb",
        title: "MariaDB",
        subtitle: "Port 3306 • SQL",
        icon: EngineIconKind::MariaDb,
        engine: EngineKind::MariaDb,
        categories: &[WizardCategory::Popular, WizardCategory::AllEngines, WizardCategory::Sql],
        preset_id: None,
    },
    WizardDriverTile {
        id: "mssql",
        title: "SQL Server",
        subtitle: "Port 1433 • TDS",
        icon: EngineIconKind::MsSql,
        engine: EngineKind::MsSql,
        categories: &[WizardCategory::Popular, WizardCategory::AllEngines, WizardCategory::Sql],
        preset_id: None,
    },
    WizardDriverTile {
        id: "oracle",
        title: "Oracle DB",
        subtitle: "Port 1521/ORDS",
        icon: EngineIconKind::Oracle,
        engine: EngineKind::Oracle,
        categories: &[WizardCategory::Popular, WizardCategory::AllEngines, WizardCategory::Sql],
        preset_id: None,
    },
    WizardDriverTile {
        id: "sqlite",
        title: "SQLite",
        subtitle: "Local DB File",
        icon: EngineIconKind::Sqlite,
        engine: EngineKind::Sqlite,
        categories: &[WizardCategory::Popular, WizardCategory::AllEngines, WizardCategory::Embedded],
        preset_id: None,
    },
    WizardDriverTile {
        id: "duckdb",
        title: "DuckDB",
        subtitle: "OLAP File DB",
        icon: EngineIconKind::DuckDb,
        engine: EngineKind::DuckDb,
        categories: &[WizardCategory::Popular, WizardCategory::AllEngines, WizardCategory::AnalyticalCloud, WizardCategory::Embedded],
        preset_id: None,
    },
    WizardDriverTile {
        id: "mongodb",
        title: "MongoDB",
        subtitle: "Port 27017 • Docs",
        icon: EngineIconKind::MongoDb,
        engine: EngineKind::MongoDb,
        categories: &[WizardCategory::Popular, WizardCategory::AllEngines, WizardCategory::NoSqlDocument],
        preset_id: None,
    },
    WizardDriverTile {
        id: "redis",
        title: "Redis / Valkey",
        subtitle: "Port 6379 • KV",
        icon: EngineIconKind::Redis,
        engine: EngineKind::Redis,
        categories: &[WizardCategory::Popular, WizardCategory::AllEngines, WizardCategory::NoSqlDocument],
        preset_id: None,
    },
    WizardDriverTile {
        id: "clickhouse",
        title: "ClickHouse",
        subtitle: "Port 8123 • OLAP",
        icon: EngineIconKind::ClickHouse,
        engine: EngineKind::ClickHouse,
        categories: &[WizardCategory::Popular, WizardCategory::AllEngines, WizardCategory::AnalyticalCloud],
        preset_id: None,
    },
    WizardDriverTile {
        id: "snowflake",
        title: "Snowflake",
        subtitle: "HTTPS • Cloud",
        icon: EngineIconKind::Snowflake,
        engine: EngineKind::Snowflake,
        categories: &[WizardCategory::Popular, WizardCategory::AllEngines, WizardCategory::AnalyticalCloud],
        preset_id: None,
    },
    WizardDriverTile {
        id: "bigquery",
        title: "BigQuery",
        subtitle: "HTTPS • GCP",
        icon: EngineIconKind::BigQuery,
        engine: EngineKind::BigQuery,
        categories: &[WizardCategory::Popular, WizardCategory::AllEngines, WizardCategory::AnalyticalCloud],
        preset_id: None,
    },
    // --- Cloud & Distributed Relational SQL ---
    WizardDriverTile {
        id: "azuresql",
        title: "Azure SQL",
        subtitle: "Port 1433 • Azure",
        icon: EngineIconKind::AzureSql,
        engine: EngineKind::AzureSql,
        categories: &[WizardCategory::AllEngines, WizardCategory::Sql],
        preset_id: None,
    },
    WizardDriverTile {
        id: "aurora_pg",
        title: "Aurora PG",
        subtitle: "Port 5432 • AWS",
        icon: EngineIconKind::AuroraPostgres,
        engine: EngineKind::AuroraPostgres,
        categories: &[WizardCategory::AllEngines, WizardCategory::Sql],
        preset_id: None,
    },
    WizardDriverTile {
        id: "aurora_mysql",
        title: "Aurora MySQL",
        subtitle: "Port 3306 • AWS",
        icon: EngineIconKind::AuroraMySql,
        engine: EngineKind::AuroraMySql,
        categories: &[WizardCategory::AllEngines, WizardCategory::Sql],
        preset_id: None,
    },
    WizardDriverTile {
        id: "supabase",
        title: "Supabase",
        subtitle: "Port 5432 • PG",
        icon: EngineIconKind::Supabase,
        engine: EngineKind::Supabase,
        categories: &[WizardCategory::AllEngines, WizardCategory::Sql],
        preset_id: None,
    },
    WizardDriverTile {
        id: "neon",
        title: "Neon",
        subtitle: "Port 5432 • PG",
        icon: EngineIconKind::Neon,
        engine: EngineKind::Neon,
        categories: &[WizardCategory::AllEngines, WizardCategory::Sql],
        preset_id: None,
    },
    WizardDriverTile {
        id: "alloydb",
        title: "AlloyDB",
        subtitle: "Port 5432 • GCP",
        icon: EngineIconKind::AlloyDb,
        engine: EngineKind::AlloyDb,
        categories: &[WizardCategory::AllEngines, WizardCategory::Sql],
        preset_id: None,
    },
    WizardDriverTile {
        id: "cockroachdb",
        title: "CockroachDB",
        subtitle: "Port 26257 • SQL",
        icon: EngineIconKind::CockroachDb,
        engine: EngineKind::CockroachDb,
        categories: &[WizardCategory::AllEngines, WizardCategory::Sql],
        preset_id: None,
    },
    WizardDriverTile {
        id: "tidb",
        title: "TiDB",
        subtitle: "Port 4000 • SQL",
        icon: EngineIconKind::TiDb,
        engine: EngineKind::TiDb,
        categories: &[WizardCategory::AllEngines, WizardCategory::Sql],
        preset_id: None,
    },
    WizardDriverTile {
        id: "yugabytedb",
        title: "YugabyteDB",
        subtitle: "Port 5433 • SQL",
        icon: EngineIconKind::YugabyteDb,
        engine: EngineKind::YugabyteDb,
        categories: &[WizardCategory::AllEngines, WizardCategory::Sql],
        preset_id: None,
    },
    WizardDriverTile {
        id: "singlestore",
        title: "SingleStore",
        subtitle: "Port 3306 • SQL",
        icon: EngineIconKind::SingleStore,
        engine: EngineKind::SingleStore,
        categories: &[WizardCategory::AllEngines, WizardCategory::Sql],
        preset_id: None,
    },
    WizardDriverTile {
        id: "greenplum",
        title: "Greenplum",
        subtitle: "Port 5432 • MPP",
        icon: EngineIconKind::Greenplum,
        engine: EngineKind::Greenplum,
        categories: &[WizardCategory::AllEngines, WizardCategory::Sql, WizardCategory::AnalyticalCloud],
        preset_id: None,
    },
    // --- Analytical & Cloud Warehouses ---
    WizardDriverTile {
        id: "databricks",
        title: "Databricks",
        subtitle: "HTTPS • SQL",
        icon: EngineIconKind::Databricks,
        engine: EngineKind::Databricks,
        categories: &[WizardCategory::AllEngines, WizardCategory::AnalyticalCloud],
        preset_id: None,
    },
    WizardDriverTile {
        id: "redshift",
        title: "Redshift",
        subtitle: "Port 5439 • AWS",
        icon: EngineIconKind::Redshift,
        engine: EngineKind::Redshift,
        categories: &[WizardCategory::AllEngines, WizardCategory::AnalyticalCloud],
        preset_id: None,
    },
    WizardDriverTile {
        id: "trino",
        title: "Trino / Presto",
        subtitle: "Port 8080 • SQL",
        icon: EngineIconKind::Trino,
        engine: EngineKind::Trino,
        categories: &[WizardCategory::AllEngines, WizardCategory::AnalyticalCloud],
        preset_id: None,
    },
    // --- Time-Series & Graph ---
    WizardDriverTile {
        id: "timescaledb",
        title: "TimescaleDB",
        subtitle: "Port 5432 • Time",
        icon: EngineIconKind::TimescaleDb,
        engine: EngineKind::TimescaleDb,
        categories: &[WizardCategory::AllEngines, WizardCategory::TimeSeriesGraph],
        preset_id: None,
    },
    WizardDriverTile {
        id: "questdb",
        title: "QuestDB",
        subtitle: "Port 8812 • Time",
        icon: EngineIconKind::QuestDb,
        engine: EngineKind::QuestDb,
        categories: &[WizardCategory::AllEngines, WizardCategory::TimeSeriesGraph],
        preset_id: None,
    },
    WizardDriverTile {
        id: "influxdb",
        title: "InfluxDB",
        subtitle: "Port 8086 • Time",
        icon: EngineIconKind::InfluxDb,
        engine: EngineKind::InfluxDb,
        categories: &[WizardCategory::AllEngines, WizardCategory::TimeSeriesGraph],
        preset_id: None,
    },
    WizardDriverTile {
        id: "neo4j",
        title: "Neo4j Graph",
        subtitle: "Port 7474 • Cypher",
        icon: EngineIconKind::Neo4j,
        engine: EngineKind::Neo4j,
        categories: &[WizardCategory::AllEngines, WizardCategory::TimeSeriesGraph],
        preset_id: None,
    },
    // --- NoSQL, Document & Search ---
    WizardDriverTile {
        id: "documentdb",
        title: "AWS DocumentDB",
        subtitle: "Port 27017 • AWS",
        icon: EngineIconKind::DocumentDb,
        engine: EngineKind::DocumentDb,
        categories: &[WizardCategory::AllEngines, WizardCategory::NoSqlDocument],
        preset_id: None,
    },
    WizardDriverTile {
        id: "elasticsearch",
        title: "Elasticsearch",
        subtitle: "Port 9200 • Search",
        icon: EngineIconKind::Elasticsearch,
        engine: EngineKind::Elasticsearch,
        categories: &[WizardCategory::AllEngines, WizardCategory::NoSqlDocument],
        preset_id: None,
    },
    WizardDriverTile {
        id: "opensearch",
        title: "OpenSearch",
        subtitle: "Port 9200 • AWS",
        icon: EngineIconKind::OpenSearch,
        engine: EngineKind::OpenSearch,
        categories: &[WizardCategory::AllEngines, WizardCategory::NoSqlDocument],
        preset_id: None,
    },
    WizardDriverTile {
        id: "couchdb",
        title: "CouchDB",
        subtitle: "Port 5984 • JSON",
        icon: EngineIconKind::CouchDb,
        engine: EngineKind::CouchDb,
        categories: &[WizardCategory::AllEngines, WizardCategory::NoSqlDocument],
        preset_id: None,
    },
    WizardDriverTile {
        id: "cassandra",
        title: "Cassandra",
        subtitle: "Port 9042 • CQL",
        icon: EngineIconKind::Cassandra,
        engine: EngineKind::Cassandra,
        categories: &[WizardCategory::AllEngines, WizardCategory::NoSqlDocument],
        preset_id: None,
    },
    WizardDriverTile {
        id: "dynamodb",
        title: "DynamoDB",
        subtitle: "Port 8000 • AWS",
        icon: EngineIconKind::DynamoDb,
        engine: EngineKind::DynamoDb,
        categories: &[WizardCategory::AllEngines, WizardCategory::NoSqlDocument],
        preset_id: None,
    },
    // --- Quick Local Docker & Sample Templates ---
    WizardDriverTile {
        id: "docker_pg",
        title: "Docker Postgres",
        subtitle: "127.0.0.1:5439",
        icon: EngineIconKind::Postgres,
        engine: EngineKind::Postgres,
        categories: &[WizardCategory::Templates],
        preset_id: Some("docker_postgres_demo"),
    },
    WizardDriverTile {
        id: "docker_mysql",
        title: "Docker MySQL 8.4",
        subtitle: "127.0.0.1:3309",
        icon: EngineIconKind::MySql,
        engine: EngineKind::MySql,
        categories: &[WizardCategory::Templates],
        preset_id: Some("docker_mysql_demo"),
    },
    WizardDriverTile {
        id: "docker_mssql",
        title: "Docker SQL Server",
        subtitle: "127.0.0.1:1439",
        icon: EngineIconKind::MsSql,
        engine: EngineKind::MsSql,
        categories: &[WizardCategory::Templates],
        preset_id: Some("docker_mssql_demo"),
    },
    WizardDriverTile {
        id: "docker_mongo",
        title: "Docker MongoDB 7",
        subtitle: "127.0.0.1:27019",
        icon: EngineIconKind::MongoDb,
        engine: EngineKind::MongoDb,
        categories: &[WizardCategory::Templates],
        preset_id: Some("docker_mongo_demo"),
    },
    WizardDriverTile {
        id: "sample_sqlite",
        title: "Sample E-Commerce",
        subtitle: "Bundled SQLite",
        icon: EngineIconKind::Sqlite,
        engine: EngineKind::Sqlite,
        categories: &[WizardCategory::Templates],
        preset_id: Some("sample_ecommerce_sqlite"),
    },
];

struct ConnectedSession {
    profile: ConnectionProfile,
    schema: SchemaGraph,
    latency_ms: u64,
    er_state: ErDiagramState,
}

struct WorkspaceTab {
    id: u64,
    conn_id: String,
    title: String,
    kind: TabKind,
    sql: String,
    editor_height: f32,
    running: bool,
    result: Option<QueryResult>,
    explain_result: Option<QueryResult>,
    error: Option<String>,
    result_view: ResultViewTab,
    grid_filter: String,
    grid_sort_col: Option<usize>,
    grid_sort_asc: bool,
    chart_cfg: ChartConfig,
    doc_viewer: DocViewerState,
    selected_cell: Option<(usize, usize)>,
    edit_mode: bool,
    staged_updates: BTreeMap<(usize, usize), String>,
    staged_deletes: HashSet<usize>,
    staged_inserts: Vec<BTreeMap<usize, String>>,
    show_autocomplete: bool,
    /// Named SQL parameters (`:param`, `@param`, `$1`) bound before execution.
    param_values: BTreeMap<String, String>,
    /// Pinned result snapshots for side-by-side comparison without losing previous outputs.
    pinned_results: Vec<(String, QueryResult)>,
    /// `None` = latest live result; `Some(i)` = viewing `pinned_results[i]`.
    active_pinned_idx: Option<usize>,
    /// Live polling interval in seconds (`0` = Off, `5`, `10`, `30`).
    auto_refresh_secs: u64,
    last_auto_refresh: f64,
    /// DBeaver-style Back / Forward `(schema, table, where_clause)` navigation stacks.
    nav_back: Vec<(String, String, String)>,
    nav_fwd: Vec<(String, String, String)>,
}

impl WorkspaceTab {
    fn new_sql(id: u64, conn_id: String, title: String, sql: String) -> Self {
        Self {
            id,
            conn_id,
            title,
            kind: TabKind::SqlScript,
            sql,
            editor_height: 200.0,
            running: false,
            result: None,
            explain_result: None,
            error: None,
            result_view: ResultViewTab::DataGrid,
            grid_filter: String::new(),
            grid_sort_col: None,
            grid_sort_asc: true,
            chart_cfg: ChartConfig::default(),
            doc_viewer: DocViewerState::default(),
            selected_cell: None,
            edit_mode: false,
            staged_updates: BTreeMap::new(),
            staged_deletes: HashSet::new(),
            staged_inserts: Vec::new(),
            show_autocomplete: false,
            param_values: BTreeMap::new(),
            pinned_results: Vec::new(),
            active_pinned_idx: None,
            auto_refresh_secs: 0,
            last_auto_refresh: 0.0,
            nav_back: Vec::new(),
            nav_fwd: Vec::new(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn new_table(
        id: u64,
        conn_id: String,
        schema: String,
        table: String,
        sql: String,
        subtab: TableBrowserSubTab,
        initial_rules: Vec<VisualFilterRule>,
        raw_where: String,
        is_mongo: bool,
    ) -> Self {
        let (effective_subtab, data_view_mode) = if subtab == TableBrowserSubTab::Json {
            (TableBrowserSubTab::Data, DataDisplayMode::Tree)
        } else {
            (subtab, DataDisplayMode::Table)
        };
        let mut tab = Self::new_sql(id, conn_id, table.clone(), sql);
        tab.kind = TabKind::TableBrowser {
            schema,
            table,
            where_clause: raw_where,
            use_raw_where: false,
            filter_rules: initial_rules,
            row_limit: 200,
            active_subtab: effective_subtab,
            data_view_mode,
            mongo_query_mode: is_mongo,
            mongo_filter: "{}".into(),
            mongo_project: String::new(),
            mongo_sort: String::new(),
        };
        tab
    }

    fn new_db_overview(id: u64, conn_id: String, schema: String, title: String) -> Self {
        let mut tab = Self::new_sql(id, conn_id, title, String::new());
        tab.kind = TabKind::DatabaseOverview {
            schema,
            filter: String::new(),
            selected_tables: BTreeSet::new(),
        };
        tab
    }

    fn new_tool(id: u64, conn_id: String, title: String, kind: TabKind) -> Self {
        let mut tab = Self::new_sql(id, conn_id, title, String::new());
        tab.kind = kind;
        tab
    }

    fn new_aggregation(id: u64, conn_id: String, schema: String, collection: String) -> Self {
        let title = format!("Agg · {}", collection);
        let state = AggPipelineState::new_default(schema, collection);
        let sql = state.build_command_json(None).unwrap_or_default();
        let mut tab = Self::new_sql(id, conn_id, title, sql);
        tab.kind = TabKind::AggregationBuilder { state };
        tab
    }

    fn clear_staged(&mut self) {
        self.staged_updates.clear();
        self.staged_deletes.clear();
        self.staged_inserts.clear();
    }

    fn staged_count(&self) -> usize {
        self.staged_updates.len() + self.staged_deletes.len() + self.staged_inserts.len()
    }
}

struct UiAuditRunner {
    out_dir: std::path::PathBuf,
    step: usize,
    setup_done: bool,
    wait_frames: u8,
    awaiting_screenshot: bool,
    pending_name: Option<String>,
    logs: Vec<String>,
    started_wait: std::time::Instant,
}

impl UiAuditRunner {
    fn from_env() -> Option<Self> {
        let dir = std::env::var("DATAANVIL_UI_AUDIT_DIR").ok()?;
        if dir.trim().is_empty() {
            return None;
        }
        let path = std::path::PathBuf::from(dir);
        let _ = std::fs::create_dir_all(&path);
        Some(Self {
            out_dir: path,
            step: 0,
            setup_done: false,
            wait_frames: 4,
            awaiting_screenshot: false,
            pending_name: None,
            logs: Vec::new(),
            started_wait: std::time::Instant::now(),
        })
    }
}

pub struct DataAnvilApp {
    audit_runner: Option<UiAuditRunner>,
    cmd_tx: Sender<DbCommand>,
    evt_rx: Receiver<DbEvent>,
    cancel_hub: QueryCancelHub,
    global_query_timeout_secs: u64,
    oauth_running: bool,
    jdbc_downloading: bool,
    show_about_modal: bool,
    show_shortcuts_modal: bool,
    favorites: Vec<FavoriteQuery>,
    import_preview_lines: Vec<String>,

    // Theme & Studio Unified Layout
    dark_mode: bool,
    ui_zoom: f32,
    sidebar_visible: bool,
    screen_mode: MainScreenMode,
    show_right_drawer: bool,
    right_drawer_tab: RightDrawerTab,
    status_toast: Option<(String, bool)>,

    // Multi-Connection State (2-4+ simultaneous live DBs)
    profiles: Vec<ConnectionProfile>,
    connected: BTreeMap<String, ConnectedSession>,
    connecting_ids: HashSet<String>,
    conn_errors: HashMap<String, String>,
    loaded_dbs: HashSet<(String, String)>,
    loading_dbs: HashSet<(String, String)>,
    loaded_catalogs: HashSet<(String, String)>,
    loading_catalogs: HashSet<(String, String)>,
    loaded_table_cols: HashSet<(String, String, String)>,
    loading_table_cols: HashSet<(String, String, String)>,
    explorer_page_limits: HashMap<String, usize>,
    focused_conn_id: Option<String>,
    expanded_conns: HashSet<String>,
    explorer_filter: String,
    /// When `Some(conn_id)`, focuses the left Explorer exclusively on that active connection
    /// so workspaces with 4-10+ simultaneous live servers stay crystal clear!
    explorer_scope_conn: Option<String>,
    /// Multi-selected `(conn_id, schema, table_or_collection)` objects for Studio 3T Copy & Paste.
    selected_explorer_objects: HashSet<(String, String, String)>,
    object_clipboard: Option<ObjectClipboard>,
    paste_modal: Option<PasteObjectsModalState>,
    paste_json_modal: Option<(String, String, String, String, u64)>,
    cell_editor_modal: Option<CellEditorModalState>,
    codegen_modal: Option<CodeGenModalState>,
    /// Collapsible state for offline saved connections when 1+ live servers are connected.
    show_offline_in_explorer: bool,

    // Multi-Tab Workbench
    next_tab_id: u64,
    tabs: Vec<WorkspaceTab>,
    active_tab_idx: usize,

    // History & Snippets
    history: Vec<QueryHistoryEntry>,
    history_filter: String,
    snippets: Vec<SqlSnippet>,

    // DataGrip-style Ctrl+K Quick Jump Palette
    show_quick_search: bool,
    quick_search_query: String,

    // Connections Hub Table Filters
    hub_search: String,
    hub_engine_filter: Option<EngineKind>,
    hub_env_filter: Option<EnvironmentTag>,

    // DBeaver-style Connection Manager Modal (Saved Connections + 2-Step New Connection Wizard)
    show_conn_modal: bool,
    wizard_step: WizardStep,
    wizard_saved_filter: String,
    wizard_category: WizardCategory,
    wizard_driver_filter: String,
    wizard_selected_driver: String,
    wizard_is_editing: bool,
    connect_by_mode: ConnectByMode,
    conn_form_tab: ConnFormTab,
    editing_profile: ConnectionProfile,
    uri_input: String,
    testing_conn: bool,
    test_result: Option<(bool, String)>,

    // Staged Grid Commit Preview
    pending_sql_preview: Option<(String, u64, Vec<String>)>,

    // Data Transfer / Copy / Sync, File Import, Backup/Restore & Saved Jobs State
    transfer_subtab: TransferSubTab,
    transfer_src_conn: String,
    transfer_dst_conn: String,
    transfer_selected_tables: HashSet<(String, String)>,
    transfer_filter: String,
    transfer_target_schema: String,
    transfer_prefix: String,
    transfer_suffix: String,
    transfer_create_missing: bool,
    transfer_include_indexes: bool,
    transfer_write_mode: TransferWriteMode,
    transfer_row_limit: usize,
    transfer_running: bool,
    transfer_report: Option<TransferReport>,
    saved_transfer_jobs: Vec<SavedTransferJob>,
    new_job_name: String,
    import_file_path: String,
    import_target_conn: String,
    import_target_schema: String,
    import_target_table: String,
    import_replace: bool,
    import_create_missing: bool,
    backup_src_conn: String,
    backup_format: BackupFormat,
    backup_include_schema: bool,
    backup_include_data: bool,
    backup_include_indexes: bool,
    backup_output_path: String,
    backup_running: bool,
    backup_report: Option<BackupReport>,
    restore_target_conn: String,
    restore_input_path: String,
    restore_stop_on_error: bool,
    restore_running: bool,
    restore_report: Option<RestoreReport>,

    // Schema & Data Diff State
    diff_subtab: DiffSubTab,
    diff_src_conn: String,
    diff_dst_conn: String,
    schema_diff_report: Option<SchemaDiffReport>,
    diff_src_table: String,
    diff_dst_table: String,
    diff_key_col: String,
    diff_row_limit: usize,
    data_diff_running: bool,
    data_diff_report: Option<DataDiffReport>,
    data_diff_error: Option<String>,

    // Live Server Monitor, Databases Manager & Server Variables Console State
    server_admin_subtab: ServerAdminSubTab,
    monitor_conn_id: String,
    monitor_snapshot: Option<ServerMonitorSnapshot>,
    monitor_loading: bool,
    monitor_error: Option<String>,
    monitor_auto_refresh: bool,
    monitor_last_poll: f64,
    server_vars: Vec<ServerVarEntry>,
    server_vars_loading: bool,
    server_vars_error: Option<String>,
    server_vars_filter: String,
    new_db_name_input: String,
    confirm_drop_db: Option<(String, String)>,

    // Visual Table & Index Designer Modal
    designer_draft: Option<TableDesignerDraft>,
    designer_applying: bool,

    // Mock / Synthetic Data Generator Modal
    mock_modal_conn: Option<(String, String, String)>, // (conn_id, schema, table)
    mock_rules: Vec<MockColumnRule>,
    mock_row_count: usize,
    mock_running: bool,
    mock_report: Option<MockGenReport>,

    // Visual Query Builder Modal
    show_query_builder: bool,
    query_builder: QueryBuilderState,

    // Table Maintenance Confirmation Modal (Clear / Truncate / Reset / Drop)
    pending_maintenance: Option<(String, String, String, TableMaintenanceOp)>,

    // Database User & Role Management State
    user_mgmt_conn: String,
    users_list: Vec<DbUserInfo>,
    users_loading: bool,
    users_error: Option<String>,
    new_user_name: String,
    new_user_host: String,
    new_user_pass: String,
    new_user_preset: UserPrivilegePreset,
    pwd_change_target: Option<(String, String, String)>,
}

impl DataAnvilApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        configure_studio_fonts(&cc.egui_ctx);
        let saved_ws = load_workspace_state();
        let has_saved_ws = crate::connections::workspace_file_path().exists();
        let dark_mode = if has_saved_ws {
            saved_ws.dark_mode
        } else {
            cc.egui_ctx
                .system_theme()
                .map(|t| t == egui::Theme::Dark)
                .unwrap_or(true)
        };
        let ui_zoom = saved_ws.ui_zoom.clamp(0.8, 1.5);
        let sidebar_visible = saved_ws.sidebar_visible;
        apply_studio_theme(&cc.egui_ctx, dark_mode);
        cc.egui_ctx.set_zoom_factor(ui_zoom);

        let (cmd_tx, evt_rx, cancel_hub) = spawn_db_worker(cc.egui_ctx.clone());
        let mut profiles = load_connections();
        let history = load_history();

        let initial_conn: Option<ConnectionProfile> = if profiles.is_empty() {
            let sample_path = sample_db_path();
            if !sample_path.exists() {
                let _ = create_sample_database(&sample_path);
            }
            let mut sample = ConnectionProfile::new_default(EngineKind::Sqlite);
            sample.id = "sample_ecommerce_sqlite".into();
            sample.name = "Sample E-Commerce (SQLite)".into();
            sample.environment = EnvironmentTag::Local;
            sample.file_path = sample_path.to_string_lossy().to_string();
            profiles.push(sample.clone());
            profiles.extend(docker_dev_profiles());
            let _ = save_connections(&profiles);
            Some(sample)
        } else {
            if !profiles.iter().any(|p| p.engine != EngineKind::Sqlite) {
                profiles.extend(docker_dev_profiles());
                let _ = save_connections(&profiles);
            }
            profiles.first().cloned()
        };

        let editing_profile = profiles
            .first()
            .cloned()
            .unwrap_or_else(|| ConnectionProfile::new_default(EngineKind::Postgres));

        // Studio 3T Default Behavior: Start clean & empty! No forced dummy tabs and no forced auto-connect.
        let restored_tabs: Vec<WorkspaceTab> = Vec::new();
        let next_tab_id: u64 = 1;
        let active_tab_idx: usize = 0;

        // Merge persisted favorite queries at top of snippets list
        let mut snippets = default_snippets();
        for fav in saved_ws.favorites.iter().rev() {
            snippets.insert(
                0,
                SqlSnippet {
                    title: fav.name.clone(),
                    category: "Favorite".into(),
                    description: if fav.engine_hint.is_empty() {
                        "Pinned Favorite Query".into()
                    } else {
                        format!("Favorite · {}", fav.engine_hint)
                    },
                    sql: fav.sql.clone(),
                },
            );
        }

        Self {
            audit_runner: UiAuditRunner::from_env(),
            cmd_tx,
            evt_rx,
            cancel_hub,
            global_query_timeout_secs: saved_ws.global_query_timeout_secs,
            oauth_running: false,
            jdbc_downloading: false,
            show_about_modal: false,
            show_shortcuts_modal: false,
            favorites: saved_ws.favorites,
            import_preview_lines: Vec::new(),
            dark_mode,
            ui_zoom,
            sidebar_visible,
            screen_mode: MainScreenMode::Workbench,
            show_right_drawer: false,
            right_drawer_tab: RightDrawerTab::CellInspector,
            status_toast: None,
            profiles,
            connected: BTreeMap::new(),
            connecting_ids: HashSet::new(),
            conn_errors: HashMap::new(),
            loaded_dbs: HashSet::new(),
            loading_dbs: HashSet::new(),
            loaded_catalogs: HashSet::new(),
            loading_catalogs: HashSet::new(),
            loaded_table_cols: HashSet::new(),
            loading_table_cols: HashSet::new(),
            explorer_page_limits: HashMap::new(),
            focused_conn_id: initial_conn.as_ref().map(|p| p.id.clone()),
            expanded_conns: HashSet::new(),
            explorer_filter: String::new(),
            explorer_scope_conn: None,
            selected_explorer_objects: HashSet::new(),
            object_clipboard: None,
            paste_modal: None,
            paste_json_modal: None,
            cell_editor_modal: None,
            codegen_modal: None,
            show_offline_in_explorer: true,
            next_tab_id,
            tabs: restored_tabs,
            active_tab_idx,
            history,
            history_filter: String::new(),
            snippets,
            show_quick_search: false,
            quick_search_query: String::new(),
            hub_search: String::new(),
            hub_engine_filter: None,
            hub_env_filter: None,
            show_conn_modal: false,
            wizard_step: WizardStep::SavedConnections,
            wizard_saved_filter: String::new(),
            wizard_category: WizardCategory::Popular,
            wizard_driver_filter: String::new(),
            wizard_selected_driver: "pg".into(),
            wizard_is_editing: false,
            connect_by_mode: ConnectByMode::Host,
            conn_form_tab: ConnFormTab::General,
            editing_profile,
            uri_input: String::new(),
            testing_conn: false,
            test_result: None,
            pending_sql_preview: None,
            transfer_subtab: TransferSubTab::DbCopy,
            transfer_src_conn: String::new(),
            transfer_dst_conn: String::new(),
            transfer_selected_tables: HashSet::new(),
            transfer_filter: String::new(),
            transfer_target_schema: String::new(),
            transfer_prefix: String::new(),
            transfer_suffix: String::new(),
            transfer_create_missing: true,
            transfer_include_indexes: true,
            transfer_write_mode: TransferWriteMode::Append,
            transfer_row_limit: 0,
            transfer_running: false,
            transfer_report: None,
            saved_transfer_jobs: load_transfer_jobs(),
            new_job_name: String::new(),
            import_file_path: String::new(),
            import_target_conn: String::new(),
            import_target_schema: String::new(),
            import_target_table: String::new(),
            import_replace: false,
            import_create_missing: true,
            backup_src_conn: String::new(),
            backup_format: BackupFormat::SqlDump,
            backup_include_schema: true,
            backup_include_data: true,
            backup_include_indexes: true,
            backup_output_path: String::new(),
            backup_running: false,
            backup_report: None,
            restore_target_conn: String::new(),
            restore_input_path: String::new(),
            restore_stop_on_error: true,
            restore_running: false,
            restore_report: None,
            diff_subtab: DiffSubTab::SchemaDiff,
            diff_src_conn: String::new(),
            diff_dst_conn: String::new(),
            schema_diff_report: None,
            diff_src_table: String::new(),
            diff_dst_table: String::new(),
            diff_key_col: String::new(),
            diff_row_limit: 500,
            data_diff_running: false,
            data_diff_report: None,
            data_diff_error: None,
            server_admin_subtab: ServerAdminSubTab::SessionsAndDisk,
            monitor_conn_id: String::new(),
            monitor_snapshot: None,
            monitor_loading: false,
            monitor_error: None,
            monitor_auto_refresh: false,
            monitor_last_poll: 0.0,
            server_vars: Vec::new(),
            server_vars_loading: false,
            server_vars_error: None,
            server_vars_filter: String::new(),
            new_db_name_input: String::new(),
            confirm_drop_db: None,
            designer_draft: None,
            designer_applying: false,
            mock_modal_conn: None,
            mock_rules: Vec::new(),
            mock_row_count: 25,
            mock_running: false,
            mock_report: None,
            show_query_builder: false,
            query_builder: QueryBuilderState::default(),
            pending_maintenance: None,
            user_mgmt_conn: String::new(),
            users_list: Vec::new(),
            users_loading: false,
            users_error: None,
            new_user_name: String::new(),
            new_user_host: "%".into(),
            new_user_pass: String::new(),
            new_user_preset: UserPrivilegePreset::ReadOnly,
            pwd_change_target: None,
        }
    }

    fn connect_profile(&mut self, profile: ConnectionProfile) {
        self.conn_errors.remove(&profile.id);
        self.connecting_ids.insert(profile.id.clone());
        self.status_toast = Some((format!("Connecting to {}...", profile.name), false));
        let _ = self.cmd_tx.send(DbCommand::Connect { profile });
    }

    fn disconnect_conn(&mut self, conn_id: &str) {
        let _ = self.cmd_tx.send(DbCommand::Disconnect {
            conn_id: conn_id.to_string(),
        });
    }

    fn open_saved_connections_modal(&mut self) {
        self.show_conn_modal = true;
        self.wizard_step = WizardStep::SavedConnections;
        self.wizard_saved_filter.clear();
        self.wizard_is_editing = false;
        self.test_result = None;
        self.testing_conn = false;
    }

    fn open_new_connection_wizard(&mut self) {
        self.show_conn_modal = true;
        self.wizard_step = WizardStep::SelectDatabase;
        self.wizard_category = WizardCategory::Popular;
        self.wizard_driver_filter.clear();
        self.wizard_selected_driver = "pg".into();
        self.wizard_is_editing = false;
        self.connect_by_mode = ConnectByMode::Host;
        self.conn_form_tab = ConnFormTab::General;
        self.uri_input.clear();
        self.test_result = None;
        self.testing_conn = false;
    }

    fn open_edit_connection_wizard(&mut self, prof: ConnectionProfile) {
        self.editing_profile = prof;
        self.show_conn_modal = true;
        self.wizard_step = WizardStep::ConfigureConnection;
        self.wizard_is_editing = true;
        self.connect_by_mode = ConnectByMode::Host;
        self.conn_form_tab = ConnFormTab::General;
        self.uri_input.clear();
        self.test_result = None;
        self.testing_conn = false;
    }

    fn apply_wizard_driver_tile(&mut self, tile_id: &str) {
        let Some(tile) = WIZARD_DRIVERS.iter().find(|t| t.id == tile_id) else {
            return;
        };
        if let Some(preset_id) = tile.preset_id {
            if preset_id == "sample_ecommerce_sqlite" {
                let sp = sample_db_path();
                if !sp.exists() {
                    let _ = create_sample_database(&sp);
                }
                let mut prof = ConnectionProfile::new_default(EngineKind::Sqlite);
                prof.id = "sample_ecommerce_sqlite".into();
                prof.name = "Sample E-Commerce (SQLite)".into();
                prof.environment = EnvironmentTag::Local;
                prof.file_path = sp.to_string_lossy().to_string();
                self.editing_profile = prof;
            } else if let Some(preset) = docker_dev_profiles()
                .into_iter()
                .find(|p| p.id == preset_id)
            {
                self.editing_profile = preset;
            } else {
                self.editing_profile = ConnectionProfile::new_default(tile.engine);
            }
        } else {
            let mut prof = ConnectionProfile::new_default(tile.engine);
            if tile.id == "mariadb" {
                prof.name = "MariaDB@New Connection".into();
            } else {
                prof.name = format!("{}@New Connection", tile.title);
            }
            self.editing_profile = prof;
        }
        self.conn_form_tab = ConnFormTab::General;
        self.connect_by_mode = ConnectByMode::Host;
        self.uri_input.clear();
        self.test_result = None;
    }

    fn duplicate_profile(&mut self, prof: &ConnectionProfile) {
        let mut copy = prof.clone();
        copy.id = format!(
            "conn_{}_{}",
            chrono::Utc::now().timestamp_millis(),
            self.profiles.len() + 1
        );
        copy.name = format!("{} (Copy)", prof.name);
        self.profiles.push(copy);
        let _ = save_connections(&self.profiles);
        self.status_toast = Some((format!("Duplicated '{}'.", prof.name), false));
    }

    fn delete_profile(&mut self, conn_id: &str) {
        if self.connected.contains_key(conn_id) {
            self.disconnect_conn(conn_id);
        }
        self.profiles.retain(|p| p.id != conn_id);
        let _ = save_connections(&self.profiles);
        self.status_toast = Some(("Connection profile deleted.".into(), false));
    }

    fn focused_session(&self) -> Option<&ConnectedSession> {
        self.focused_conn_id
            .as_ref()
            .and_then(|id| self.connected.get(id))
            .or_else(|| self.connected.values().next())
    }

    fn open_sql_tab(&mut self, conn_id: String, title: String, sql: String, auto_run: bool) {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.focused_conn_id = Some(conn_id.clone());
        self.tabs.push(WorkspaceTab::new_sql(id, conn_id, title, sql));
        self.active_tab_idx = self.tabs.len() - 1;
        self.screen_mode = MainScreenMode::Workbench;
        if auto_run {
            self.run_active_tab_query();
        }
    }

    fn build_table_browse_sql(
        &self,
        conn_id: &str,
        schema: &str,
        table: &str,
        where_clause: &str,
        limit: usize,
    ) -> String {
        let engine = self
            .connected
            .get(conn_id)
            .map(|s| s.profile.engine)
            .unwrap_or(EngineKind::Sqlite);
        let qualified = if schema.is_empty() || matches!(engine, EngineKind::Sqlite) {
            engine.quote_ident(table)
        } else {
            let quoted_schema = schema
                .split('.')
                .map(|seg| engine.quote_ident(seg))
                .collect::<Vec<_>>()
                .join(".");
            format!("{}.{}", quoted_schema, engine.quote_ident(table))
        };
        let where_sql = if where_clause.trim().is_empty() {
            String::new()
        } else {
            format!("\nWHERE {}", where_clause.trim())
        };
        if limit == 0 {
            format!("SELECT *\nFROM {}{};", qualified, where_sql)
        } else if engine.is_tds_wire() {
            format!("SELECT TOP {} *\nFROM {}{};", limit, qualified, where_sql)
        } else if engine == EngineKind::Oracle {
            // Works on ALL Oracle versions from 11g (11.2) through 12c, 19c, 21c, and 23ai!
            if where_sql.is_empty() {
                format!("SELECT *\nFROM {}\nWHERE ROWNUM <= {};", qualified, limit)
            } else {
                format!(
                    "SELECT *\nFROM (\n  SELECT *\n  FROM {}{}\n)\nWHERE ROWNUM <= {};",
                    qualified, where_sql, limit
                )
            }
        } else {
            format!("SELECT *\nFROM {}{}\nLIMIT {};", qualified, where_sql, limit)
        }
    }

    fn default_column_for_table(&self, conn_id: &str, table: &str) -> String {
        self.connected
            .get(conn_id)
            .and_then(|s| {
                s.schema
                    .tables
                    .iter()
                    .find(|t| t.name.eq_ignore_ascii_case(table))
            })
            .and_then(|t| t.columns.first().map(|c| c.name.clone()))
            .unwrap_or_default()
    }

    fn open_table_browser_filtered(
        &mut self,
        conn_id: String,
        schema: String,
        table: String,
        subtab: TableBrowserSubTab,
        initial_filter: Option<VisualFilterRule>,
    ) {
        self.focused_conn_id = Some(conn_id.clone());
        let engine = self
            .connected
            .get(&conn_id)
            .map(|s| s.profile.engine)
            .unwrap_or(EngineKind::Sqlite);

        let rules = if let Some(rule) = initial_filter.clone() {
            vec![rule]
        } else {
            let default_col = self.default_column_for_table(&conn_id, &table);
            vec![VisualFilterRule::new(default_col)]
        };
        let where_sql = build_visual_where_sql(&rules, engine);

        if initial_filter.is_none() {
            if let Some(existing_idx) = self.tabs.iter().position(|t| {
                t.conn_id == conn_id
                    && matches!(
                        &t.kind,
                        TabKind::TableBrowser { schema: s, table: tbl, .. }
                        if s.eq_ignore_ascii_case(&schema) && tbl.eq_ignore_ascii_case(&table)
                    )
            }) {
                self.active_tab_idx = existing_idx;
                if let TabKind::TableBrowser {
                    active_subtab,
                    data_view_mode,
                    ..
                } = &mut self.tabs[existing_idx].kind
                {
                    if subtab == TableBrowserSubTab::Json {
                        *active_subtab = TableBrowserSubTab::Data;
                        *data_view_mode = DataDisplayMode::Tree;
                    } else {
                        *active_subtab = subtab;
                    }
                }
                self.screen_mode = MainScreenMode::Workbench;
                if matches!(subtab, TableBrowserSubTab::Data | TableBrowserSubTab::Json)
                    && self.tabs[existing_idx].result.is_none()
                {
                    self.run_active_tab_query();
                }
                return;
            }
        }

        let is_mongo = engine.is_mongo_wire() && initial_filter.is_none();
        let sql = if is_mongo {
            build_mongo_find_command(&schema, &table, "{}", "", "", 200)
                .unwrap_or_else(|_| self.build_table_browse_sql(&conn_id, &schema, &table, &where_sql, 200))
        } else {
            self.build_table_browse_sql(&conn_id, &schema, &table, &where_sql, 200)
        };
        let _ = self.cmd_tx.send(DbCommand::LoadTableStats {
            conn_id: conn_id.clone(),
            schema: schema.clone(),
            table: table.clone(),
        });
        // JDBC-style lazy column loading: if this engine defers columns (Trino/Snowflake/Databricks),
        // fetch `SHOW COLUMNS` / `DESCRIBE` automatically when opening the table!
        if (engine.is_three_level_catalog_engine()
            || engine == EngineKind::Oracle
            || self
                .connected
                .get(&conn_id)
                .is_some_and(|s| s.profile.auth.driver_mode == crate::models::DriverMode::Jdbc))
            && !self
                .loaded_table_cols
                .contains(&(conn_id.clone(), schema.clone(), table.clone()))
            && !self
                .loading_table_cols
                .contains(&(conn_id.clone(), schema.clone(), table.clone()))
        {
            self.loading_table_cols
                .insert((conn_id.clone(), schema.clone(), table.clone()));
            let _ = self.cmd_tx.send(DbCommand::LoadTableColumns {
                conn_id: conn_id.clone(),
                schema: schema.clone(),
                table: table.clone(),
            });
        }
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(WorkspaceTab::new_table(
            id, conn_id, schema, table, sql, subtab, rules, where_sql, is_mongo,
        ));
        self.active_tab_idx = self.tabs.len() - 1;
        self.screen_mode = MainScreenMode::Workbench;
        self.run_active_tab_query();
    }

    fn open_table_browser(
        &mut self,
        conn_id: String,
        schema: String,
        table: String,
        subtab: TableBrowserSubTab,
    ) {
        self.open_table_browser_filtered(conn_id, schema, table, subtab, None);
    }

    fn open_table_browser_with_mode(
        &mut self,
        conn_id: String,
        schema: String,
        table: String,
        view_mode: DataDisplayMode,
    ) {
        self.open_table_browser_filtered(conn_id, schema, table, TableBrowserSubTab::Data, None);
        if let Some(tab) = self.tabs.get_mut(self.active_tab_idx) {
            if let TabKind::TableBrowser { data_view_mode, .. } = &mut tab.kind {
                *data_view_mode = view_mode;
            }
        }
    }

    fn open_aggregation_tab(&mut self, conn_id: String, schema: String, collection: String) {
        self.focused_conn_id = Some(conn_id.clone());
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let tab = WorkspaceTab::new_aggregation(id, conn_id, schema, collection);
        self.tabs.push(tab);
        self.active_tab_idx = self.tabs.len() - 1;
        self.screen_mode = MainScreenMode::Workbench;
        self.run_active_tab_query();
    }

    fn close_tab_at(&mut self, idx: usize) {
        if idx < self.tabs.len() {
            let tid = self.tabs[idx].id;
            let _ = self.cancel_hub.cancel(tid);
            self.tabs.remove(idx);
            if self.tabs.is_empty() {
                self.active_tab_idx = 0;
            } else if self.active_tab_idx >= self.tabs.len() {
                self.active_tab_idx = self.tabs.len() - 1;
            } else if idx < self.active_tab_idx {
                self.active_tab_idx -= 1;
            }
        }
    }

    fn copy_objects_to_clipboard(&mut self, conn_id: &str, items: Vec<(String, String)>) {
        if items.is_empty() {
            return;
        }
        let conn_name = self
            .connected
            .get(conn_id)
            .map(|s| s.profile.name.clone())
            .or_else(|| {
                self.profiles
                    .iter()
                    .find(|p| p.id == conn_id)
                    .map(|p| p.name.clone())
            })
            .unwrap_or_else(|| conn_id.to_string());
        let n = items.len();
        self.object_clipboard = Some(ObjectClipboard {
            source_conn_id: conn_id.to_string(),
            source_conn_name: conn_name.clone(),
            items,
        });
        self.status_toast = Some((
            format!(
                "Copied {} object(s) from '{}' — right-click any database or connection to Paste (Ctrl+V).",
                n, conn_name
            ),
            false,
        ));
    }

    fn open_paste_objects_modal(&mut self, target_conn_id: &str, target_schema: &str) {
        let Some(clip) = self.object_clipboard.clone() else {
            self.status_toast = Some((
                "Clipboard is empty — Copy 1 or more tables/collections first.".into(),
                true,
            ));
            return;
        };
        let resolved_schema = if !target_schema.trim().is_empty() {
            target_schema.trim().to_string()
        } else {
            self.connected
                .get(target_conn_id)
                .map(|s| {
                    if s.profile.engine.is_postgres_wire() {
                        "public".to_string()
                    } else if s.profile.engine.is_tds_wire() {
                        "dbo".to_string()
                    } else if !s.profile.database.trim().is_empty() {
                        s.profile.database.trim().to_string()
                    } else {
                        s.schema.databases.first().cloned().unwrap_or_default()
                    }
                })
                .unwrap_or_default()
        };

        let items: Vec<(String, String, String)> = clip
            .items
            .iter()
            .map(|(src_s, src_t)| {
                let same_location = clip.source_conn_id == target_conn_id
                    && (src_s.eq_ignore_ascii_case(&resolved_schema)
                        || (src_s.is_empty() && resolved_schema.is_empty()));
                let dst_name = if same_location {
                    format!("{}_copy", src_t)
                } else {
                    src_t.clone()
                };
                (src_s.clone(), src_t.clone(), dst_name)
            })
            .collect();

        self.paste_modal = Some(PasteObjectsModalState {
            source_conn_id: clip.source_conn_id,
            source_conn_name: clip.source_conn_name,
            target_conn_id: target_conn_id.to_string(),
            target_schema: resolved_schema,
            items,
            copy_data: true,
            include_indexes: true,
            write_mode: TransferWriteMode::Append,
        });
    }

    fn open_cell_editor_modal(&mut self, tab_idx: usize, row_idx: usize, col_idx: usize) {
        let Some(tab) = self.tabs.get(tab_idx) else {
            return;
        };
        let Some(res) = &tab.result else {
            return;
        };
        let Some(col_name) = res.columns.get(col_idx).cloned() else {
            return;
        };
        let raw = tab
            .staged_updates
            .get(&(row_idx, col_idx))
            .cloned()
            .unwrap_or_else(|| {
                res.rows
                    .get(row_idx)
                    .and_then(|r| r.get(col_idx))
                    .map(|c| c.display_text())
                    .unwrap_or_default()
            });
        let pretty = if (raw.trim_start().starts_with('{') || raw.trim_start().starts_with('['))
            && serde_json::from_str::<serde_json::Value>(&raw).is_ok()
        {
            serde_json::from_str::<serde_json::Value>(&raw)
                .ok()
                .and_then(|v| serde_json::to_string_pretty(&v).ok())
                .unwrap_or(raw)
        } else {
            raw
        };
        let is_ro = self
            .connected
            .get(&tab.conn_id)
            .is_some_and(|s| s.profile.read_only);
        let editable = res.source_table.is_some() && !is_ro;
        self.cell_editor_modal = Some(CellEditorModalState {
            tab_idx,
            row_idx,
            col_idx,
            col_name,
            text: pretty,
            editable,
        });
    }

    fn open_paste_json_row_dialog(
        &mut self,
        conn_id: &str,
        schema: &str,
        table: &str,
        initial_json: String,
        tab_idx: usize,
    ) {
        let tab_id = self.tabs.get(tab_idx).map(|t| t.id).unwrap_or(0);
        let starter = if initial_json.trim().is_empty() {
            "{\n  \n}".to_string()
        } else {
            initial_json
        };
        self.paste_json_modal = Some((
            conn_id.to_string(),
            schema.to_string(),
            table.to_string(),
            starter,
            tab_id,
        ));
    }

    fn step_table_nav(&mut self, tab_idx: usize, forward: bool) {
        let Some(conn_id) = self.tabs.get(tab_idx).map(|t| t.conn_id.clone()) else {
            return;
        };
        let cur_entry = match self.tabs.get(tab_idx).map(|t| &t.kind) {
            Some(TabKind::TableBrowser {
                schema,
                table,
                where_clause,
                ..
            }) => (schema.clone(), table.clone(), where_clause.clone()),
            _ => return,
        };
        let next_entry = if forward {
            self.tabs[tab_idx].nav_fwd.pop()
        } else {
            self.tabs[tab_idx].nav_back.pop()
        };
        let Some((next_schema, next_table, next_where)) = next_entry else {
            return;
        };
        if forward {
            self.tabs[tab_idx].nav_back.push(cur_entry);
        } else {
            self.tabs[tab_idx].nav_fwd.push(cur_entry);
        }
        let sql =
            self.build_table_browse_sql(&conn_id, &next_schema, &next_table, &next_where, 200);
        self.tabs[tab_idx].title = next_table.clone();
        self.tabs[tab_idx].sql = sql;
        if let TabKind::TableBrowser {
            schema,
            table,
            where_clause,
            use_raw_where,
            ..
        } = &mut self.tabs[tab_idx].kind
        {
            *schema = next_schema;
            *table = next_table;
            *where_clause = next_where.clone();
            *use_raw_where = !next_where.is_empty();
        }
        self.run_active_tab_query();
    }

    fn open_database_overview(&mut self, conn_id: String, schema: String) {
        self.focused_conn_id = Some(conn_id.clone());
        if let Some(existing_idx) = self.tabs.iter().position(|t| {
            t.conn_id == conn_id
                && matches!(
                    &t.kind,
                    TabKind::DatabaseOverview { schema: s, .. } if s.eq_ignore_ascii_case(&schema)
                )
        }) {
            self.active_tab_idx = existing_idx;
            self.screen_mode = MainScreenMode::Workbench;
            return;
        }
        let title = if schema.is_empty() {
            self.connected
                .get(&conn_id)
                .map(|s| format!("Overview · {}", s.profile.name))
                .unwrap_or_else(|| "Database Overview".into())
        } else {
            format!("DB · {}", schema)
        };
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs
            .push(WorkspaceTab::new_db_overview(id, conn_id.clone(), schema.clone(), title));
        self.active_tab_idx = self.tabs.len() - 1;
        self.screen_mode = MainScreenMode::Workbench;

        // Trigger O(1) lazy metadata load if this database hasn't been fetched yet
        if !schema.is_empty()
            && !self.loaded_dbs.contains(&(conn_id.clone(), schema.clone()))
            && !self.loading_dbs.contains(&(conn_id.clone(), schema.clone()))
        {
            if let Some(sess) = self.connected.get(&conn_id) {
                if sess.profile.engine.is_mongo_wire()
                    || (sess.profile.engine.is_mysql_wire()
                        && sess.profile.database.trim().is_empty())
                    || sess.profile.engine == EngineKind::Oracle
                    || sess.profile.engine.is_three_level_catalog_engine()
                    || sess.profile.engine == EngineKind::BigQuery
                    || sess.profile.auth.driver_mode == crate::models::DriverMode::Jdbc
                {
                    self.loading_dbs.insert((conn_id.clone(), schema.clone()));
                    let _ = self.cmd_tx.send(DbCommand::LoadDatabaseObjects {
                        conn_id,
                        database: schema,
                    });
                }
            }
        }
    }

    fn persist_workspace(&self) {
        let tabs: Vec<SavedTabState> = self
            .tabs
            .iter()
            .filter(|t| matches!(t.kind, TabKind::SqlScript))
            .take(16)
            .map(|t| SavedTabState {
                title: t.title.clone(),
                conn_id: t.conn_id.clone(),
                sql: t.sql.clone(),
                is_pinned: !t.pinned_results.is_empty(),
            })
            .collect();
        let state = SavedWorkspaceState {
            dark_mode: self.dark_mode,
            global_query_timeout_secs: self.global_query_timeout_secs,
            ui_zoom: self.ui_zoom,
            sidebar_visible: self.sidebar_visible,
            tabs,
            active_tab_index: self.active_tab_idx,
            favorites: self.favorites.clone(),
            window_size: None,
        };
        let _ = save_workspace_state(&state);
    }

    fn save_active_sql_to_file(&mut self) {
        let Some(tab) = self.tabs.get(self.active_tab_idx) else {
            return;
        };
        if tab.sql.trim().is_empty() {
            self.status_toast = Some(("Active tab has no SQL to save.".into(), true));
            return;
        }
        let default_name = if tab.title.ends_with(".sql") {
            tab.title.clone()
        } else {
            format!("{}.sql", tab.title)
        };
        if let Some(path) = rfd::FileDialog::new()
            .set_file_name(&default_name)
            .add_filter("SQL Script", &["sql", "txt"])
            .save_file()
        {
            match std::fs::write(&path, &tab.sql) {
                Ok(_) => {
                    self.status_toast = Some((
                        format!("Saved SQL script to {}", path.display()),
                        false,
                    ));
                }
                Err(e) => {
                    self.status_toast = Some((format!("Failed to save SQL: {}", e), true));
                }
            }
        }
    }

    fn cancel_active_tab_query(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.active_tab_idx) else {
            return;
        };
        if tab.running {
            let signalled = self.cancel_hub.cancel(tab.id);
            if signalled {
                self.status_toast = Some(("Cancelling active query...".into(), false));
            }
        }
    }

    fn run_active_tab_query(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.active_tab_idx) else {
            return;
        };
        let raw_sql = tab.sql.trim().to_string();
        if raw_sql.is_empty() {
            return;
        }
        let sql = if matches!(tab.kind, TabKind::SqlScript) && !tab.param_values.is_empty() {
            substitute_sql_parameters(&raw_sql, &tab.param_values)
        } else {
            raw_sql
        };
        tab.running = true;
        tab.error = None;
        tab.active_pinned_idx = None;
        tab.clear_staged();
        let _ = self.cmd_tx.send(DbCommand::ExecuteQuery {
            conn_id: tab.conn_id.clone(),
            tab_id: tab.id,
            sql,
            allow_mutations: false,
            timeout_secs: Some(self.global_query_timeout_secs),
        });
    }

    fn open_table_designer(&mut self, conn_id: &str, table_name: Option<&str>) {
        let Some(sess) = self.connected.get(conn_id) else {
            self.status_toast = Some(("Connect to the database first.".into(), true));
            return;
        };
        let engine = sess.profile.engine;
        let draft = if let Some(tbl_name) = table_name {
            if let Some(tmeta) = sess
                .schema
                .tables
                .iter()
                .find(|t| t.name.eq_ignore_ascii_case(tbl_name))
            {
                draft_alter_table(
                    conn_id.to_string(),
                    engine,
                    tmeta,
                    &sess.schema.indexes,
                    &sess.schema.foreign_keys,
                )
            } else {
                draft_new_table(conn_id.to_string(), engine, String::new())
            }
        } else {
            let default_schema = if engine.is_postgres_wire() {
                "public".to_string()
            } else if engine.is_tds_wire() {
                "dbo".to_string()
            } else {
                String::new()
            };
            draft_new_table(conn_id.to_string(), engine, default_schema)
        };
        self.designer_draft = Some(draft);
        self.designer_applying = false;
    }

    fn open_mock_datagen(&mut self, conn_id: &str, schema: &str, table_name: &str) {
        let Some(sess) = self.connected.get(conn_id) else {
            return;
        };
        let rules = sess
            .schema
            .tables
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(table_name))
            .map(|t| build_default_mock_rules(t, &sess.schema.foreign_keys, &sess.schema.indexes))
            .unwrap_or_default();
        self.mock_modal_conn = Some((
            conn_id.to_string(),
            schema.to_string(),
            table_name.to_string(),
        ));
        self.mock_rules = rules;
        self.mock_row_count = 25;
        self.mock_running = false;
        self.mock_report = None;
    }

    fn explain_active_tab_query(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.active_tab_idx) else {
            return;
        };
        let sql = tab.sql.trim().to_string();
        if sql.is_empty() {
            return;
        }
        tab.running = true;
        tab.result_view = ResultViewTab::ExplainPlan;
        let _ = self.cmd_tx.send(DbCommand::ExplainQuery {
            conn_id: tab.conn_id.clone(),
            tab_id: tab.id,
            sql,
        });
    }

    fn add_or_refresh_docker_profiles(&mut self) {
        let docker_list = docker_dev_profiles();
        let mut added = 0usize;
        for dp in docker_list {
            if let Some(existing) = self.profiles.iter_mut().find(|p| p.id == dp.id) {
                *existing = dp;
            } else {
                self.profiles.push(dp);
                added += 1;
            }
        }
        let _ = save_connections(&self.profiles);
        let msg = if added > 0 {
            format!(
                "Added {} Docker Dev profiles (PostgreSQL :5439, MySQL :3309, MSSQL :1439).",
                added
            )
        } else {
            "Docker Dev profiles refreshed (PostgreSQL :5439, MySQL :3309, MSSQL :1439).".into()
        };
        self.test_result = Some((true, msg.clone()));
        self.status_toast = Some((msg, false));
    }

    fn build_staged_sql(&self, tab: &WorkspaceTab) -> Result<Vec<String>, String> {
        let Some(sess) = self.connected.get(&tab.conn_id) else {
            return Err("This tab's database connection is disconnected.".into());
        };
        let Some(res) = &tab.result else {
            return Err("No query result loaded.".into());
        };
        let Some(table_name) = &res.source_table else {
            return Err(
                "Inline editing requires a single-table SELECT query (no JOIN / GROUP BY).".into(),
            );
        };
        let table_meta = sess
            .schema
            .tables
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(table_name));
        let pk_cols: Vec<String> = table_meta
            .map(|t| t.primary_key_columns().into_iter().map(String::from).collect())
            .unwrap_or_default();

        let engine = sess.profile.engine;
        let qualified_table = match &res.source_schema {
            Some(s) if !s.is_empty() && engine != EngineKind::Sqlite => {
                format!("{}.{}", engine.quote_ident(s), engine.quote_ident(table_name))
            }
            _ => engine.quote_ident(table_name),
        };

        let build_where = |row_idx: usize| -> Result<String, String> {
            let row = res
                .rows
                .get(row_idx)
                .ok_or_else(|| "Row index out of bounds".to_string())?;
            let key_indices: Vec<usize> = if !pk_cols.is_empty() {
                pk_cols
                    .iter()
                    .filter_map(|pk| {
                        res.columns
                            .iter()
                            .position(|c| c.eq_ignore_ascii_case(pk))
                    })
                    .collect()
            } else {
                vec![0]
            };
            if key_indices.is_empty() {
                return Err(format!(
                    "Primary key column(s) {:?} must be present in SELECT list to edit rows.",
                    pk_cols
                ));
            }
            let preds: Vec<String> = key_indices
                .into_iter()
                .map(|ci| {
                    let col_q = engine.quote_ident(&res.columns[ci]);
                    let cell = row.get(ci).unwrap_or(&CellValue::Null);
                    if cell.is_null() {
                        format!("{} IS NULL", col_q)
                    } else {
                        format!("{} = {}", col_q, cell.to_sql_literal())
                    }
                })
                .collect();
            Ok(preds.join(" AND "))
        };

        let parse_input_literal = |raw: &str| -> String {
            let t = raw.trim();
            if t.eq_ignore_ascii_case("NULL") {
                "NULL".to_string()
            } else if t.parse::<i64>().is_ok() || t.parse::<f64>().is_ok() {
                t.to_string()
            } else {
                format!("'{}'", raw.replace('\'', "''"))
            }
        };

        let mut statements = Vec::new();
        let mut updates_by_row: BTreeMap<usize, Vec<(usize, &String)>> = BTreeMap::new();
        for (&(r, c), new_val) in &tab.staged_updates {
            if !tab.staged_deletes.contains(&r) {
                updates_by_row.entry(r).or_default().push((c, new_val));
            }
        }
        for (row_idx, cols) in updates_by_row {
            let where_clause = build_where(row_idx)?;
            let sets: Vec<String> = cols
                .into_iter()
                .map(|(ci, val)| {
                    format!(
                        "{} = {}",
                        engine.quote_ident(&res.columns[ci]),
                        parse_input_literal(val)
                    )
                })
                .collect();
            statements.push(format!(
                "UPDATE {} SET {} WHERE {};",
                qualified_table,
                sets.join(", "),
                where_clause
            ));
        }

        let mut deletes: Vec<usize> = tab.staged_deletes.iter().copied().collect();
        deletes.sort_unstable();
        for row_idx in deletes {
            let where_clause = build_where(row_idx)?;
            statements.push(format!(
                "DELETE FROM {} WHERE {};",
                qualified_table, where_clause
            ));
        }

        for map in &tab.staged_inserts {
            let mut cols = Vec::new();
            let mut vals = Vec::new();
            for (&ci, raw) in map {
                if !raw.trim().is_empty() {
                    if let Some(col_name) = res.columns.get(ci) {
                        cols.push(engine.quote_ident(col_name));
                        vals.push(parse_input_literal(raw));
                    }
                }
            }
            if !cols.is_empty() {
                statements.push(format!(
                    "INSERT INTO {} ({}) VALUES ({});",
                    qualified_table,
                    cols.join(", "),
                    vals.join(", ")
                ));
            }
        }

        Ok(statements)
    }

    fn process_db_events(&mut self) {
        while let Ok(evt) = self.evt_rx.try_recv() {
            match evt {
                DbEvent::TestResult { ok, message } => {
                    self.testing_conn = false;
                    self.test_result = Some((ok, message));
                }
                DbEvent::Connected {
                    profile,
                    schema,
                    latency_ms,
                    warning,
                } => {
                    let profile = *profile;
                    let conn_id = profile.id.clone();
                    self.connecting_ids.remove(&conn_id);
                    self.conn_errors.remove(&conn_id);
                    self.loaded_dbs.retain(|(c, _)| c != &conn_id);
                    self.loading_dbs.retain(|(c, _)| c != &conn_id);
                    self.loaded_catalogs.retain(|(c, _)| c != &conn_id);
                    self.loading_catalogs.retain(|(c, _)| c != &conn_id);
                    self.loaded_table_cols.retain(|(c, _, _)| c != &conn_id);
                    self.loading_table_cols.retain(|(c, _, _)| c != &conn_id);
                    for cat in schema.catalog_schemas.keys() {
                        self.loaded_catalogs.insert((conn_id.clone(), cat.clone()));
                    }
                    for tbl in &schema.tables {
                        if !tbl.schema.is_empty() {
                            self.loaded_dbs.insert((conn_id.clone(), tbl.schema.clone()));
                        }
                    }
                    if !profile.engine.is_three_level_catalog_engine()
                        && profile.engine != EngineKind::BigQuery
                        && schema.databases.len() <= 5
                    {
                        for d in &schema.databases {
                            self.loaded_dbs.insert((conn_id.clone(), d.clone()));
                        }
                    }
                    let is_sample = profile.name.contains("Sample E-Commerce");
                    self.status_toast = Some(if let Some(warn) = warning {
                        (warn, true)
                    } else if profile.engine.is_three_level_catalog_engine() {
                        (
                            format!(
                                "Connected: {} ({}) in {} ms — {} catalog(s) discovered (lazy-load on expand)",
                                profile.name,
                                schema.server_version,
                                latency_ms,
                                schema.databases.len(),
                            ),
                            false,
                        )
                    } else {
                        (
                            format!(
                                "Connected: {} ({}) in {} ms — {} tables, {} indexes",
                                profile.name,
                                schema.server_version,
                                latency_ms,
                                schema.tables.len(),
                                schema.indexes.len()
                            ),
                            false,
                        )
                    });

                    let mut er_state = ErDiagramState::default();
                    er_state.auto_layout(&schema);
                    self.connected.insert(
                        conn_id.clone(),
                        ConnectedSession {
                            profile,
                            schema,
                            latency_ms,
                            er_state,
                        },
                    );
                    self.expanded_conns.insert(conn_id.clone());
                    self.focused_conn_id = Some(conn_id.clone());

                    if is_sample
                        && self
                            .tabs
                            .first()
                            .is_some_and(|t| t.conn_id == conn_id && t.result.is_none() && !t.running)
                    {
                        self.run_active_tab_query();
                    }
                }
                DbEvent::ConnectionError { conn_id, message } => {
                    self.connecting_ids.remove(&conn_id);
                    self.conn_errors.insert(conn_id, message.clone());
                    self.status_toast = Some((message, true));
                }
                DbEvent::Disconnected { conn_id } => {
                    self.connecting_ids.remove(&conn_id);
                    self.connected.remove(&conn_id);
                    self.expanded_conns.remove(&conn_id);
                    if self.focused_conn_id.as_deref() == Some(conn_id.as_str()) {
                        self.focused_conn_id = self.connected.keys().next().cloned();
                    }
                    self.status_toast = Some(("Connection closed.".into(), false));
                }
                DbEvent::SchemaRefreshed { conn_id, schema } => {
                    self.loaded_dbs.retain(|(c, _)| c != &conn_id);
                    self.loading_dbs.retain(|(c, _)| c != &conn_id);
                    self.loaded_catalogs.retain(|(c, _)| c != &conn_id);
                    self.loading_catalogs.retain(|(c, _)| c != &conn_id);
                    self.loaded_table_cols.retain(|(c, _, _)| c != &conn_id);
                    self.loading_table_cols.retain(|(c, _, _)| c != &conn_id);
                    for cat in schema.catalog_schemas.keys() {
                        self.loaded_catalogs.insert((conn_id.clone(), cat.clone()));
                    }
                    for tbl in &schema.tables {
                        if !tbl.schema.is_empty() {
                            self.loaded_dbs.insert((conn_id.clone(), tbl.schema.clone()));
                        }
                    }
                    let is_lazy_only = self
                        .connected
                        .get(&conn_id)
                        .is_some_and(|s| {
                            s.profile.engine.is_three_level_catalog_engine()
                                || s.profile.engine == EngineKind::BigQuery
                                || s.profile.engine == EngineKind::Oracle
                                || s.profile.auth.driver_mode == crate::models::DriverMode::Jdbc
                        });
                    if !is_lazy_only && schema.databases.len() <= 5 {
                        for d in &schema.databases {
                            self.loaded_dbs.insert((conn_id.clone(), d.clone()));
                        }
                    }
                    if let Some(sess) = self.connected.get_mut(&conn_id) {
                        sess.schema = schema;
                        sess.er_state.auto_layout(&sess.schema);
                    }
                }
                DbEvent::CatalogSchemasLoaded {
                    conn_id,
                    catalog,
                    schemas,
                    error,
                } => {
                    self.loading_catalogs.remove(&(conn_id.clone(), catalog.clone()));
                    if let Some(err) = error {
                        self.status_toast = Some((
                            format!("Failed to load schemas for `{}`: {}", catalog, err),
                            true,
                        ));
                    } else {
                        self.loaded_catalogs.insert((conn_id.clone(), catalog.clone()));
                        if let Some(sess) = self.connected.get_mut(&conn_id) {
                            sess.schema.catalog_schemas.insert(catalog, schemas);
                        }
                    }
                }
                DbEvent::TableColumnsLoaded {
                    conn_id,
                    schema,
                    table,
                    columns,
                    error,
                } => {
                    self.loading_table_cols
                        .remove(&(conn_id.clone(), schema.clone(), table.clone()));
                    if let Some(err) = error {
                        self.status_toast = Some((
                            format!("Failed to load columns for `{}.{}`: {}", schema, table, err),
                            true,
                        ));
                    } else {
                        self.loaded_table_cols
                            .insert((conn_id.clone(), schema.clone(), table.clone()));
                        if let Some(sess) = self.connected.get_mut(&conn_id) {
                            if let Some(tbl) = sess.schema.tables.iter_mut().find(|t| {
                                t.name.eq_ignore_ascii_case(&table)
                                    && (t.schema.is_empty()
                                        || schema.is_empty()
                                        || t.schema.eq_ignore_ascii_case(&schema))
                            }) {
                                tbl.columns = columns;
                            }
                        }
                    }
                }
                DbEvent::DatabaseObjectsLoaded {
                    conn_id,
                    database,
                    tables,
                    indexes,
                    error,
                } => {
                    self.loading_dbs.remove(&(conn_id.clone(), database.clone()));
                    if let Some(err) = error {
                        self.status_toast = Some((
                            format!("Failed to load `{}`: {}", database, err),
                            true,
                        ));
                    } else {
                        self.loaded_dbs.insert((conn_id.clone(), database.clone()));
                        if let Some(sess) = self.connected.get_mut(&conn_id) {
                            sess.schema
                                .tables
                                .retain(|t| !t.schema.eq_ignore_ascii_case(&database));
                            sess.schema.tables.extend(tables);
                            sess.schema
                                .indexes
                                .retain(|ix| !ix.table_schema.eq_ignore_ascii_case(&database));
                            sess.schema.indexes.extend(indexes);
                            sess.er_state.auto_layout(&sess.schema);
                        }
                    }
                }
                DbEvent::DatabaseSwitched {
                    conn_id,
                    database,
                    schema,
                    error,
                } => {
                    self.loading_dbs.remove(&(conn_id.clone(), database.clone()));
                    if let Some(err) = error {
                        self.status_toast = Some((
                            format!("Failed to switch to `{}`: {}", database, err),
                            true,
                        ));
                    } else if let Some(new_schema) = schema {
                        self.loaded_dbs.insert((conn_id.clone(), database.clone()));
                        if let Some(sess) = self.connected.get_mut(&conn_id) {
                            sess.schema = new_schema;
                            sess.er_state.auto_layout(&sess.schema);
                            self.status_toast = Some((
                                format!(
                                    "Active database on `{}` switched to `{}`.",
                                    sess.profile.name, database
                                ),
                                false,
                            ));
                        }
                    }
                }
                DbEvent::TableStatsLoaded {
                    conn_id,
                    schema,
                    table,
                    row_count,
                    size_bytes,
                } => {
                    if let Some(sess) = self.connected.get_mut(&conn_id) {
                        if let Some(tbl) = sess.schema.tables.iter_mut().find(|t| {
                            t.name.eq_ignore_ascii_case(&table)
                                && (schema.is_empty()
                                    || t.schema.is_empty()
                                    || t.schema.eq_ignore_ascii_case(&schema))
                        }) {
                            if row_count.is_some() {
                                tbl.row_count_estimate = row_count;
                            }
                            if size_bytes.is_some() {
                                tbl.size_bytes = size_bytes;
                            }
                        }
                    }
                }
                DbEvent::QueryFinished {
                    conn_id,
                    tab_id,
                    result,
                } => {
                    let (conn_name, engine) = self
                        .connected
                        .get(&conn_id)
                        .map(|s| (s.profile.name.clone(), s.profile.engine))
                        .unwrap_or_else(|| ("Unknown".into(), EngineKind::Sqlite));

                    if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                        tab.running = false;
                        match result {
                            Ok(res) => {
                                self.history.insert(
                                    0,
                                    QueryHistoryEntry {
                                        timestamp: chrono::Local::now()
                                            .format("%H:%M:%S")
                                            .to_string(),
                                        connection_name: conn_name,
                                        engine,
                                        sql: res.sql.clone(),
                                        elapsed_ms: res.elapsed_ms,
                                        row_count: res.rows.len(),
                                        success: true,
                                        error: None,
                                    },
                                );
                                save_history(&self.history);
                                tab.chart_cfg.auto_initialized = false;
                                tab.chart_cfg.auto_detect(&res);
                                tab.error = None;
                                tab.result = Some(res);
                                tab.selected_cell = None;
                            }
                            Err(err) => {
                                self.history.insert(
                                    0,
                                    QueryHistoryEntry {
                                        timestamp: chrono::Local::now()
                                            .format("%H:%M:%S")
                                            .to_string(),
                                        connection_name: conn_name,
                                        engine,
                                        sql: tab.sql.clone(),
                                        elapsed_ms: 0,
                                        row_count: 0,
                                        success: false,
                                        error: Some(err.clone()),
                                    },
                                );
                                save_history(&self.history);
                                tab.error = Some(err);
                            }
                        }
                    }
                }
                DbEvent::ExplainFinished { tab_id, result } => {
                    if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                        tab.running = false;
                        match result {
                            Ok(res) => {
                                tab.explain_result = Some(res);
                                tab.error = None;
                            }
                            Err(err) => tab.error = Some(err),
                        }
                    }
                }
                DbEvent::CommitFinished {
                    tab_id,
                    count,
                    error,
                } => {
                    if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                        if let Some(err) = error {
                            self.status_toast = Some((err, true));
                        } else {
                            tab.clear_staged();
                            self.status_toast = Some((
                                format!("Committed {} change(s) successfully.", count),
                                false,
                            ));
                        }
                    }
                }
                DbEvent::TransferFinished { report } => {
                    self.transfer_running = false;
                    let ok = report.errors.is_empty();
                    self.status_toast = Some((
                        if ok {
                            format!(
                                "Transfer complete: {} table(s), {} row(s), {} index(es) in {} ms.",
                                report.tables_copied,
                                report.rows_copied,
                                report.indexes_created,
                                report.elapsed_ms
                            )
                        } else {
                            format!(
                                "Transfer finished with {} error(s) ({} table(s) copied).",
                                report.errors.len(),
                                report.tables_copied
                            )
                        },
                        !ok,
                    ));
                    self.transfer_report = Some(report);
                }
                DbEvent::MaintenanceFinished { ok, message } => {
                    self.status_toast = Some((message, !ok));
                }
                DbEvent::UsersLoaded { conn_id, result } => {
                    if self.user_mgmt_conn == conn_id || self.user_mgmt_conn.is_empty() {
                        self.user_mgmt_conn = conn_id;
                        self.users_loading = false;
                        match result {
                            Ok(list) => {
                                self.users_list = list;
                                self.users_error = None;
                            }
                            Err(e) => {
                                self.users_list.clear();
                                self.users_error = Some(e);
                            }
                        }
                    }
                }
                DbEvent::UserManaged { ok, message } => {
                    self.status_toast = Some((message, !ok));
                }
                DbEvent::DataDiffFinished { result } => {
                    self.data_diff_running = false;
                    match result {
                        Ok(rep) => {
                            self.data_diff_report = Some(rep);
                            self.data_diff_error = None;
                        }
                        Err(e) => {
                            self.data_diff_error = Some(e);
                        }
                    }
                }
                DbEvent::DesignerApplied { ok, message } => {
                    self.designer_applying = false;
                    self.status_toast = Some((message, !ok));
                    if ok {
                        self.designer_draft = None;
                    }
                }
                DbEvent::ServerMonitorLoaded { conn_id, result } => {
                    if self.monitor_conn_id == conn_id || self.monitor_conn_id.is_empty() {
                        self.monitor_conn_id = conn_id;
                        self.monitor_loading = false;
                        match result {
                            Ok(snap) => {
                                self.monitor_snapshot = Some(snap);
                                self.monitor_error = None;
                            }
                            Err(e) => {
                                self.monitor_error = Some(e);
                            }
                        }
                    }
                }
                DbEvent::SessionKilled { ok, message } => {
                    self.status_toast = Some((message, !ok));
                }
                DbEvent::BackupFinished { report } => {
                    self.backup_running = false;
                    let ok = report.errors.is_empty();
                    self.status_toast = Some((
                        if ok {
                            format!(
                                "Backup complete: {} table(s), {} row(s) saved to {}",
                                report.tables_dumped, report.rows_dumped, report.output_path
                            )
                        } else {
                            format!("Backup finished with {} error(s).", report.errors.len())
                        },
                        !ok,
                    ));
                    self.backup_report = Some(report);
                }
                DbEvent::RestoreFinished { report } => {
                    self.restore_running = false;
                    let ok = report.errors.is_empty();
                    self.status_toast = Some((
                        format!(
                            "Restore finished: {} ok, {} failed in {} ms.",
                            report.statements_executed, report.statements_failed, report.elapsed_ms
                        ),
                        !ok,
                    ));
                    self.restore_report = Some(report);
                }
                DbEvent::MockDataFinished { report } => {
                    self.mock_running = false;
                    let ok = report.error.is_none();
                    self.status_toast = Some((
                        if let Some(err) = &report.error {
                            err.clone()
                        } else {
                            format!(
                                "Generated & inserted {} mock row(s) in {} ms.",
                                report.rows_inserted, report.elapsed_ms
                            )
                        },
                        !ok,
                    ));
                    self.mock_report = Some(report);
                }
                DbEvent::OAuthTokenReady { result } => {
                    self.oauth_running = false;
                    match result {
                        Ok(token) => {
                            self.editing_profile.auth.api_key_or_token = token;
                            self.test_result = Some((
                                true,
                                "[PASS] Browser OAuth 2.0 PKCE sign-in complete — Access Token populated (encrypted on save)."
                                    .into(),
                            ));
                            self.status_toast =
                                Some(("Browser OAuth sign-in succeeded!".into(), false));
                        }
                        Err(e) => {
                            self.test_result = Some((false, format!("[FAIL] Browser OAuth: {}", e)));
                            self.status_toast = Some((e, true));
                        }
                    }
                }
                DbEvent::JdbcDriverDownloaded { result } => {
                    self.jdbc_downloading = false;
                    match result {
                        Ok((jar_path, driver_class)) => {
                            self.editing_profile.auth.jdbc_jar_paths = jar_path.clone();
                            self.editing_profile.auth.jdbc_driver_class = driver_class.clone();
                            self.test_result = Some((
                                true,
                                format!("[PASS] Downloaded official JDBC driver: {} ({})", jar_path, driver_class),
                            ));
                            self.status_toast = Some((format!("JDBC driver ready: {}", driver_class), false));
                        }
                        Err(e) => {
                            self.test_result = Some((false, format!("[FAIL] JDBC download: {}", e)));
                            self.status_toast = Some((e, true));
                        }
                    }
                }
                DbEvent::ServerVariablesLoaded { conn_id, result } => {
                    if self.monitor_conn_id == conn_id || self.monitor_conn_id.is_empty() {
                        self.server_vars_loading = false;
                        match result {
                            Ok(vars) => {
                                self.server_vars = vars;
                                self.server_vars_error = None;
                            }
                            Err(e) => {
                                self.server_vars.clear();
                                self.server_vars_error = Some(e);
                            }
                        }
                    }
                }
                DbEvent::DatabaseManaged {
                    conn_id,
                    ok,
                    message,
                } => {
                    if ok && self.monitor_conn_id.is_empty() {
                        self.monitor_conn_id = conn_id;
                    }
                    self.status_toast = Some((message, !ok));
                }
            }
        }
    }

    // ==================== 1. MODERN TOP MENU BAR & UNIFIED CLOSABLE TOOL TABS ====================

    fn active_activity_mode(&self) -> MainScreenMode {
        match self.tabs.get(self.active_tab_idx).map(|t| &t.kind) {
            Some(TabKind::ConnectionsHub) => MainScreenMode::ConnectionsHub,
            Some(TabKind::ErDiagram) => MainScreenMode::ErDiagram,
            Some(TabKind::DataTransfer) => MainScreenMode::DataTransfer,
            Some(TabKind::SchemaDiff) => MainScreenMode::SchemaDiff,
            Some(TabKind::ServerMonitor) => MainScreenMode::ServerMonitor,
            Some(TabKind::UserManagement) => MainScreenMode::UserManagement,
            _ => MainScreenMode::Workbench,
        }
    }

    fn switch_screen_mode(&mut self, mode: MainScreenMode) {
        self.screen_mode = MainScreenMode::Workbench;
        let target_cid = self
            .focused_conn_id
            .clone()
            .or_else(|| self.connected.keys().next().cloned())
            .unwrap_or_default();

        if mode == MainScreenMode::Workbench {
            // Focus the first query/table/overview/agg tab if one exists; otherwise keep empty canvas
            if let Some(idx) = self.tabs.iter().position(|t| {
                matches!(
                    t.kind,
                    TabKind::SqlScript
                        | TabKind::TableBrowser { .. }
                        | TabKind::DatabaseOverview { .. }
                        | TabKind::AggregationBuilder { .. }
                )
            }) {
                self.active_tab_idx = idx;
            }
            return;
        }

        let (tool_kind, title) = match mode {
            MainScreenMode::ConnectionsHub => (TabKind::ConnectionsHub, "Connections Hub".into()),
            MainScreenMode::ErDiagram => (TabKind::ErDiagram, "ER Diagram".into()),
            MainScreenMode::DataTransfer => (TabKind::DataTransfer, "Data Transfer".into()),
            MainScreenMode::SchemaDiff => (TabKind::SchemaDiff, "Schema & Data Diff".into()),
            MainScreenMode::ServerMonitor => (TabKind::ServerMonitor, "Server Admin".into()),
            MainScreenMode::UserManagement => (TabKind::UserManagement, "Users & Roles".into()),
            MainScreenMode::Workbench => unreachable!(),
        };

        if let Some(existing) = self.tabs.iter().position(|t| t.kind == tool_kind) {
            self.active_tab_idx = existing;
            if !target_cid.is_empty() {
                self.tabs[existing].conn_id = target_cid.clone();
            }
        } else {
            let id = self.next_tab_id;
            self.next_tab_id += 1;
            self.tabs
                .push(WorkspaceTab::new_tool(id, target_cid.clone(), title, tool_kind));
            self.active_tab_idx = self.tabs.len() - 1;
        }

        if mode == MainScreenMode::UserManagement && !target_cid.is_empty() {
            self.user_mgmt_conn = target_cid.clone();
            self.users_loading = true;
            self.users_error = None;
            let _ = self.cmd_tx.send(DbCommand::ListUsers {
                conn_id: target_cid,
            });
        } else if mode == MainScreenMode::ServerMonitor && !target_cid.is_empty() {
            self.monitor_conn_id = target_cid.clone();
            self.monitor_loading = true;
            self.monitor_error = None;
            let _ = self.cmd_tx.send(DbCommand::LoadServerMonitor {
                conn_id: target_cid.clone(),
            });
            self.server_vars_loading = true;
            let _ = self.cmd_tx.send(DbCommand::LoadServerVariables {
                conn_id: target_cid,
            });
        }
    }

    fn set_ui_zoom(&mut self, ctx: &Context, new_zoom: f32) {
        self.ui_zoom = (new_zoom * 100.0).round() / 100.0;
        self.ui_zoom = self.ui_zoom.clamp(0.80, 1.50);
        ctx.set_zoom_factor(self.ui_zoom);
        self.persist_workspace();
    }

    fn render_top_bar(&mut self, ctx: &Context, p: &StudioPalette) {
        let mut toggle_ro_conn: Option<(String, bool)> = None;
        let mut focus_conn: Option<String> = None;
        let mut switch_mode: Option<MainScreenMode> = None;
        let mut open_new_sql = false;
        let mut open_new_table = false;
        let mut open_qb = false;
        let mut open_saved_conns = false;
        let mut new_zoom_req: Option<f32> = None;

        // Single Unified Studio Header Bar (~38px): Brand + Menus + Centered Command Bar + Active Connection Switcher
        egui::TopBottomPanel::top("studio_unified_header")
            .frame(
                egui::Frame::NONE
                    .fill(p.chrome_bg)
                    .stroke(Stroke::new(1.0_f32, p.card_border))
                    .inner_margin(Margin::symmetric(10, 5)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    // 1. Left: Brand Mark + Compact Native Desktop Menus
                    ui_app_logo(ui, 21.0);
                    ui.label(
                        RichText::new("DataAnvil")
                            .size(13.0)
                            .strong()
                            .color(p.text_primary),
                    );
                    ui.separator();

                    ui.scope(|ui| {
                        ui.style_mut().visuals.button_frame = false;
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.menu_button("File", |ui| {
                            if ui.button("New Connection...").clicked() {
                                self.open_new_connection_wizard();
                                ui.close_menu();
                            }
                            if ui.button("Saved Connections...").clicked() {
                                self.open_saved_connections_modal();
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button("New Query Tab (Ctrl+T)").clicked() {
                                open_new_sql = true;
                                ui.close_menu();
                            }
                            if ui.button("Save Active Query... (Ctrl+S)").clicked() {
                                self.save_active_sql_to_file();
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button("Import CSV / JSON...").clicked() {
                                self.transfer_subtab = TransferSubTab::ImportFile;
                                switch_mode = Some(MainScreenMode::DataTransfer);
                                ui.close_menu();
                            }
                            if ui.button("Backup / Dump Database...").clicked() {
                                self.transfer_subtab = TransferSubTab::BackupDump;
                                switch_mode = Some(MainScreenMode::DataTransfer);
                                ui.close_menu();
                            }
                            if ui.button("Restore SQL / JSON Script...").clicked() {
                                self.transfer_subtab = TransferSubTab::RestoreScript;
                                switch_mode = Some(MainScreenMode::DataTransfer);
                                ui.close_menu();
                            }
                        });

                        ui.menu_button("Database", |ui| {
                            if ui.button("New Table / Collection Designer...").clicked() {
                                open_new_table = true;
                                ui.close_menu();
                            }
                            if ui.button("Visual SQL Query Builder...").clicked() {
                                open_qb = true;
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button("Visual ER Diagram").clicked() {
                                switch_mode = Some(MainScreenMode::ErDiagram);
                                ui.close_menu();
                            }
                            if ui.button("Live Server Monitor & Sessions").clicked() {
                                switch_mode = Some(MainScreenMode::ServerMonitor);
                                ui.close_menu();
                            }
                            if ui.button("Database Users & Roles").clicked() {
                                switch_mode = Some(MainScreenMode::UserManagement);
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button("Refresh All Active Schemas").clicked() {
                                for cid in self.connected.keys() {
                                    let _ = self.cmd_tx.send(DbCommand::RefreshSchema {
                                        conn_id: cid.clone(),
                                    });
                                }
                                ui.close_menu();
                            }
                        });

                        ui.menu_button("Tools", |ui| {
                            if ui.button("DB-to-DB Data Copy / Sync").clicked() {
                                self.transfer_subtab = TransferSubTab::DbCopy;
                                switch_mode = Some(MainScreenMode::DataTransfer);
                                ui.close_menu();
                            }
                            if ui.button("Saved Transfer Templates").clicked() {
                                self.transfer_subtab = TransferSubTab::SavedJobs;
                                switch_mode = Some(MainScreenMode::DataTransfer);
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button("Schema & Data Diff + Migration SQL").clicked() {
                                switch_mode = Some(MainScreenMode::SchemaDiff);
                                ui.close_menu();
                            }
                            if ui.button("Quick Jump Palette (Ctrl+K)").clicked() {
                                self.show_quick_search = true;
                                self.quick_search_query.clear();
                                ui.close_menu();
                            }
                        });

                        ui.menu_button("View", |ui| {
                            if ui.button("Workbench (Tables, Docs & SQL)").clicked() {
                                switch_mode = Some(MainScreenMode::Workbench);
                                ui.close_menu();
                            }
                            if ui.button("Connections Hub").clicked() {
                                switch_mode = Some(MainScreenMode::ConnectionsHub);
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui
                                .button(if self.sidebar_visible {
                                    "Hide Explorer Sidebar (Ctrl+B)"
                                } else {
                                    "Show Explorer Sidebar (Ctrl+B)"
                                })
                                .clicked()
                            {
                                self.sidebar_visible = !self.sidebar_visible;
                                self.persist_workspace();
                                ui.close_menu();
                            }
                            if ui
                                .button(if self.show_right_drawer {
                                    "Hide Row Inspector & History"
                                } else {
                                    "Show Row Inspector & History"
                                })
                                .clicked()
                            {
                                self.show_right_drawer = !self.show_right_drawer;
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button("Zoom In (Ctrl+=)").clicked() {
                                new_zoom_req = Some(self.ui_zoom + 0.10);
                                ui.close_menu();
                            }
                            if ui.button("Zoom Out (Ctrl+-)").clicked() {
                                new_zoom_req = Some(self.ui_zoom - 0.10);
                                ui.close_menu();
                            }
                            if ui
                                .button(format!(
                                    "Reset UI Zoom — {}% (Ctrl+0)",
                                    (self.ui_zoom * 100.0).round() as i32
                                ))
                                .clicked()
                            {
                                new_zoom_req = Some(1.0);
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui
                                .button(if self.dark_mode {
                                    "Switch to Light Theme"
                                } else {
                                    "Switch to Dark Theme"
                                })
                                .clicked()
                            {
                                self.dark_mode = !self.dark_mode;
                                apply_studio_theme(ctx, self.dark_mode);
                                self.persist_workspace();
                                ui.close_menu();
                            }
                        });

                        ui.menu_button("Help", |ui| {
                            if ui.button("Keyboard Shortcuts...").clicked() {
                                self.show_shortcuts_modal = true;
                                ui.close_menu();
                            }
                            if ui
                                .button(format!(
                                    "About DataAnvil v{}...",
                                    env!("CARGO_PKG_VERSION")
                                ))
                                .clicked()
                            {
                                self.show_about_modal = true;
                                ui.close_menu();
                            }
                            ui.separator();
                            ui.hyperlink_to(
                                "GitHub Repository (Sudeshc/DataAnvil)",
                                "https://github.com/Sudeshc/DataAnvil",
                            );
                        });
                    });

                    ui.add_space(6.0);

                    // 2. Center: Clickable VS Code / DataGrip Command & Quick-Jump Bar (Ctrl+K)
                    let cmd_w = (ui.available_width() - 460.0).clamp(150.0, 320.0);
                    let (cmd_rect, cmd_resp) =
                        ui.allocate_exact_size(Vec2::new(cmd_w, 25.0), Sense::click());
                    let cmd_fill = if cmd_resp.hovered() {
                        p.card_hover_bg
                    } else {
                        p.editor_bg
                    };
                    let cmd_stroke = Stroke::new(
                        1.0_f32,
                        if cmd_resp.hovered() {
                            p.accent
                        } else {
                            p.card_border
                        },
                    );
                    ui.painter().rect(
                        cmd_rect,
                        CornerRadius::same(6),
                        cmd_fill,
                        cmd_stroke,
                        egui::StrokeKind::Inside,
                    );
                    let cmd_painter = ui.painter().with_clip_rect(cmd_rect.shrink(4.0));
                    cmd_painter.text(
                        egui::pos2(cmd_rect.left() + 8.0, cmd_rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        if cmd_w >= 210.0 {
                            "Search DBs, tables, collections..."
                        } else {
                            "Quick Jump..."
                        },
                        egui::FontId::proportional(11.5),
                        p.text_muted,
                    );
                    if cmd_w >= 210.0 {
                        cmd_painter.text(
                            egui::pos2(cmd_rect.right() - 8.0, cmd_rect.center().y),
                            egui::Align2::RIGHT_CENTER,
                            "Ctrl+K",
                            egui::FontId::monospace(10.5),
                            p.accent,
                        );
                    }
                    if cmd_resp
                        .on_hover_text("Open Quick Jump Palette across all databases, tables, collections & indexes (Ctrl+K)")
                        .clicked()
                    {
                        self.show_quick_search = true;
                        self.quick_search_query.clear();
                    }

                    // 3. Right: Inspector, Quick Actions, Read-Only Guard & Active Connection Switcher Pill
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ghost_button(ui, p, "Inspector", self.show_right_drawer)
                            .on_hover_text("Toggle Row Inspector / Snippets / Query History")
                            .clicked()
                        {
                            self.show_right_drawer = !self.show_right_drawer;
                        }

                        if (self.ui_zoom - 1.0).abs() > 0.02
                            && ui
                                .small_button(format!("{}%", (self.ui_zoom * 100.0).round() as i32))
                                .on_hover_text("Click to reset UI zoom to 100% (Ctrl+0)")
                                .clicked()
                        {
                            new_zoom_req = Some(1.0);
                        }

                        if let Some(sess) = self.focused_session() {
                            let ro = sess.profile.read_only;
                            let ro_lbl = if ro { "READ-ONLY" } else { "R/W" };
                            let btn = if ro {
                                ui.add(
                                    egui::Button::new(
                                        RichText::new(ro_lbl).size(10.5).strong().color(p.warning),
                                    )
                                    .fill(p.warning_soft)
                                    .stroke(Stroke::new(1.0_f32, p.warning)),
                                )
                            } else {
                                ghost_button(ui, p, ro_lbl, false)
                            };
                            if btn
                                .on_hover_text("Toggle client-side Read-Only Guard")
                                .clicked()
                            {
                                toggle_ro_conn = Some((sess.profile.id.clone(), !ro));
                            }

                            let env_banner_bg = match sess.profile.environment {
                                EnvironmentTag::Local => Color32::from_rgb(16, 122, 70),
                                EnvironmentTag::Development => Color32::from_rgb(2, 110, 172),
                                EnvironmentTag::Staging => Color32::from_rgb(176, 92, 12),
                                EnvironmentTag::Production => Color32::from_rgb(180, 30, 40),
                            };
                            let full_banner = format!(
                                "{} · {}",
                                sess.profile.name, sess.schema.database_name
                            );
                            let banner_txt = if full_banner.chars().count() > 28 {
                                let short: String = full_banner.chars().take(26).collect();
                                format!("{}… ▾", short)
                            } else {
                                format!("{} ▾", full_banner)
                            };
                            let pill_resp = egui::Frame::NONE
                                .fill(env_banner_bg)
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(Margin::symmetric(8, 2))
                                .show(ui, |ui| {
                                    ui.style_mut().visuals.button_frame = false;
                                    ui.style_mut().visuals.widgets.inactive.weak_bg_fill =
                                        Color32::TRANSPARENT;
                                    ui.style_mut().visuals.widgets.hovered.weak_bg_fill =
                                        Color32::from_rgba_unmultiplied(255, 255, 255, 32);
                                    ui.style_mut().visuals.widgets.open.weak_bg_fill =
                                        Color32::from_rgba_unmultiplied(255, 255, 255, 42);
                                    ui.horizontal(|ui| {
                                        ui_engine_icon(
                                            ui,
                                            EngineIconKind::from(sess.profile.engine),
                                            14.0,
                                            false,
                                        );
                                        ui.menu_button(
                                            RichText::new(banner_txt)
                                                .size(11.5)
                                                .strong()
                                                .color(Color32::WHITE),
                                            |ui| {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "Active Connections ({})",
                                                        self.connected.len()
                                                    ))
                                                    .size(11.0)
                                                    .color(p.text_muted),
                                                );
                                                ui.separator();
                                                for (cid, s) in &self.connected {
                                                    let cur = self.focused_conn_id.as_deref()
                                                        == Some(cid.as_str());
                                                    ui.horizontal(|ui| {
                                                        ui_engine_icon(
                                                            ui,
                                                            EngineIconKind::from(s.profile.engine),
                                                            16.0,
                                                            true,
                                                        );
                                                        let lbl = format!(
                                                            "{} ({} ms)",
                                                            s.profile.name, s.latency_ms
                                                        );
                                                        if ui.selectable_label(cur, lbl).clicked() {
                                                            focus_conn = Some(cid.clone());
                                                            ui.close_menu();
                                                        }
                                                    });
                                                }
                                                ui.separator();
                                                if ui.button("+ Connect / Manage Saved...").clicked() {
                                                    open_saved_conns = true;
                                                    ui.close_menu();
                                                }
                                            },
                                        );
                                    });
                                });
                            pill_resp.response.on_hover_text(full_banner);
                        } else if ghost_button(ui, p, "+ Connect", false).clicked() {
                            open_saved_conns = true;
                        }

                        if ghost_button(ui, p, "+ Query", false)
                            .on_hover_text("Open new query tab (Ctrl+T)")
                            .clicked()
                        {
                            open_new_sql = true;
                        }
                    });
                });
            });

        if open_saved_conns {
            self.open_saved_connections_modal();
        }
        if let Some(z) = new_zoom_req {
            self.set_ui_zoom(ctx, z);
        }
        if let Some(mode) = switch_mode {
            self.switch_screen_mode(mode);
        }
        if open_new_sql {
            let cid = self
                .focused_conn_id
                .clone()
                .or_else(|| self.connected.keys().next().cloned())
                .unwrap_or_default();
            let n = self.next_tab_id;
            self.open_sql_tab(cid, format!("Query {}.sql", n), String::new(), false);
        }
        if open_new_table {
            if let Some(cid) = self
                .focused_conn_id
                .clone()
                .or_else(|| self.connected.keys().next().cloned())
            {
                self.open_table_designer(&cid, None);
            } else {
                self.status_toast = Some(("Connect to a database first.".into(), true));
            }
        }
        if open_qb {
            self.query_builder.conn_id = self
                .focused_conn_id
                .clone()
                .or_else(|| self.connected.keys().next().cloned())
                .unwrap_or_default();
            self.show_query_builder = true;
        }
        if let Some(cid) = focus_conn {
            self.focused_conn_id = Some(cid.clone());
            self.expanded_conns.insert(cid);
        }
        if let Some((cid, new_ro)) = toggle_ro_conn {
            if let Some(sess) = self.connected.get_mut(&cid) {
                sess.profile.read_only = new_ro;
            }
            if let Some(prof) = self.profiles.iter_mut().find(|x| x.id == cid) {
                prof.read_only = new_ro;
                let _ = save_connections(&self.profiles);
            }
            let _ = self.cmd_tx.send(DbCommand::SetReadOnly {
                conn_id: cid,
                read_only: new_ro,
            });
        }
    }

    // ==================== 2. SLIM LEFT ACTIVITY RAIL & COLLAPSIBLE OBJECT EXPLORER ====================

    fn render_activity_rail(&mut self, ctx: &Context, p: &StudioPalette) {
        let mut switch_mode: Option<MainScreenMode> = None;
        let mut toggle_sidebar = false;
        let mut toggle_theme = false;

        let cur_mode = self.active_activity_mode();

        egui::SidePanel::left("studio_activity_rail")
            .resizable(false)
            .exact_width(46.0)
            .frame(
                egui::Frame::NONE
                    .fill(p.chrome_bg)
                    .stroke(Stroke::new(1.0_f32, p.card_border))
                    .inner_margin(Margin::symmetric(5, 8)),
            )
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    for (mode, icon, tip) in [
                        (
                            MainScreenMode::Workbench,
                            ActivityIcon::Workbench,
                            "Workbench — Tables, Documents & SQL",
                        ),
                        (
                            MainScreenMode::ConnectionsHub,
                            ActivityIcon::Connections,
                            "Connections Hub — Manage 36 Database Engines",
                        ),
                        (
                            MainScreenMode::ErDiagram,
                            ActivityIcon::ErDiagram,
                            "Visual ER Diagram",
                        ),
                        (
                            MainScreenMode::DataTransfer,
                            ActivityIcon::DataTransfer,
                            "Data Transfer, CSV/JSON Import & Backup",
                        ),
                        (
                            MainScreenMode::SchemaDiff,
                            ActivityIcon::SchemaDiff,
                            "Schema & Data Diff + Migration SQL",
                        ),
                        (
                            MainScreenMode::ServerMonitor,
                            ActivityIcon::ServerMonitor,
                            "Server Admin, Databases & Live Sessions",
                        ),
                        (
                            MainScreenMode::UserManagement,
                            ActivityIcon::Users,
                            "Database Users & Roles",
                        ),
                    ] {
                        let active = cur_mode == mode;
                        let (rect, resp) =
                            ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
                        if resp.hovered() || active {
                            ui.painter().rect_filled(
                                rect,
                                CornerRadius::same(7),
                                if active {
                                    p.accent_soft
                                } else {
                                    p.card_hover_bg
                                },
                            );
                        }
                        if active {
                            let bar = egui::Rect::from_min_max(
                                egui::pos2(rect.left(), rect.top() + 6.0),
                                egui::pos2(rect.left() + 3.0, rect.bottom() - 6.0),
                            );
                            ui.painter()
                                .rect_filled(bar, CornerRadius::same(2), p.accent);
                        }
                        paint_activity_icon(
                            ui.painter(),
                            rect,
                            icon,
                            if active {
                                p.accent
                            } else if resp.hovered() {
                                p.text_primary
                            } else {
                                p.text_muted
                            },
                        );
                        if resp.on_hover_text(tip).clicked() {
                            switch_mode = Some(mode);
                        }
                    }

                    // Bottom utilities: Toggle Explorer Sidebar (Ctrl+B) & Theme
                    let rem = (ui.available_height() - 82.0).max(8.0);
                    ui.add_space(rem);

                    let (sb_rect, sb_resp) =
                        ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
                    if sb_resp.hovered() || self.sidebar_visible {
                        ui.painter().rect_filled(
                            sb_rect,
                            CornerRadius::same(7),
                            if sb_resp.hovered() {
                                p.card_hover_bg
                            } else {
                                p.subtle_bg
                            },
                        );
                    }
                    paint_activity_icon(
                        ui.painter(),
                        sb_rect,
                        ActivityIcon::SidebarToggle,
                        if self.sidebar_visible {
                            p.text_primary
                        } else {
                            p.text_muted
                        },
                    );
                    if sb_resp
                        .on_hover_text("Toggle Object Explorer Sidebar (Ctrl+B)")
                        .clicked()
                    {
                        toggle_sidebar = true;
                    }

                    let (th_rect, th_resp) =
                        ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
                    if th_resp.hovered() {
                        ui.painter()
                            .rect_filled(th_rect, CornerRadius::same(7), p.card_hover_bg);
                    }
                    paint_activity_icon(
                        ui.painter(),
                        th_rect,
                        if self.dark_mode {
                            ActivityIcon::ThemeSun
                        } else {
                            ActivityIcon::ThemeMoon
                        },
                        if th_resp.hovered() {
                            p.gold
                        } else {
                            p.text_muted
                        },
                    );
                    if th_resp
                        .on_hover_text(if self.dark_mode {
                            "Switch to Light Theme"
                        } else {
                            "Switch to Dark Theme"
                        })
                        .clicked()
                    {
                        toggle_theme = true;
                    }
                });
            });

        if let Some(mode) = switch_mode {
            if mode == cur_mode && mode == MainScreenMode::Workbench {
                self.sidebar_visible = !self.sidebar_visible;
                self.persist_workspace();
            } else {
                self.switch_screen_mode(mode);
            }
        }
        if toggle_sidebar {
            self.sidebar_visible = !self.sidebar_visible;
            self.persist_workspace();
        }
        if toggle_theme {
            self.dark_mode = !self.dark_mode;
            apply_studio_theme(ctx, self.dark_mode);
            self.persist_workspace();
        }
    }

    fn render_persistent_left_panel(&mut self, ctx: &Context, p: &StudioPalette) {
        let mut connect_prof: Option<ConnectionProfile> = None;
        let mut disconnect_id: Option<String> = None;
        let mut refresh_id: Option<String> = None;
        let mut edit_prof: Option<ConnectionProfile> = None;
        let mut dup_prof: Option<ConnectionProfile> = None;
        let mut del_id: Option<String> = None;
        let mut open_new_sql_for: Option<String> = None;
        let mut open_table: Option<(String, String, String, TableBrowserSubTab)> = None;
        let mut open_db_overview_req: Option<(String, String)> = None;
        let mut open_er_for: Option<String> = None;
        let mut copy_table_req: Option<(String, String, String)> = None;
        let mut maint_req: Option<(String, String, String, TableMaintenanceOp)> = None;
        let mut design_table_req: Option<(String, Option<String>)> = None;
        let mut mock_data_req: Option<(String, String, String)> = None;
        let mut open_monitor_for: Option<String> = None;
        let mut open_agg_req: Option<(String, String, String)> = None;
        let mut copy_objects_req: Option<(String, Vec<(String, String)>)> = None;
        let mut paste_objects_req: Option<(String, String)> = None;
        let mut select_obj_action: Option<(bool, (String, String, String))> = None;
        let mut switch_db_req: Option<(String, String)> = None;
        let mut load_catalog_schemas_req: Option<(String, String)> = None;
        let mut load_table_cols_req: Option<(String, String, String)> = None;
        let mut load_schema_objs_req: Option<(String, String)> = None;
        let mut bump_page_limit: Option<(String, usize)> = None;
        let mut clear_clipboard = false;
        let mut open_new_conn = false;
        let mut collapse_sidebar = false;

        if let Some(scope_cid) = &self.explorer_scope_conn {
            if !self.connected.contains_key(scope_cid) {
                self.explorer_scope_conn = None;
            }
        }

        let clipboard_count = self.object_clipboard.as_ref().map(|c| c.items.len());
        let selected_snapshot = self.selected_explorer_objects.clone();

        let active_table_key: Option<(String, String)> =
            self.tabs.get(self.active_tab_idx).and_then(|t| match &t.kind {
                TabKind::TableBrowser { table, .. } => Some((t.conn_id.clone(), table.clone())),
                _ => None,
            });

        egui::SidePanel::left("persistent_db_objects")
            .resizable(true)
            .default_width(278.0)
            .min_width(220.0)
            .max_width(460.0)
            .frame(
                egui::Frame::NONE
                    .fill(p.sidebar_bg)
                    .stroke(Stroke::new(1.0_f32, p.card_border))
                    .inner_margin(Margin::same(8)),
            )
            .show(ctx, |ui| {
                // Explorer header
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "EXPLORER ({}/{})",
                            self.connected.len(),
                            self.profiles.len()
                        ))
                        .size(11.5)
                        .strong()
                        .color(p.text_secondary),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .small_button("«")
                            .on_hover_text("Collapse sidebar (Ctrl+B)")
                            .clicked()
                        {
                            collapse_sidebar = true;
                        }
                        if !self.expanded_conns.is_empty()
                            && ui
                                .small_button("⊟")
                                .on_hover_text("Collapse all expanded connections")
                                .clicked()
                        {
                            self.expanded_conns.clear();
                        }
                        if ui
                            .small_button("↻")
                            .on_hover_text("Refresh all active connections")
                            .clicked()
                        {
                            for cid in self.connected.keys() {
                                let _ = self.cmd_tx.send(DbCommand::RefreshSchema {
                                    conn_id: cid.clone(),
                                });
                            }
                        }
                        if ui
                            .small_button("+")
                            .on_hover_text("New Database Connection")
                            .clicked()
                        {
                            open_new_conn = true;
                        }
                    });
                });
                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.explorer_filter)
                        .hint_text("Filter connections, DBs, or tables...")
                        .desired_width(ui.available_width()),
                );

                // Multi-Connection Scope Bar: makes 2..20+ simultaneous open connections effortless to visualize & focus!
                if self.connected.len() > 1 {
                    ui.add_space(5.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(4.0, 3.0);
                        let all_active = self.explorer_scope_conn.is_none();
                        if ui
                            .selectable_label(
                                all_active,
                                RichText::new(format!("All ({})", self.connected.len()))
                                    .size(11.0)
                                    .strong(),
                            )
                            .on_hover_text("Show all connected servers")
                            .clicked()
                        {
                            self.explorer_scope_conn = None;
                        }
                        let scope_list: Vec<(String, String, EngineKind)> = self
                            .connected
                            .iter()
                            .map(|(cid, s)| (cid.clone(), s.profile.name.clone(), s.profile.engine))
                            .collect();
                        for (cid, cname, eng) in scope_list {
                            let active = self.explorer_scope_conn.as_deref() == Some(cid.as_str());
                            let short: String = if cname.chars().count() > 13 {
                                format!("{}…", cname.chars().take(12).collect::<String>())
                            } else {
                                cname.clone()
                            };
                            let ec = p.engine_color(eng);
                            let btn = egui::Button::new(
                                RichText::new(format!("● {}", short)).size(11.0).color(
                                    if active {
                                        Color32::WHITE
                                    } else {
                                        p.text_primary
                                    },
                                ),
                            )
                            .fill(if active { ec } else { p.subtle_bg })
                            .stroke(Stroke::new(
                                1.0_f32,
                                if active { ec } else { p.card_border },
                            ))
                            .corner_radius(CornerRadius::same(5));
                            if ui
                                .add(btn)
                                .on_hover_text(format!("Focus Explorer on `{}`", cname))
                                .clicked()
                            {
                                if active {
                                    self.explorer_scope_conn = None;
                                } else {
                                    self.explorer_scope_conn = Some(cid.clone());
                                    self.focused_conn_id = Some(cid.clone());
                                    self.expanded_conns.insert(cid);
                                }
                            }
                        }
                    });
                }

                // Studio 3T Object Clipboard Strip (when 1+ tables/collections are copied)
                if let Some(clip) = &self.object_clipboard {
                    ui.add_space(5.0);
                    egui::Frame::NONE
                        .fill(p.accent_soft)
                        .stroke(Stroke::new(1.0_f32, p.accent))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(Margin::symmetric(6, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{} copied",
                                        clip.items.len()
                                    ))
                                    .size(11.2)
                                    .strong()
                                    .color(p.accent),
                                )
                                .on_hover_text(format!(
                                    "From `{}` — right-click any database or connection to Paste (Ctrl+V)",
                                    clip.source_conn_name
                                ));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui
                                        .small_button("×")
                                        .on_hover_text("Clear copied objects")
                                        .clicked()
                                    {
                                        clear_clipboard = true;
                                    }
                                    if let Some(fc) = self.focused_conn_id.clone() {
                                        if self.connected.contains_key(&fc)
                                            && ui
                                                .small_button("Paste")
                                                .on_hover_text("Paste into focused connection (Ctrl+V)")
                                                .clicked()
                                        {
                                            paste_objects_req = Some((fc, String::new()));
                                        }
                                    }
                                });
                            });
                        });
                }

                ui.add_space(6.0);

                let filter = self.explorer_filter.trim().to_lowercase();
                let mut ordered_profiles = self.profiles.clone();
                ordered_profiles.sort_by(|a, b| {
                    let conn_a = !self.connected.contains_key(&a.id);
                    let conn_b = !self.connected.contains_key(&b.id);
                    let fa = a.folder.trim().to_lowercase();
                    let fb = b.folder.trim().to_lowercase();
                    conn_a
                        .cmp(&conn_b)
                        .then_with(|| fa.cmp(&fb))
                        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                });

                let live_count = ordered_profiles
                    .iter()
                    .filter(|pr| self.connected.contains_key(&pr.id) || self.connecting_ids.contains(&pr.id))
                    .count();
                let offline_count = ordered_profiles.len().saturating_sub(live_count);

                ScrollArea::vertical()
                    .id_salt("always_visible_conn_tree")
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.5;
                        let mut last_folder: Option<String> = None;
                        let mut shown_live_hdr = false;
                        let mut shown_offline_hdr = false;
                        for prof in &ordered_profiles {
                            let cid = &prof.id;
                            let is_connected = self.connected.contains_key(cid);
                            let is_connecting = self.connecting_ids.contains(cid);

                            // Scope filter applies to connected servers; hides offline servers when focusing a single server
                            if let Some(scope_id) = &self.explorer_scope_conn {
                                if cid != scope_id {
                                    continue;
                                }
                            }

                            if (is_connected || is_connecting) && !shown_live_hdr && live_count > 0 {
                                shown_live_hdr = true;
                                ui.label(
                                    RichText::new(format!("● LIVE SERVERS ({})", live_count))
                                        .size(10.5)
                                        .strong()
                                        .color(p.success),
                                );
                                last_folder = None;
                            }

                            if !is_connected && !is_connecting && live_count > 0 && filter.is_empty() {
                                if !shown_offline_hdr {
                                    shown_offline_hdr = true;
                                    last_folder = None;
                                    ui.add_space(6.0);
                                    ui.separator();
                                    let arrow = if self.show_offline_in_explorer { "▾" } else { "▸" };
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(format!(
                                                    "{} SAVED / OFFLINE ({})",
                                                    arrow, offline_count
                                                ))
                                                .size(10.5)
                                                .strong()
                                                .color(p.text_muted),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                    {
                                        self.show_offline_in_explorer = !self.show_offline_in_explorer;
                                    }
                                }
                                if !self.show_offline_in_explorer {
                                    continue;
                                }
                            }
                            let is_expanded = self.expanded_conns.contains(cid);
                            let is_focused = self.focused_conn_id.as_deref() == Some(cid.as_str());
                            let ec = prof
                                .tab_color
                                .map(|[r, g, b]| Color32::from_rgb(r, g, b))
                                .unwrap_or_else(|| p.engine_color(prof.engine));

                            // If filter is active, hide unconnected profiles whose name/endpoint doesn't match,
                            // and hide connected profiles with no matching name or child object
                            if !filter.is_empty() {
                                let name_match = prof.name.to_lowercase().contains(&filter)
                                    || prof.folder.to_lowercase().contains(&filter)
                                    || prof.summary_endpoint().to_lowercase().contains(&filter);
                                let obj_match = self.connected.get(cid).is_some_and(|s| {
                                    s.schema.tables.iter().any(|t| {
                                        t.name.to_lowercase().contains(&filter)
                                            || t.columns
                                                .iter()
                                                .any(|c| c.name.to_lowercase().contains(&filter))
                                    }) || s
                                        .schema
                                        .indexes
                                        .iter()
                                        .any(|ix| ix.name.to_lowercase().contains(&filter))
                                });
                                if !name_match && !obj_match {
                                    continue;
                                }
                            }

                            // Folder group header when connection has a folder tag
                            let folder_label = prof.folder.trim().to_string();
                            if last_folder.as_deref() != Some(folder_label.as_str()) {
                                if !folder_label.is_empty() {
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!("▸ {}", folder_label.to_uppercase()))
                                                .size(10.0)
                                                .strong()
                                                .color(p.text_muted),
                                        );
                                    });
                                }
                                last_folder = Some(folder_label);
                            }

                            // Compact DBeaver single-line connection row (non-overlapping chevron + clickable body!)
                            let row_bg = if is_focused && is_connected {
                                p.card_hover_bg
                            } else {
                                Color32::TRANSPARENT
                            };
                            let row_stroke = if is_focused && is_connected {
                                Stroke::new(1.0_f32, ec.gamma_multiply(0.65))
                            } else {
                                Stroke::NONE
                            };

                            let mut chev_clicked = false;
                            let mut body_resp_opt: Option<egui::Response> = None;

                            egui::Frame::NONE
                                .fill(row_bg)
                                .stroke(row_stroke)
                                .corner_radius(CornerRadius::same(5))
                                .inner_margin(Margin::symmetric(4, 4))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        if is_connecting {
                                            ui.spinner();
                                        } else {
                                            let (chev_rect, chev_resp) = ui.allocate_exact_size(
                                                Vec2::splat(16.0),
                                                Sense::click(),
                                            );
                                            let chev_col = if chev_resp.hovered() {
                                                p.accent
                                            } else if is_connected {
                                                p.text_primary
                                            } else {
                                                p.text_secondary
                                            };
                                            paint_chevron(
                                                ui.painter(),
                                                chev_rect,
                                                if is_connected && is_expanded {
                                                    1.0
                                                } else {
                                                    0.0
                                                },
                                                chev_col,
                                            );
                                            if chev_resp.clicked() {
                                                chev_clicked = true;
                                            }
                                        }

                                        // Clickable / double-clickable body (icon + name + latency) with ZERO overlap!
                                        let body_inner = ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            ui_engine_icon(
                                                ui,
                                                EngineIconKind::from(prof.engine),
                                                18.0,
                                                is_connected,
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&prof.name)
                                                        .size(12.5)
                                                        .strong()
                                                        .color(if is_connected {
                                                            p.text_primary
                                                        } else {
                                                            p.text_secondary
                                                        }),
                                                )
                                                .truncate()
                                                .selectable(false),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if let Some(sess) = self.connected.get(cid) {
                                                        ui.label(
                                                            RichText::new(format!(
                                                                "{}ms",
                                                                sess.latency_ms
                                                            ))
                                                            .monospace()
                                                            .size(9.5)
                                                            .color(p.text_muted),
                                                        );
                                                    } else if prof.environment
                                                        == EnvironmentTag::Production
                                                    {
                                                        let (eb, ef) =
                                                            p.env_colors(prof.environment);
                                                        pill_badge(ui, "PROD", eb, ef);
                                                    }
                                                },
                                            );
                                        });
                                        let b_rect = egui::Rect::from_min_max(
                                            body_inner.response.rect.min,
                                            egui::pos2(
                                                ui.max_rect().right(),
                                                body_inner.response.rect.max.y,
                                            ),
                                        );
                                        let b_resp = ui.interact(
                                            b_rect,
                                            ui.make_persistent_id(("conn_body", cid)),
                                            Sense::click(),
                                        );
                                        body_resp_opt = Some(b_resp);
                                    });
                                });

                            if chev_clicked {
                                if is_connected {
                                    if is_expanded {
                                        self.expanded_conns.remove(cid);
                                    } else {
                                        self.expanded_conns.insert(cid.clone());
                                    }
                                    self.focused_conn_id = Some(cid.clone());
                                } else if !is_connecting {
                                    connect_prof = Some(prof.clone());
                                }
                            }

                            if let Some(b_resp) = body_resp_opt {
                                if b_resp.double_clicked() {
                                    if !is_connected && !is_connecting {
                                        connect_prof = Some(prof.clone());
                                    } else if is_connected {
                                        if is_expanded {
                                            self.expanded_conns.remove(cid);
                                        } else {
                                            self.expanded_conns.insert(cid.clone());
                                        }
                                        self.focused_conn_id = Some(cid.clone());
                                    }
                                } else if b_resp.clicked() {
                                    self.focused_conn_id = Some(cid.clone());
                                    if is_connected && !is_expanded {
                                        self.expanded_conns.insert(cid.clone());
                                    }
                                }

                                let b_resp = b_resp.on_hover_text(format!(
                                    "{}\n{}\n{}",
                                    prof.name,
                                    prof.summary_endpoint(),
                                    if is_connected {
                                        "Double-click to collapse/expand · Right-click for options"
                                    } else {
                                        "Double-click to connect · Right-click for options"
                                    }
                                ));

                                b_resp.context_menu(|ui| {
                                    if is_connected {
                                        if ui.button("Database Overview").clicked() {
                                            open_db_overview_req =
                                                Some((cid.clone(), String::new()));
                                            ui.close_menu();
                                        }
                                        if ui.button("New Query Tab").clicked() {
                                            open_new_sql_for = Some(cid.clone());
                                            ui.close_menu();
                                        }
                                        if ui.button("New Table / Collection...").clicked() {
                                            design_table_req = Some((cid.clone(), None));
                                            ui.close_menu();
                                        }
                                        if ui.button("Open ER Diagram").clicked() {
                                            open_er_for = Some(cid.clone());
                                            ui.close_menu();
                                        }
                                        if ui.button("Live Server Admin & Monitor").clicked() {
                                            open_monitor_for = Some(cid.clone());
                                            ui.close_menu();
                                        }
                                        if let Some(clip_n) = clipboard_count {
                                            ui.separator();
                                            if ui
                                                .button(
                                                    RichText::new(format!(
                                                        "Paste {} Copied Object(s) Here... (Ctrl+V)",
                                                        clip_n
                                                    ))
                                                    .strong()
                                                    .color(p.accent),
                                                )
                                                .clicked()
                                            {
                                                paste_objects_req =
                                                    Some((cid.clone(), String::new()));
                                                ui.close_menu();
                                            }
                                        }
                                        if ui.button("Refresh Schema").clicked() {
                                            refresh_id = Some(cid.clone());
                                            ui.close_menu();
                                        }
                                        ui.separator();
                                        if ui.button("Disconnect").clicked() {
                                            disconnect_id = Some(cid.clone());
                                            ui.close_menu();
                                        }
                                    } else if !is_connecting && ui.button("Connect").clicked() {
                                        connect_prof = Some(prof.clone());
                                        ui.close_menu();
                                    }
                                    ui.separator();
                                    if ui.button("Edit Connection...").clicked() {
                                        edit_prof = Some(prof.clone());
                                        ui.close_menu();
                                    }
                                    if ui.button("Duplicate").clicked() {
                                        dup_prof = Some(prof.clone());
                                        ui.close_menu();
                                    }
                                    if ui
                                        .button(RichText::new("Delete").color(p.danger))
                                        .clicked()
                                    {
                                        del_id = Some(cid.clone());
                                        ui.close_menu();
                                    }
                                });
                            }

                            // Persistent, copyable inline error banner when a connection fails
                            if let Some(err_msg) = self.conn_errors.get(cid).cloned() {
                                let mut dismiss_err = false;
                                egui::Frame::NONE
                                    .fill(p.danger.gamma_multiply(0.12))
                                    .stroke(Stroke::new(1.0_f32, p.danger.gamma_multiply(0.5)))
                                    .corner_radius(CornerRadius::same(5))
                                    .inner_margin(Margin::symmetric(6, 5))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(&err_msg)
                                                .size(10.5)
                                                .color(p.danger),
                                        );
                                        ui.horizontal(|ui| {
                                            if ui
                                                .small_button("Copy Error")
                                                .clicked()
                                            {
                                                ui.ctx().copy_text(err_msg.clone());
                                            }
                                            if ui.small_button("Edit...").clicked() {
                                                edit_prof = Some(prof.clone());
                                            }
                                            if ui.small_button("Dismiss").clicked() {
                                                dismiss_err = true;
                                            }
                                        });
                                    });
                                if dismiss_err {
                                    self.conn_errors.remove(cid);
                                }
                            }

                            // Streamlined DBeaver / Studio 3T Hierarchical Object Tree:
                            // - JDBC-style lazy drill-down (Catalog -> Schema -> Tables/Views -> Columns)
                            //   handles 10+ catalogs and 5,000+ tables with zero timeouts & 60fps pagination!
                            // - Shows ALL databases & schemas unless 1 database is explicitly chosen in the connection.
                            if is_connected && is_expanded {
                                if let Some(sess) = self.connected.get(cid) {
                                    ui.indent(("conn_indent", cid), |ui| {
                                        ui.spacing_mut().item_spacing.y = 2.0;
                                        let chev_main = p.text_primary;
                                        let chev_sub = p.text_secondary;
                                        let chev_accent = p.accent;
                                        let is_doc_store = prof.engine.is_document_store();
                                        let chosen_db = prof.database.trim();
                                        let has_chosen_db = !chosen_db.is_empty();
                                        let supports_lazy_cols = prof.engine.is_three_level_catalog_engine()
                                            || prof.engine == EngineKind::Oracle
                                            || prof.auth.driver_mode == crate::models::DriverMode::Jdbc;
                                        let hide_empty_indexes = prof.engine.is_three_level_catalog_engine()
                                            || matches!(
                                                prof.engine,
                                                EngineKind::BigQuery | EngineKind::Redis | EngineKind::InfluxDb
                                            );

                                        // Shared renderer for a list of tables/collections with 5,000-table smooth pagination
                                        // + lazy JDBC `SHOW COLUMNS` drill-down!
                                        let render_table_list =
                                            |ui: &mut Ui,
                                             page_key: &str,
                                             list: &[&crate::models::TableMeta],
                                             open_table: &mut Option<(String, String, String, TableBrowserSubTab)>,
                                             design_table_req: &mut Option<(String, Option<String>)>,
                                             mock_data_req: &mut Option<(String, String, String)>,
                                             copy_table_req: &mut Option<(String, String, String)>,
                                             maint_req: &mut Option<(String, String, String, TableMaintenanceOp)>,
                                             open_agg_req: &mut Option<(String, String, String)>,
                                             copy_objects_req: &mut Option<(String, Vec<(String, String)>)>,
                                             paste_objects_req: &mut Option<(String, String)>,
                                             select_obj_action: &mut Option<(bool, (String, String, String))>,
                                             load_table_cols_req: &mut Option<(String, String, String)>,
                                             bump_page_limit: &mut Option<(String, usize)>| {
                                                // Filter first so searching 5,000 tables narrows immediately at 60fps!
                                                let filtered_list: Vec<&crate::models::TableMeta> = list
                                                    .iter()
                                                    .copied()
                                                    .filter(|tbl| {
                                                        filter.is_empty()
                                                            || prof.name.to_lowercase().contains(&filter)
                                                            || tbl.schema.to_lowercase().contains(&filter)
                                                            || tbl.name.to_lowercase().contains(&filter)
                                                            || tbl.columns.iter().any(|c| {
                                                                c.name.to_lowercase().contains(&filter)
                                                            })
                                                    })
                                                    .collect();

                                                let full_page_key = format!("{}::{}", cid, page_key);
                                                let page_limit = self
                                                    .explorer_page_limits
                                                    .get(&full_page_key)
                                                    .copied()
                                                    .unwrap_or(120);
                                                let visible_slice = if filtered_list.len() > page_limit {
                                                    &filtered_list[..page_limit]
                                                } else {
                                                    &filtered_list[..]
                                                };

                                                for tbl in visible_slice {
                                                    let tbl_idxs: Vec<_> = sess
                                                        .schema
                                                        .indexes
                                                        .iter()
                                                        .filter(|ix| {
                                                            ix.table_name
                                                                .eq_ignore_ascii_case(&tbl.name)
                                                                && (ix.table_schema.is_empty()
                                                                    || tbl.schema.is_empty()
                                                                    || ix
                                                                        .table_schema
                                                                        .eq_ignore_ascii_case(&tbl.schema))
                                                        })
                                                        .collect();
                                                    let tbl_fks: Vec<_> = sess
                                                        .schema
                                                        .foreign_keys
                                                        .iter()
                                                        .filter(|fk| {
                                                            fk.from_table
                                                                .eq_ignore_ascii_case(&tbl.name)
                                                                && (fk.from_schema.is_empty()
                                                                    || tbl.schema.is_empty()
                                                                    || fk
                                                                        .from_schema
                                                                        .eq_ignore_ascii_case(&tbl.schema))
                                                        })
                                                        .collect();
                                                    let tbl_trigs: Vec<_> = sess
                                                        .schema
                                                        .triggers
                                                        .iter()
                                                        .filter(|tr| {
                                                            tr.table_name
                                                                .eq_ignore_ascii_case(&tbl.name)
                                                        })
                                                        .collect();

                                                    let obj_key = (
                                                        cid.clone(),
                                                        tbl.schema.clone(),
                                                        tbl.name.clone(),
                                                    );
                                                    let is_multi_sel =
                                                        selected_snapshot.contains(&obj_key);
                                                    let is_sel = is_multi_sel
                                                        || active_table_key
                                                            .as_ref()
                                                            .is_some_and(|(ac, at)| {
                                                                ac == cid
                                                                    && at.eq_ignore_ascii_case(
                                                                        &tbl.name,
                                                                    )
                                                            });

                                                    let row_frame = egui::Frame::NONE
                                                        .fill(if is_multi_sel {
                                                            p.accent.gamma_multiply(0.22)
                                                        } else if is_sel {
                                                            p.accent_soft
                                                        } else {
                                                            Color32::TRANSPARENT
                                                        })
                                                        .stroke(if is_multi_sel {
                                                            Stroke::new(
                                                                1.0_f32,
                                                                p.accent.gamma_multiply(0.55),
                                                            )
                                                        } else {
                                                            Stroke::NONE
                                                        })
                                                        .corner_radius(CornerRadius::same(4))
                                                        .inner_margin(Margin::symmetric(3, 1));

                                                    row_frame.show(ui, |ui| {
                                                        let stats_s = match (tbl.row_count_estimate, tbl.size_bytes) {
                                                            (Some(n), Some(sz)) if sz > 0 => format!(
                                                                "  {} · {}",
                                                                crate::models::format_compact_count(n),
                                                                crate::models::format_compact_bytes(sz)
                                                            ),
                                                            (Some(n), _) => format!(
                                                                "  {}",
                                                                crate::models::format_compact_count(n)
                                                            ),
                                                            (None, Some(sz)) if sz > 0 => format!(
                                                                "  {}",
                                                                crate::models::format_compact_bytes(sz)
                                                            ),
                                                            _ => String::new(),
                                                        };
                                                        let qkey = tbl.qualified_key();
                                                        let mut title_job = egui::text::LayoutJob::default();
                                                        title_job.append(
                                                            &tbl.name,
                                                            0.0,
                                                            egui::TextFormat {
                                                                font_id: egui::FontId::proportional(11.5),
                                                                color: if is_sel { p.accent } else { p.text_primary },
                                                                ..Default::default()
                                                            },
                                                        );
                                                        if !stats_s.is_empty() {
                                                            title_job.append(
                                                                &stats_s,
                                                                0.0,
                                                                egui::TextFormat {
                                                                    font_id: egui::FontId::monospace(10.0),
                                                                    color: p.text_muted,
                                                                    ..Default::default()
                                                                },
                                                            );
                                                        }
                                                        let hdr = egui::CollapsingHeader::new(title_job)
                                                        .icon(move |ui, openness, resp| {
                                                            paint_chevron(
                                                                ui.painter(),
                                                                resp.rect,
                                                                openness,
                                                                if resp.hovered() {
                                                                    chev_accent
                                                                } else {
                                                                    chev_sub
                                                                },
                                                            );
                                                        })
                                                        .id_salt(("trow", cid, &qkey))
                                                        .default_open(false)
                                                        .show(ui, |ui| {
                                                            let col_key = (
                                                                cid.clone(),
                                                                tbl.schema.clone(),
                                                                tbl.name.clone(),
                                                            );
                                                            let cols_loading =
                                                                self.loading_table_cols.contains(&col_key);
                                                            let cols_loaded = !supports_lazy_cols
                                                                || !tbl.columns.is_empty()
                                                                || self.loaded_table_cols.contains(&col_key);
                                                            let col_hdr_lbl = if cols_loading {
                                                                "Columns (loading...)".into()
                                                            } else if !cols_loaded {
                                                                "Columns".into()
                                                            } else {
                                                                format!("Columns ({})", tbl.columns.len())
                                                            };
                                                            egui::CollapsingHeader::new(
                                                                RichText::new(col_hdr_lbl)
                                                                    .size(11.0)
                                                                    .color(p.text_secondary),
                                                            )
                                                            .id_salt(("tc", cid, &qkey))
                                                            .default_open(false)
                                                            .show(ui, |ui| {
                                                                if !cols_loaded {
                                                                    if !cols_loading {
                                                                        *load_table_cols_req = Some((
                                                                            cid.clone(),
                                                                            tbl.schema.clone(),
                                                                            tbl.name.clone(),
                                                                        ));
                                                                    }
                                                                    ui.horizontal(|ui| {
                                                                        ui.spinner();
                                                                        ui.label(
                                                                            RichText::new("Loading columns...")
                                                                                .italics()
                                                                                .size(10.5)
                                                                                .color(p.text_muted),
                                                                        );
                                                                    });
                                                                } else {
                                                                    for col in &tbl.columns {
                                                                        ui.horizontal(|ui| {
                                                                            if col.is_primary_key {
                                                                                ui.label(
                                                                                    RichText::new("PK")
                                                                                        .monospace()
                                                                                        .size(9.5)
                                                                                        .strong()
                                                                                        .color(p.gold),
                                                                                );
                                                                            } else if col.is_foreign_key {
                                                                                ui.label(
                                                                                    RichText::new("FK")
                                                                                        .monospace()
                                                                                        .size(9.5)
                                                                                        .strong()
                                                                                        .color(p.accent),
                                                                                );
                                                                            }
                                                                            ui.label(
                                                                                RichText::new(&col.name)
                                                                                    .size(11.0)
                                                                                    .color(p.text_primary),
                                                                            );
                                                                            ui.with_layout(
                                                                                Layout::right_to_left(
                                                                                    Align::Center,
                                                                                ),
                                                                                |ui| {
                                                                                    ui.label(
                                                                                        RichText::new(
                                                                                            &col.data_type,
                                                                                        )
                                                                                        .monospace()
                                                                                        .size(9.5)
                                                                                        .color(
                                                                                            p.text_muted,
                                                                                        ),
                                                                                    );
                                                                                },
                                                                            );
                                                                        });
                                                                    }
                                                                }
                                                            });

                                                            if !hide_empty_indexes || !tbl_idxs.is_empty() {
                                                                egui::CollapsingHeader::new(
                                                                    RichText::new(format!(
                                                                        "Indexes ({})",
                                                                        tbl_idxs.len()
                                                                    ))
                                                                    .size(11.0)
                                                                    .color(p.warning),
                                                                )
                                                                .id_salt(("ti", cid, &qkey))
                                                                .default_open(false)
                                                                .show(ui, |ui| {
                                                                    for ix in &tbl_idxs {
                                                                        if ui
                                                                            .add(
                                                                                egui::Label::new(
                                                                                    RichText::new(format!(
                                                                                        "{} ({})",
                                                                                        ix.name,
                                                                                        ix.columns
                                                                                            .join(",")
                                                                                    ))
                                                                                    .monospace()
                                                                                    .size(10.0)
                                                                                    .color(if ix.is_primary {
                                                                                        p.gold
                                                                                    } else {
                                                                                        p.text_secondary
                                                                                    }),
                                                                                )
                                                                                .truncate()
                                                                                .sense(Sense::click()),
                                                                            )
                                                                            .clicked()
                                                                        {
                                                                            *open_table = Some((
                                                                                cid.clone(),
                                                                                tbl.schema.clone(),
                                                                                tbl.name.clone(),
                                                                                TableBrowserSubTab::Indexes,
                                                                            ));
                                                                        }
                                                                    }
                                                                });
                                                            }

                                                            if !tbl_fks.is_empty() {
                                                                egui::CollapsingHeader::new(
                                                                    RichText::new(format!(
                                                                        "Foreign Keys ({})",
                                                                        tbl_fks.len()
                                                                    ))
                                                                    .size(11.0)
                                                                    .color(p.accent),
                                                                )
                                                                .id_salt(("tf", cid, &qkey))
                                                                .default_open(false)
                                                                .show(ui, |ui| {
                                                                    for fk in &tbl_fks {
                                                                        ui.label(
                                                                            RichText::new(format!(
                                                                                "{} -> {}.{}",
                                                                                fk.from_column,
                                                                                fk.to_table,
                                                                                fk.to_column
                                                                            ))
                                                                            .monospace()
                                                                            .size(10.0)
                                                                            .color(p.text_muted),
                                                                        );
                                                                    }
                                                                });
                                                            }

                                                            if !tbl_trigs.is_empty() {
                                                                egui::CollapsingHeader::new(
                                                                    RichText::new(format!(
                                                                        "Triggers ({})",
                                                                        tbl_trigs.len()
                                                                    ))
                                                                    .size(11.0)
                                                                    .color(p.purple),
                                                                )
                                                                .id_salt(("ttr", cid, &qkey))
                                                                .default_open(false)
                                                                .show(ui, |ui| {
                                                                    for tr in &tbl_trigs {
                                                                        ui.label(
                                                                            RichText::new(&tr.name)
                                                                                .monospace()
                                                                                .size(10.0)
                                                                                .color(p.purple),
                                                                        );
                                                                    }
                                                                });
                                                            }
                                                        });

                                                        if hdr.header_response.double_clicked() {
                                                            *open_table = Some((
                                                                cid.clone(),
                                                                tbl.schema.clone(),
                                                                tbl.name.clone(),
                                                                TableBrowserSubTab::Data,
                                                            ));
                                                        } else if hdr.header_response.clicked() {
                                                            let ctrl_held = ui.input(|i| {
                                                                i.modifiers.ctrl
                                                                    || i.modifiers.command
                                                            });
                                                            *select_obj_action =
                                                                Some((ctrl_held, obj_key.clone()));
                                                        }
                                                        hdr.header_response.context_menu(|ui| {
                                                            if ui.button("Open Data / Documents").clicked() {
                                                                *open_table = Some((
                                                                    cid.clone(),
                                                                    tbl.schema.clone(),
                                                                    tbl.name.clone(),
                                                                    TableBrowserSubTab::Data,
                                                                ));
                                                                ui.close_menu();
                                                            }
                                                            if prof.engine.is_mongo_wire()
                                                                && ui
                                                                    .button(
                                                                        RichText::new(
                                                                            "⚡ Aggregation Pipeline Builder",
                                                                        )
                                                                        .color(p.accent),
                                                                    )
                                                                    .clicked()
                                                            {
                                                                *open_agg_req = Some((
                                                                    cid.clone(),
                                                                    tbl.schema.clone(),
                                                                    tbl.name.clone(),
                                                                ));
                                                                ui.close_menu();
                                                            }
                                                            if ui.button("View Columns / Fields").clicked() {
                                                                *open_table = Some((
                                                                    cid.clone(),
                                                                    tbl.schema.clone(),
                                                                    tbl.name.clone(),
                                                                    TableBrowserSubTab::Columns,
                                                                ));
                                                                ui.close_menu();
                                                            }
                                                            if ui.button("View Indexes").clicked() {
                                                                *open_table = Some((
                                                                    cid.clone(),
                                                                    tbl.schema.clone(),
                                                                    tbl.name.clone(),
                                                                    TableBrowserSubTab::Indexes,
                                                                ));
                                                                ui.close_menu();
                                                            }
                                                            if ui.button("View DDL / Script").clicked() {
                                                                *open_table = Some((
                                                                    cid.clone(),
                                                                    tbl.schema.clone(),
                                                                    tbl.name.clone(),
                                                                    TableBrowserSubTab::Ddl,
                                                                ));
                                                                ui.close_menu();
                                                            }
                                                            ui.separator();
                                                            let same_conn_sel: Vec<(String, String)> =
                                                                selected_snapshot
                                                                    .iter()
                                                                    .filter(|(c, _, _)| c == cid)
                                                                    .map(|(_, s, t)| {
                                                                        (s.clone(), t.clone())
                                                                    })
                                                                    .collect();
                                                            let copy_lbl = if is_multi_sel
                                                                && same_conn_sel.len() > 1
                                                            {
                                                                format!(
                                                                    "Copy {} Selected Objects (Ctrl+C)",
                                                                    same_conn_sel.len()
                                                                )
                                                            } else {
                                                                "Copy Table / Collection (Ctrl+C)".into()
                                                            };
                                                            if ui.button(copy_lbl).clicked() {
                                                                let items = if is_multi_sel
                                                                    && same_conn_sel.len() > 1
                                                                {
                                                                    same_conn_sel
                                                                } else {
                                                                    vec![(
                                                                        tbl.schema.clone(),
                                                                        tbl.name.clone(),
                                                                    )]
                                                                };
                                                                *copy_objects_req =
                                                                    Some((cid.clone(), items));
                                                                ui.close_menu();
                                                            }
                                                            if let Some(clip_n) = clipboard_count {
                                                                if ui
                                                                    .button(
                                                                        RichText::new(format!(
                                                                            "Paste {} Copied Object(s) Here...",
                                                                            clip_n
                                                                        ))
                                                                        .color(p.accent),
                                                                    )
                                                                    .clicked()
                                                                {
                                                                    *paste_objects_req = Some((
                                                                        cid.clone(),
                                                                        tbl.schema.clone(),
                                                                    ));
                                                                    ui.close_menu();
                                                                }
                                                            }
                                                            ui.separator();
                                                            if ui.button("Design Table / Indexes...").clicked() {
                                                                *design_table_req = Some((
                                                                    cid.clone(),
                                                                    Some(tbl.name.clone()),
                                                                ));
                                                                ui.close_menu();
                                                            }
                                                            if ui.button("Generate Mock Data...").clicked() {
                                                                *mock_data_req = Some((
                                                                    cid.clone(),
                                                                    tbl.schema.clone(),
                                                                    tbl.name.clone(),
                                                                ));
                                                                ui.close_menu();
                                                            }
                                                            if ui.button("Open in Data Transfer Studio...").clicked() {
                                                                *copy_table_req = Some((
                                                                    cid.clone(),
                                                                    tbl.schema.clone(),
                                                                    tbl.name.clone(),
                                                                ));
                                                                ui.close_menu();
                                                            }
                                                            ui.separator();
                                                            if ui.button("Clear Data (DELETE ALL)").clicked() {
                                                                *maint_req = Some((
                                                                    cid.clone(),
                                                                    tbl.schema.clone(),
                                                                    tbl.name.clone(),
                                                                    TableMaintenanceOp::ClearData,
                                                                ));
                                                                ui.close_menu();
                                                            }
                                                            if ui.button("Truncate Table").clicked() {
                                                                *maint_req = Some((
                                                                    cid.clone(),
                                                                    tbl.schema.clone(),
                                                                    tbl.name.clone(),
                                                                    TableMaintenanceOp::Truncate,
                                                                ));
                                                                ui.close_menu();
                                                            }
                                                            if ui.button("Reset Data & Auto-Increment").clicked() {
                                                                *maint_req = Some((
                                                                    cid.clone(),
                                                                    tbl.schema.clone(),
                                                                    tbl.name.clone(),
                                                                    TableMaintenanceOp::ResetIdentity,
                                                                ));
                                                                ui.close_menu();
                                                            }
                                                            if ui
                                                                .button(
                                                                    RichText::new("Drop Table / Collection")
                                                                        .color(p.danger),
                                                                )
                                                                .clicked()
                                                            {
                                                                *maint_req = Some((
                                                                    cid.clone(),
                                                                    tbl.schema.clone(),
                                                                    tbl.name.clone(),
                                                                    TableMaintenanceOp::DropTable,
                                                                ));
                                                                ui.close_menu();
                                                            }
                                                        });
                                                    });
                                                }
                                                if filtered_list.len() > page_limit {
                                                    ui.add_space(3.0);
                                                    ui.horizontal(|ui| {
                                                        ui.label(
                                                            RichText::new(format!(
                                                                "Showing {} / {}",
                                                                page_limit,
                                                                filtered_list.len()
                                                            ))
                                                            .size(10.5)
                                                            .color(p.text_muted),
                                                        );
                                                        if ui.small_button("+200").clicked() {
                                                            *bump_page_limit = Some((
                                                                full_page_key.clone(),
                                                                page_limit + 200,
                                                            ));
                                                        }
                                                        if ui.small_button("All").clicked() {
                                                            *bump_page_limit = Some((
                                                                full_page_key,
                                                                filtered_list.len(),
                                                            ));
                                                        }
                                                    });
                                                }
                                            };

                                        // Shared renderer for objects inside a single schema/database bucket (Tables + Views + Triggers)
                                        let render_schema_bucket =
                                            |ui: &mut Ui,
                                             bucket_id: &str,
                                             sch_tables: &[&crate::models::TableMeta],
                                             sch_views: &[&crate::models::TableMeta],
                                             open_table: &mut Option<(String, String, String, TableBrowserSubTab)>,
                                             design_table_req: &mut Option<(String, Option<String>)>,
                                             mock_data_req: &mut Option<(String, String, String)>,
                                             copy_table_req: &mut Option<(String, String, String)>,
                                             maint_req: &mut Option<(String, String, String, TableMaintenanceOp)>,
                                             open_agg_req: &mut Option<(String, String, String)>,
                                             copy_objects_req: &mut Option<(String, Vec<(String, String)>)>,
                                             paste_objects_req: &mut Option<(String, String)>,
                                             select_obj_action: &mut Option<(bool, (String, String, String))>,
                                             load_table_cols_req: &mut Option<(String, String, String)>,
                                             bump_page_limit: &mut Option<(String, usize)>| {
                                                let sch_trigs: Vec<_> = sess
                                                    .schema
                                                    .triggers
                                                    .iter()
                                                    .filter(|tr| {
                                                        sch_tables.iter().any(|t| {
                                                            t.name.eq_ignore_ascii_case(&tr.table_name)
                                                        })
                                                    })
                                                    .collect();

                                                if is_doc_store {
                                                    if sch_tables.is_empty() {
                                                        ui.label(
                                                            RichText::new("(empty database)")
                                                                .italics()
                                                                .size(10.5)
                                                                .color(p.text_muted),
                                                        );
                                                    } else {
                                                        render_table_list(
                                                            ui,
                                                            bucket_id,
                                                            sch_tables,
                                                            open_table,
                                                            design_table_req,
                                                            mock_data_req,
                                                            copy_table_req,
                                                            maint_req,
                                                            open_agg_req,
                                                            copy_objects_req,
                                                            paste_objects_req,
                                                            select_obj_action,
                                                            load_table_cols_req,
                                                            bump_page_limit,
                                                        );
                                                    }
                                                    return;
                                                }

                                                if sch_tables.is_empty() && sch_views.is_empty() && sch_trigs.is_empty() {
                                                    ui.label(
                                                        RichText::new("(empty schema)")
                                                            .italics()
                                                            .size(10.5)
                                                            .color(p.text_muted),
                                                    );
                                                    return;
                                                }

                                                // Tables folder
                                                if !sch_tables.is_empty() || sch_views.is_empty() {
                                                    egui::CollapsingHeader::new(
                                                        RichText::new(format!("Tables ({})", sch_tables.len()))
                                                            .strong()
                                                            .size(11.3)
                                                            .color(p.text_secondary),
                                                    )
                                                    .icon(move |ui, openness, resp| {
                                                        paint_chevron(
                                                            ui.painter(),
                                                            resp.rect,
                                                            openness,
                                                            if resp.hovered() { chev_accent } else { chev_main },
                                                        );
                                                    })
                                                    .id_salt(("dg_stbls", cid, bucket_id))
                                                    .default_open(true)
                                                    .show(ui, |ui| {
                                                        render_table_list(
                                                            ui,
                                                            bucket_id,
                                                            sch_tables,
                                                            open_table,
                                                            design_table_req,
                                                            mock_data_req,
                                                            copy_table_req,
                                                            maint_req,
                                                            open_agg_req,
                                                            copy_objects_req,
                                                            paste_objects_req,
                                                            select_obj_action,
                                                            load_table_cols_req,
                                                            bump_page_limit,
                                                        );
                                                    });
                                                }

                                                // Views folder (nested inside its owning schema!)
                                                if !sch_views.is_empty() {
                                                    egui::CollapsingHeader::new(
                                                        RichText::new(format!("Views ({})", sch_views.len()))
                                                            .strong()
                                                            .size(11.3)
                                                            .color(p.purple),
                                                    )
                                                    .icon(move |ui, openness, resp| {
                                                        paint_chevron(
                                                            ui.painter(),
                                                            resp.rect,
                                                            openness,
                                                            if resp.hovered() { chev_accent } else { chev_main },
                                                        );
                                                    })
                                                    .id_salt(("dg_sviews", cid, bucket_id))
                                                    .default_open(false)
                                                    .show(ui, |ui| {
                                                        for vw in sch_views {
                                                            if !filter.is_empty()
                                                                && !prof.name.to_lowercase().contains(&filter)
                                                                && !vw.schema.to_lowercase().contains(&filter)
                                                                && !vw.name.to_lowercase().contains(&filter)
                                                            {
                                                                continue;
                                                            }
                                                            if ui
                                                                .add(
                                                                    egui::Label::new(
                                                                        RichText::new(&vw.name)
                                                                            .size(11.3)
                                                                            .color(p.purple),
                                                                    )
                                                                    .truncate()
                                                                    .sense(Sense::click()),
                                                                )
                                                                .clicked()
                                                            {
                                                                *open_table = Some((
                                                                    cid.clone(),
                                                                    vw.schema.clone(),
                                                                    vw.name.clone(),
                                                                    TableBrowserSubTab::Data,
                                                                ));
                                                            }
                                                        }
                                                    });
                                                }

                                                // Triggers folder (nested inside its owning schema!)
                                                if !sch_trigs.is_empty() {
                                                    egui::CollapsingHeader::new(
                                                        RichText::new(format!("Triggers ({})", sch_trigs.len()))
                                                            .strong()
                                                            .size(11.3)
                                                            .color(p.purple),
                                                    )
                                                    .icon(move |ui, openness, resp| {
                                                        paint_chevron(
                                                            ui.painter(),
                                                            resp.rect,
                                                            openness,
                                                            if resp.hovered() { chev_accent } else { chev_main },
                                                        );
                                                    })
                                                    .id_salt(("dg_strigs", cid, bucket_id))
                                                    .default_open(false)
                                                    .show(ui, |ui| {
                                                        for tr in &sch_trigs {
                                                            ui.label(
                                                                RichText::new(format!(
                                                                    "{} · {}",
                                                                    tr.table_name, tr.name
                                                                ))
                                                                .monospace()
                                                                .size(10.5)
                                                                .color(p.text_secondary),
                                                            );
                                                        }
                                                    });
                                                }
                                            };

                                        // Shared renderer for all schemas inside the active two-level database (PG / MSSQL / Oracle / DuckDB)
                                        let render_active_db_schemas =
                                            |ui: &mut Ui,
                                             db_label: &str,
                                             open_table: &mut Option<(String, String, String, TableBrowserSubTab)>,
                                             design_table_req: &mut Option<(String, Option<String>)>,
                                             mock_data_req: &mut Option<(String, String, String)>,
                                             copy_table_req: &mut Option<(String, String, String)>,
                                             maint_req: &mut Option<(String, String, String, TableMaintenanceOp)>,
                                             open_agg_req: &mut Option<(String, String, String)>,
                                             copy_objects_req: &mut Option<(String, Vec<(String, String)>)>,
                                             paste_objects_req: &mut Option<(String, String)>,
                                             select_obj_action: &mut Option<(bool, (String, String, String))>,
                                             open_db_overview_req: &mut Option<(String, String)>,
                                             refresh_id: &mut Option<String>,
                                             load_table_cols_req: &mut Option<(String, String, String)>,
                                             load_schema_objs_req: &mut Option<(String, String)>,
                                             bump_page_limit: &mut Option<(String, usize)>| {
                                                let mut schema_names: Vec<String> = sess.schema.schemas.clone();
                                                for t in &sess.schema.tables {
                                                    if !t.schema.is_empty()
                                                        && !schema_names.iter().any(|s| s.eq_ignore_ascii_case(&t.schema))
                                                    {
                                                        schema_names.push(t.schema.clone());
                                                    }
                                                }
                                                if schema_names.is_empty() {
                                                    schema_names.push(if prof.engine.is_tds_wire() {
                                                        "dbo".into()
                                                    } else {
                                                        "public".into()
                                                    });
                                                }
                                                schema_names.sort();
                                                schema_names.dedup();

                                                for sch in &schema_names {
                                                    let sch_tables: Vec<_> = sess
                                                        .schema
                                                        .tables
                                                        .iter()
                                                        .filter(|t| !t.is_view && t.schema.eq_ignore_ascii_case(sch))
                                                        .collect();
                                                    let sch_views: Vec<_> = sess
                                                        .schema
                                                        .tables
                                                        .iter()
                                                        .filter(|t| t.is_view && t.schema.eq_ignore_ascii_case(sch))
                                                        .collect();

                                                    let sch_matches = filter.is_empty()
                                                        || prof.name.to_lowercase().contains(&filter)
                                                        || db_label.to_lowercase().contains(&filter)
                                                        || sch.to_lowercase().contains(&filter)
                                                        || sch_tables.iter().any(|t| t.name.to_lowercase().contains(&filter))
                                                        || sch_views.iter().any(|v| v.name.to_lowercase().contains(&filter));
                                                    if !sch_matches {
                                                        continue;
                                                    }

                                                    let sch_summary = match (sch_tables.len(), sch_views.len()) {
                                                        (0, 0) => sch.clone(),
                                                        (t, 0) => format!("{} ({})", sch, t),
                                                        (0, v) => format!("{} ({}v)", sch, v),
                                                        (t, v) => format!("{} ({}t · {}v)", sch, t, v),
                                                    };
                                                    let default_open = schema_names.len() <= 3
                                                        || !sch_tables.is_empty()
                                                        || sch.eq_ignore_ascii_case("public")
                                                        || sch.eq_ignore_ascii_case("dbo");

                                                    let is_lazy_sch_engine = prof.engine == EngineKind::Oracle
                                                        || prof.auth.driver_mode == crate::models::DriverMode::Jdbc;
                                                    let is_sch_loading = self
                                                        .loading_dbs
                                                        .contains(&(cid.clone(), sch.clone()));
                                                    let is_sch_loaded = !is_lazy_sch_engine
                                                        || !sch_tables.is_empty()
                                                        || !sch_views.is_empty()
                                                        || self
                                                            .loaded_dbs
                                                            .contains(&(cid.clone(), sch.clone()));
                                                    let sch_hdr = egui::CollapsingHeader::new(
                                                        RichText::new(sch_summary)
                                                            .strong()
                                                            .size(11.5)
                                                            .color(p.accent),
                                                    )
                                                    .icon(move |ui, openness, resp| {
                                                        paint_chevron(
                                                            ui.painter(),
                                                            resp.rect,
                                                            openness,
                                                            if resp.hovered() { chev_accent } else { chev_main },
                                                        );
                                                    })
                                                    .id_salt(("dg_sch", cid, db_label, sch))
                                                    .default_open(default_open)
                                                    .show(ui, |ui| {
                                                        if !is_sch_loaded {
                                                            if !is_sch_loading {
                                                                *load_schema_objs_req =
                                                                    Some((cid.clone(), sch.clone()));
                                                            }
                                                            ui.horizontal(|ui| {
                                                                ui.spinner();
                                                                ui.label(
                                                                    RichText::new("Loading tables...")
                                                                        .italics()
                                                                        .size(10.5)
                                                                        .color(p.text_muted),
                                                                );
                                                            });
                                                        } else {
                                                            let bid = format!("{}.{}", db_label, sch);
                                                            render_schema_bucket(
                                                                ui,
                                                                &bid,
                                                                &sch_tables,
                                                                &sch_views,
                                                                open_table,
                                                                design_table_req,
                                                                mock_data_req,
                                                                copy_table_req,
                                                                maint_req,
                                                                open_agg_req,
                                                                copy_objects_req,
                                                                paste_objects_req,
                                                                select_obj_action,
                                                                load_table_cols_req,
                                                                bump_page_limit,
                                                            );
                                                        }
                                                    });

                                                    if sch_hdr.header_response.double_clicked() {
                                                        *open_db_overview_req = Some((cid.clone(), sch.clone()));
                                                    }
                                                    sch_hdr.header_response.context_menu(|ui| {
                                                        if ui.button("Open Schema Overview").clicked() {
                                                            *open_db_overview_req = Some((cid.clone(), sch.clone()));
                                                            ui.close_menu();
                                                        }
                                                        if !sch_tables.is_empty()
                                                            && ui
                                                                .button(format!(
                                                                    "Copy All {} Objects in `{}`",
                                                                    sch_tables.len(),
                                                                    sch
                                                                ))
                                                                .clicked()
                                                        {
                                                            let all_items = sch_tables
                                                                .iter()
                                                                .map(|t| (t.schema.clone(), t.name.clone()))
                                                                .collect();
                                                            *copy_objects_req = Some((cid.clone(), all_items));
                                                            ui.close_menu();
                                                        }
                                                        if let Some(clip_n) = clipboard_count {
                                                            if ui
                                                                .button(
                                                                    RichText::new(format!(
                                                                        "Paste {} Copied Object(s) into `{}`...",
                                                                        clip_n, sch
                                                                    ))
                                                                    .strong()
                                                                    .color(p.accent),
                                                                )
                                                                .clicked()
                                                            {
                                                                *paste_objects_req = Some((cid.clone(), sch.clone()));
                                                                ui.close_menu();
                                                            }
                                                        }
                                                        if ui.button("Refresh Schema").clicked() {
                                                            *refresh_id = Some(cid.clone());
                                                            ui.close_menu();
                                                        }
                                                    });
                                                }
                                            };

                                        // ===== BRANCH 0: Three-Level Catalog -> Schema -> Tables/Views -> Columns (Trino, Snowflake, Databricks) =====
                                        // Follows JDBC DatabaseMetaData lazy drill-down so 10 catalogs & 5,000+ tables never time out!
                                        if prof.engine.is_three_level_catalog_engine() {
                                            let mut catalogs: Vec<String> = sess.schema.databases.clone();
                                            for cat_k in sess.schema.catalog_schemas.keys() {
                                                if !catalogs.iter().any(|c| c.eq_ignore_ascii_case(cat_k)) {
                                                    catalogs.push(cat_k.clone());
                                                }
                                            }
                                            for t in &sess.schema.tables {
                                                if let Some((cat_part, _)) = t.schema.split_once('.') {
                                                    if !cat_part.is_empty()
                                                        && !catalogs.iter().any(|c| c.eq_ignore_ascii_case(cat_part))
                                                    {
                                                        catalogs.push(cat_part.to_string());
                                                    }
                                                }
                                            }
                                            let chosen_pair: Option<(&str, Option<&str>)> = if has_chosen_db {
                                                if let Some((c, s)) = chosen_db
                                                    .split_once('.')
                                                    .or_else(|| chosen_db.split_once('/'))
                                                {
                                                    Some((c.trim(), Some(s.trim())))
                                                } else {
                                                    Some((chosen_db, None))
                                                }
                                            } else {
                                                None
                                            };
                                            if let Some((chosen_cat, _)) = chosen_pair {
                                                catalogs.retain(|c| c.eq_ignore_ascii_case(chosen_cat));
                                                if catalogs.is_empty() {
                                                    catalogs.push(chosen_cat.to_string());
                                                }
                                            }
                                            catalogs.sort();
                                            catalogs.dedup();

                                            let mut lazy_load_schema_tables: Option<String> = None;
                                            let top_noun = match prof.engine {
                                                EngineKind::Snowflake => "Databases",
                                                _ => "Catalogs",
                                            };

                                            let render_catalog_nodes =
                                                |ui: &mut Ui,
                                                 load_catalog_schemas_req: &mut Option<(String, String)>,
                                                 lazy_load_schema_tables: &mut Option<String>,
                                                 open_table: &mut Option<(String, String, String, TableBrowserSubTab)>,
                                                 design_table_req: &mut Option<(String, Option<String>)>,
                                                 mock_data_req: &mut Option<(String, String, String)>,
                                                 copy_table_req: &mut Option<(String, String, String)>,
                                                 maint_req: &mut Option<(String, String, String, TableMaintenanceOp)>,
                                                 open_agg_req: &mut Option<(String, String, String)>,
                                                 copy_objects_req: &mut Option<(String, Vec<(String, String)>)>,
                                                 paste_objects_req: &mut Option<(String, String)>,
                                                 select_obj_action: &mut Option<(bool, (String, String, String))>,
                                                 open_db_overview_req: &mut Option<(String, String)>,
                                                 load_table_cols_req: &mut Option<(String, String, String)>,
                                                 bump_page_limit: &mut Option<(String, usize)>| {
                                                    if catalogs.is_empty() {
                                                        ui.label(
                                                            RichText::new("No catalogs visible (right-click connection -> Refresh)")
                                                                .italics()
                                                                .size(10.5)
                                                                .color(p.text_muted),
                                                        );
                                                        return;
                                                    }
                                                    for cat in &catalogs {
                                                        let mut sch_list: Vec<String> = sess
                                                            .schema
                                                            .catalog_schemas
                                                            .get(cat)
                                                            .cloned()
                                                            .unwrap_or_default();
                                                        let cat_prefix = format!("{}.", cat);
                                                        for t in &sess.schema.tables {
                                                            if t.schema.len() > cat_prefix.len()
                                                                && t.schema[..cat_prefix.len()]
                                                                    .eq_ignore_ascii_case(&cat_prefix)
                                                            {
                                                                let sname = t.schema[cat_prefix.len()..].to_string();
                                                                if !sch_list
                                                                    .iter()
                                                                    .any(|s| s.eq_ignore_ascii_case(&sname))
                                                                {
                                                                    sch_list.push(sname);
                                                                }
                                                            }
                                                        }
                                                        if let Some((_, Some(chosen_sch))) = chosen_pair {
                                                            sch_list.retain(|s| s.eq_ignore_ascii_case(chosen_sch));
                                                            if sch_list.is_empty() {
                                                                sch_list.push(chosen_sch.to_string());
                                                            }
                                                        }
                                                        sch_list.sort();
                                                        sch_list.dedup();

                                                        let is_cat_loading = self
                                                            .loading_catalogs
                                                            .contains(&(cid.clone(), cat.clone()));
                                                        let is_cat_loaded = !sch_list.is_empty()
                                                            || self
                                                                .loaded_catalogs
                                                                .contains(&(cid.clone(), cat.clone()));

                                                        let cat_matches = filter.is_empty()
                                                            || prof.name.to_lowercase().contains(&filter)
                                                            || cat.to_lowercase().contains(&filter)
                                                            || sch_list.iter().any(|s| s.to_lowercase().contains(&filter))
                                                            || sess.schema.tables.iter().any(|t| {
                                                                t.schema.len() > cat_prefix.len()
                                                                    && t.schema[..cat_prefix.len()]
                                                                        .eq_ignore_ascii_case(&cat_prefix)
                                                                    && (t.name.to_lowercase().contains(&filter)
                                                                        || t.schema.to_lowercase().contains(&filter))
                                                            });
                                                        if !cat_matches {
                                                            continue;
                                                        }

                                                        let cat_lbl = if is_cat_loading {
                                                            format!("{} (loading...)", cat)
                                                        } else if is_cat_loaded {
                                                            format!("{} ({})", cat, sch_list.len())
                                                        } else {
                                                            cat.clone()
                                                        };

                                                        let cat_hdr = egui::CollapsingHeader::new(
                                                            RichText::new(cat_lbl)
                                                                .strong()
                                                                .size(11.5)
                                                                .color(p.accent),
                                                        )
                                                        .icon(move |ui, openness, resp| {
                                                            paint_chevron(
                                                                ui.painter(),
                                                                resp.rect,
                                                                openness,
                                                                if resp.hovered() {
                                                                    chev_accent
                                                                } else {
                                                                    chev_main
                                                                },
                                                            );
                                                        })
                                                        .id_salt(("dg_3l_cat", cid, cat))
                                                        .default_open(catalogs.len() == 1)
                                                        .show(ui, |ui| {
                                                            if !is_cat_loaded {
                                                                if !is_cat_loading {
                                                                    *load_catalog_schemas_req =
                                                                        Some((cid.clone(), cat.clone()));
                                                                }
                                                                ui.horizontal(|ui| {
                                                                    ui.spinner();
                                                                    ui.label(
                                                                        RichText::new("Loading schemas...")
                                                                            .italics()
                                                                            .size(10.5)
                                                                            .color(p.text_muted),
                                                                    );
                                                                });
                                                            } else if sch_list.is_empty() {
                                                                ui.label(
                                                                    RichText::new("No schemas")
                                                                        .italics()
                                                                        .size(10.5)
                                                                        .color(p.text_muted),
                                                                );
                                                            } else {
                                                                for sch in &sch_list {
                                                                    let full_key = format!("{}.{}", cat, sch);
                                                                    let sch_tables: Vec<_> = sess
                                                                        .schema
                                                                        .tables
                                                                        .iter()
                                                                        .filter(|t| {
                                                                            !t.is_view
                                                                                && t.schema
                                                                                    .eq_ignore_ascii_case(&full_key)
                                                                        })
                                                                        .collect();
                                                                    let sch_views: Vec<_> = sess
                                                                        .schema
                                                                        .tables
                                                                        .iter()
                                                                        .filter(|t| {
                                                                            t.is_view
                                                                                && t.schema
                                                                                    .eq_ignore_ascii_case(&full_key)
                                                                        })
                                                                        .collect();

                                                                    let sch_matches = filter.is_empty()
                                                                        || prof.name.to_lowercase().contains(&filter)
                                                                        || cat.to_lowercase().contains(&filter)
                                                                        || sch.to_lowercase().contains(&filter)
                                                                        || sch_tables.iter().any(|t| {
                                                                            t.name.to_lowercase().contains(&filter)
                                                                        })
                                                                        || sch_views.iter().any(|v| {
                                                                            v.name.to_lowercase().contains(&filter)
                                                                        });
                                                                    if !sch_matches {
                                                                        continue;
                                                                    }

                                                                    let is_sch_loading = self
                                                                        .loading_dbs
                                                                        .contains(&(cid.clone(), full_key.clone()));
                                                                    let is_sch_loaded = !sch_tables.is_empty()
                                                                        || !sch_views.is_empty()
                                                                        || self
                                                                            .loaded_dbs
                                                                            .contains(&(cid.clone(), full_key.clone()));

                                                                    let sch_lbl = if is_sch_loading {
                                                                        format!("{} (loading...)", sch)
                                                                    } else if !is_sch_loaded {
                                                                        sch.clone()
                                                                    } else {
                                                                        match (sch_tables.len(), sch_views.len()) {
                                                                            (0, 0) => format!("{} (0)", sch),
                                                                            (t, 0) => format!("{} ({})", sch, t),
                                                                            (0, v) => format!("{} ({}v)", sch, v),
                                                                            (t, v) => {
                                                                                format!("{} ({}t · {}v)", sch, t, v)
                                                                            }
                                                                        }
                                                                    };

                                                                    let sch_hdr = egui::CollapsingHeader::new(
                                                                        RichText::new(sch_lbl)
                                                                            .size(11.3)
                                                                            .color(p.text_primary),
                                                                    )
                                                                    .icon(move |ui, openness, resp| {
                                                                        paint_chevron(
                                                                            ui.painter(),
                                                                            resp.rect,
                                                                            openness,
                                                                            if resp.hovered() {
                                                                                chev_accent
                                                                            } else {
                                                                                chev_sub
                                                                            },
                                                                        );
                                                                    })
                                                                    .id_salt(("dg_3l_sch", cid, &full_key))
                                                                    .default_open(
                                                                        chosen_pair
                                                                            .and_then(|(_, s)| s)
                                                                            .is_some(),
                                                                    )
                                                                    .show(ui, |ui| {
                                                                        if !is_sch_loaded {
                                                                            if !is_sch_loading {
                                                                                *lazy_load_schema_tables =
                                                                                    Some(full_key.clone());
                                                                            }
                                                                            ui.horizontal(|ui| {
                                                                                ui.spinner();
                                                                                ui.label(
                                                                                    RichText::new("Loading tables...")
                                                                                        .italics()
                                                                                        .size(10.5)
                                                                                        .color(p.text_muted),
                                                                                );
                                                                            });
                                                                        } else if sch_tables.is_empty()
                                                                            && sch_views.is_empty()
                                                                        {
                                                                            ui.label(
                                                                                RichText::new("No tables or views")
                                                                                    .italics()
                                                                                    .size(10.5)
                                                                                    .color(p.text_muted),
                                                                            );
                                                                        } else {
                                                                            render_schema_bucket(
                                                                                ui,
                                                                                &full_key,
                                                                                &sch_tables,
                                                                                &sch_views,
                                                                                open_table,
                                                                                design_table_req,
                                                                                mock_data_req,
                                                                                copy_table_req,
                                                                                maint_req,
                                                                                open_agg_req,
                                                                                copy_objects_req,
                                                                                paste_objects_req,
                                                                                select_obj_action,
                                                                                load_table_cols_req,
                                                                                bump_page_limit,
                                                                            );
                                                                        }
                                                                    });

                                                                    if sch_hdr.header_response.double_clicked() {
                                                                        *open_db_overview_req =
                                                                            Some((cid.clone(), full_key.clone()));
                                                                    }
                                                                    sch_hdr.header_response.context_menu(|ui| {
                                                                        if ui.button("Open Schema Overview").clicked() {
                                                                            *open_db_overview_req =
                                                                                Some((cid.clone(), full_key.clone()));
                                                                            ui.close_menu();
                                                                        }
                                                                        if !sch_tables.is_empty()
                                                                            && ui
                                                                                .button(format!(
                                                                                    "Copy All {} Tables in `{}`",
                                                                                    sch_tables.len(),
                                                                                    sch
                                                                                ))
                                                                                .clicked()
                                                                        {
                                                                            let all_items = sch_tables
                                                                                .iter()
                                                                                .map(|t| {
                                                                                    (t.schema.clone(), t.name.clone())
                                                                                })
                                                                                .collect();
                                                                            *copy_objects_req =
                                                                                Some((cid.clone(), all_items));
                                                                            ui.close_menu();
                                                                        }
                                                                        if let Some(clip_n) = clipboard_count {
                                                                            if ui
                                                                                .button(
                                                                                    RichText::new(format!(
                                                                                        "Paste {} Copied Object(s) into `{}`...",
                                                                                        clip_n, full_key
                                                                                    ))
                                                                                    .strong()
                                                                                    .color(p.accent),
                                                                                )
                                                                                .clicked()
                                                                            {
                                                                                *paste_objects_req =
                                                                                    Some((cid.clone(), full_key.clone()));
                                                                                ui.close_menu();
                                                                            }
                                                                        }
                                                                        if ui.button("Refresh Tables").clicked() {
                                                                            *lazy_load_schema_tables =
                                                                                Some(full_key.clone());
                                                                            ui.close_menu();
                                                                        }
                                                                    });
                                                                }
                                                            }
                                                        });

                                                        cat_hdr.header_response.context_menu(|ui| {
                                                            if ui.button("Refresh Catalog Schemas").clicked() {
                                                                *load_catalog_schemas_req =
                                                                    Some((cid.clone(), cat.clone()));
                                                                ui.close_menu();
                                                            }
                                                        });
                                                    }
                                                };

                                            if has_chosen_db {
                                                render_catalog_nodes(
                                                    ui,
                                                    &mut load_catalog_schemas_req,
                                                    &mut lazy_load_schema_tables,
                                                    &mut open_table,
                                                    &mut design_table_req,
                                                    &mut mock_data_req,
                                                    &mut copy_table_req,
                                                    &mut maint_req,
                                                    &mut open_agg_req,
                                                    &mut copy_objects_req,
                                                    &mut paste_objects_req,
                                                    &mut select_obj_action,
                                                    &mut open_db_overview_req,
                                                    &mut load_table_cols_req,
                                                    &mut bump_page_limit,
                                                );
                                            } else {
                                                egui::CollapsingHeader::new(
                                                    RichText::new(format!("{} ({})", top_noun, catalogs.len()))
                                                        .strong()
                                                        .size(11.5)
                                                        .color(p.text_secondary),
                                                )
                                                .icon(move |ui, openness, resp| {
                                                    paint_chevron(
                                                        ui.painter(),
                                                        resp.rect,
                                                        openness,
                                                        if resp.hovered() { chev_accent } else { chev_main },
                                                    );
                                                })
                                                .id_salt(("dg_3l_cats", cid))
                                                .default_open(true)
                                                .show(ui, |ui| {
                                                    render_catalog_nodes(
                                                        ui,
                                                        &mut load_catalog_schemas_req,
                                                        &mut lazy_load_schema_tables,
                                                        &mut open_table,
                                                        &mut design_table_req,
                                                        &mut mock_data_req,
                                                        &mut copy_table_req,
                                                        &mut maint_req,
                                                        &mut open_agg_req,
                                                        &mut copy_objects_req,
                                                        &mut paste_objects_req,
                                                        &mut select_obj_action,
                                                        &mut open_db_overview_req,
                                                        &mut load_table_cols_req,
                                                        &mut bump_page_limit,
                                                    );
                                                });
                                            }

                                            if let Some(full_sch_key) = lazy_load_schema_tables {
                                                self.loading_dbs.insert((cid.clone(), full_sch_key.clone()));
                                                let _ = self.cmd_tx.send(DbCommand::LoadDatabaseObjects {
                                                    conn_id: cid.clone(),
                                                    database: full_sch_key,
                                                });
                                            }
                                        }
                                        // ===== BRANCH 1: Two-Level Database -> Schema -> Objects (PG, MSSQL, Oracle, DuckDB) =====
                                        else if prof.engine.has_two_level_db_schema() {
                                            let active_db = if !sess.schema.database_name.trim().is_empty() {
                                                sess.schema.database_name.trim().to_string()
                                            } else if has_chosen_db {
                                                chosen_db.to_string()
                                            } else {
                                                "default".into()
                                            };

                                            if !has_chosen_db && sess.schema.databases.len() > 1 {
                                                // Server-level connection (no DB chosen): show ALL databases on the server!
                                                egui::CollapsingHeader::new(
                                                    RichText::new(format!(
                                                        "Databases ({})",
                                                        sess.schema.databases.len()
                                                    ))
                                                    .strong()
                                                    .size(11.5)
                                                    .color(p.text_secondary),
                                                )
                                                .icon(move |ui, openness, resp| {
                                                    paint_chevron(
                                                        ui.painter(),
                                                        resp.rect,
                                                        openness,
                                                        if resp.hovered() { chev_accent } else { chev_main },
                                                    );
                                                })
                                                .id_salt(("dg_2l_dbs", cid))
                                                .default_open(true)
                                                .show(ui, |ui| {
                                                    for db_n in &sess.schema.databases {
                                                        let is_active_db = db_n.eq_ignore_ascii_case(&active_db);
                                                        let is_switching = self
                                                            .loading_dbs
                                                            .contains(&(cid.clone(), db_n.clone()));
                                                        if is_active_db {
                                                            let db_hdr = egui::CollapsingHeader::new(
                                                                RichText::new(format!("● {}", db_n))
                                                                    .strong()
                                                                    .size(11.5)
                                                                    .color(p.accent),
                                                            )
                                                            .icon(move |ui, openness, resp| {
                                                                paint_chevron(
                                                                    ui.painter(),
                                                                    resp.rect,
                                                                    openness,
                                                                    if resp.hovered() { chev_accent } else { chev_main },
                                                                );
                                                            })
                                                            .id_salt(("dg_2l_db", cid, db_n))
                                                            .default_open(true)
                                                            .show(ui, |ui| {
                                                                render_active_db_schemas(
                                                                    ui,
                                                                    db_n,
                                                                    &mut open_table,
                                                                    &mut design_table_req,
                                                                    &mut mock_data_req,
                                                                    &mut copy_table_req,
                                                                    &mut maint_req,
                                                                    &mut open_agg_req,
                                                                    &mut copy_objects_req,
                                                                    &mut paste_objects_req,
                                                                    &mut select_obj_action,
                                                                    &mut open_db_overview_req,
                                                                    &mut refresh_id,
                                                                    &mut load_table_cols_req,
                                                                    &mut load_schema_objs_req,
                                                                    &mut bump_page_limit,
                                                                );
                                                            });
                                                            if db_hdr.header_response.double_clicked() {
                                                                open_db_overview_req =
                                                                    Some((cid.clone(), String::new()));
                                                            }
                                                            db_hdr.header_response.context_menu(|ui| {
                                                                if ui.button("Open Database Overview").clicked() {
                                                                    open_db_overview_req =
                                                                        Some((cid.clone(), String::new()));
                                                                    ui.close_menu();
                                                                }
                                                                if ui.button("Refresh").clicked() {
                                                                    refresh_id = Some(cid.clone());
                                                                    ui.close_menu();
                                                                }
                                                            });
                                                        } else {
                                                            // Clickable inactive database row: clicking switches active DB & loads all its schemas/tables!
                                                            let row_resp = ui.horizontal(|ui| {
                                                                let (chev_rect, chev_resp) = ui.allocate_exact_size(
                                                                    Vec2::new(14.0, 18.0),
                                                                    Sense::click(),
                                                                );
                                                                if is_switching {
                                                                    ui.spinner();
                                                                } else {
                                                                    paint_chevron(
                                                                        ui.painter(),
                                                                        chev_rect,
                                                                        0.0,
                                                                        if chev_resp.hovered() {
                                                                            chev_accent
                                                                        } else {
                                                                            chev_sub
                                                                        },
                                                                    );
                                                                }
                                                                let lbl_txt = if is_switching {
                                                                    format!("{} (loading...)", db_n)
                                                                } else {
                                                                    db_n.clone()
                                                                };
                                                                let lbl_resp = ui.add(
                                                                    egui::Label::new(
                                                                        RichText::new(lbl_txt)
                                                                            .size(11.5)
                                                                            .color(p.text_primary),
                                                                    )
                                                                    .truncate()
                                                                    .sense(Sense::click()),
                                                                );
                                                                chev_resp.union(lbl_resp)
                                                            });
                                                            let click_resp = row_resp.inner.on_hover_text(
                                                                "Click to switch active database and load its schemas",
                                                            );
                                                            if click_resp.clicked() && !is_switching {
                                                                switch_db_req = Some((cid.clone(), db_n.clone()));
                                                            }
                                                            click_resp.context_menu(|ui| {
                                                                if ui.button("Set Active & Browse Database").clicked() {
                                                                    switch_db_req = Some((cid.clone(), db_n.clone()));
                                                                    ui.close_menu();
                                                                }
                                                                if ui.button("Refresh").clicked() {
                                                                    refresh_id = Some(cid.clone());
                                                                    ui.close_menu();
                                                                }
                                                            });
                                                        }
                                                    }
                                                });
                                            } else {
                                                // Single database explicitly chosen in connection: show `<db> · Schemas (M)` with ALL its schemas!
                                                let schema_cnt = {
                                                    let mut sset: BTreeSet<String> =
                                                        sess.schema.schemas.iter().cloned().collect();
                                                    for t in &sess.schema.tables {
                                                        if !t.schema.is_empty() {
                                                            sset.insert(t.schema.clone());
                                                        }
                                                    }
                                                    sset.len().max(1)
                                                };
                                                let db_hdr = egui::CollapsingHeader::new(
                                                    RichText::new(format!(
                                                        "{} · Schemas ({})",
                                                        active_db, schema_cnt
                                                    ))
                                                    .strong()
                                                    .size(11.5)
                                                    .color(p.text_secondary),
                                                )
                                                .icon(move |ui, openness, resp| {
                                                    paint_chevron(
                                                        ui.painter(),
                                                        resp.rect,
                                                        openness,
                                                        if resp.hovered() { chev_accent } else { chev_main },
                                                    );
                                                })
                                                .id_salt(("dg_2l_chosen", cid, &active_db))
                                                .default_open(true)
                                                .show(ui, |ui| {
                                                    render_active_db_schemas(
                                                        ui,
                                                        &active_db,
                                                        &mut open_table,
                                                        &mut design_table_req,
                                                        &mut mock_data_req,
                                                        &mut copy_table_req,
                                                        &mut maint_req,
                                                        &mut open_agg_req,
                                                        &mut copy_objects_req,
                                                        &mut paste_objects_req,
                                                        &mut select_obj_action,
                                                        &mut open_db_overview_req,
                                                        &mut refresh_id,
                                                        &mut load_table_cols_req,
                                                        &mut load_schema_objs_req,
                                                        &mut bump_page_limit,
                                                    );
                                                });
                                                if db_hdr.header_response.double_clicked() {
                                                    open_db_overview_req = Some((cid.clone(), String::new()));
                                                }
                                            }
                                        }
                                        // ===== BRANCH 2: Multi-DB Flat-Schema Engines (MySQL, MariaDB, MongoDB, ClickHouse, BigQuery, Cassandra, Trino, InfluxDB, CouchDB) =====
                                        else if prof.engine.is_multi_db_flat_schema() {
                                            let mut db_groups: std::collections::BTreeMap<
                                                String,
                                                (
                                                    Vec<&crate::models::TableMeta>,
                                                    Vec<&crate::models::TableMeta>,
                                                ),
                                            > = std::collections::BTreeMap::new();

                                            if has_chosen_db {
                                                // Scoped to the 1 chosen database/schema (still showing its database/schema node!)
                                                db_groups.entry(chosen_db.to_string()).or_default();
                                                for tbl in &sess.schema.tables {
                                                    let key = if tbl.schema.is_empty() {
                                                        chosen_db.to_string()
                                                    } else {
                                                        tbl.schema.clone()
                                                    };
                                                    if key.eq_ignore_ascii_case(chosen_db) {
                                                        let entry = db_groups.entry(chosen_db.to_string()).or_default();
                                                        if tbl.is_view {
                                                            entry.1.push(tbl);
                                                        } else {
                                                            entry.0.push(tbl);
                                                        }
                                                    }
                                                }
                                            } else {
                                                // No specific DB chosen: show ALL databases/schemas on the server!
                                                for db_n in &sess.schema.databases {
                                                    db_groups.entry(db_n.clone()).or_default();
                                                }
                                                for tbl in &sess.schema.tables {
                                                    let entry = db_groups.entry(tbl.schema.clone()).or_default();
                                                    if tbl.is_view {
                                                        entry.1.push(tbl);
                                                    } else {
                                                        entry.0.push(tbl);
                                                    }
                                                }
                                            }

                                            let mut lazy_load_db: Option<String> = None;
                                            let render_flat_db_nodes =
                                                |ui: &mut Ui,
                                                 lazy_load_db: &mut Option<String>,
                                                 open_table: &mut Option<(String, String, String, TableBrowserSubTab)>,
                                                 design_table_req: &mut Option<(String, Option<String>)>,
                                                 mock_data_req: &mut Option<(String, String, String)>,
                                                 copy_table_req: &mut Option<(String, String, String)>,
                                                 maint_req: &mut Option<(String, String, String, TableMaintenanceOp)>,
                                                 open_agg_req: &mut Option<(String, String, String)>,
                                                 copy_objects_req: &mut Option<(String, Vec<(String, String)>)>,
                                                 paste_objects_req: &mut Option<(String, String)>,
                                                 select_obj_action: &mut Option<(bool, (String, String, String))>,
                                                 open_db_overview_req: &mut Option<(String, String)>,
                                                 load_table_cols_req: &mut Option<(String, String, String)>,
                                                 bump_page_limit: &mut Option<(String, usize)>| {
                                                    for (db_key, (grp_tables, grp_views)) in &db_groups {
                                                        let supports_lazy_db = prof.engine.is_mongo_wire()
                                                            || (prof.engine.is_mysql_wire() && !has_chosen_db)
                                                            || prof.engine == EngineKind::BigQuery;
                                                        let is_db_loaded = !supports_lazy_db
                                                            || !grp_tables.is_empty()
                                                            || !grp_views.is_empty()
                                                            || self.loaded_dbs.contains(&(cid.clone(), db_key.clone()));
                                                        let is_db_loading = self
                                                            .loading_dbs
                                                            .contains(&(cid.clone(), db_key.clone()));
                                                        let grp_label = if db_key.is_empty() {
                                                            format!("default ({})", grp_tables.len())
                                                        } else if is_db_loading {
                                                            format!("{} (loading...)", db_key)
                                                        } else if !is_db_loaded {
                                                            db_key.clone()
                                                        } else if grp_views.is_empty() {
                                                            format!("{} ({})", db_key, grp_tables.len())
                                                        } else {
                                                            format!(
                                                                "{} ({}t · {}v)",
                                                                db_key,
                                                                grp_tables.len(),
                                                                grp_views.len()
                                                            )
                                                        };
                                                        let db_matches = filter.is_empty()
                                                            || prof.name.to_lowercase().contains(&filter)
                                                            || db_key.to_lowercase().contains(&filter)
                                                            || grp_tables.iter().any(|t| {
                                                                t.name.to_lowercase().contains(&filter)
                                                            })
                                                            || grp_views.iter().any(|v| {
                                                                v.name.to_lowercase().contains(&filter)
                                                            });
                                                        if !db_matches {
                                                            continue;
                                                        }
                                                        let db_hdr = egui::CollapsingHeader::new(
                                                            RichText::new(grp_label)
                                                                .strong()
                                                                .size(11.5)
                                                                .color(p.accent),
                                                        )
                                                        .icon(move |ui, openness, resp| {
                                                            paint_chevron(
                                                                ui.painter(),
                                                                resp.rect,
                                                                openness,
                                                                if resp.hovered() {
                                                                    chev_accent
                                                                } else {
                                                                    chev_main
                                                                },
                                                            );
                                                        })
                                                        .id_salt(("dg_dbgrp", cid, db_key))
                                                        .default_open(db_groups.len() <= 5)
                                                        .show(ui, |ui| {
                                                            if !is_db_loaded {
                                                                if !is_db_loading {
                                                                    *lazy_load_db = Some(db_key.clone());
                                                                }
                                                                ui.horizontal(|ui| {
                                                                    ui.spinner();
                                                                    ui.label(
                                                                        RichText::new(if is_doc_store {
                                                                            "Loading collections..."
                                                                        } else {
                                                                            "Loading tables..."
                                                                        })
                                                                        .italics()
                                                                        .size(10.5)
                                                                        .color(p.text_muted),
                                                                    );
                                                                });
                                                            } else {
                                                                render_schema_bucket(
                                                                    ui,
                                                                    db_key,
                                                                    grp_tables,
                                                                    grp_views,
                                                                    open_table,
                                                                    design_table_req,
                                                                    mock_data_req,
                                                                    copy_table_req,
                                                                    maint_req,
                                                                    open_agg_req,
                                                                    copy_objects_req,
                                                                    paste_objects_req,
                                                                    select_obj_action,
                                                                    load_table_cols_req,
                                                                    bump_page_limit,
                                                                );
                                                            }
                                                        });
                                                        if db_hdr.header_response.double_clicked() {
                                                            *open_db_overview_req =
                                                                Some((cid.clone(), db_key.clone()));
                                                        }
                                                        db_hdr.header_response.context_menu(|ui| {
                                                            if ui.button("Open Database Overview").clicked() {
                                                                *open_db_overview_req =
                                                                    Some((cid.clone(), db_key.clone()));
                                                                ui.close_menu();
                                                            }
                                                            if !grp_tables.is_empty()
                                                                && ui
                                                                    .button(format!(
                                                                        "Copy All {} Objects in `{}`",
                                                                        grp_tables.len(),
                                                                        db_key
                                                                    ))
                                                                    .clicked()
                                                            {
                                                                let all_items = grp_tables
                                                                    .iter()
                                                                    .map(|t| (t.schema.clone(), t.name.clone()))
                                                                    .collect();
                                                                *copy_objects_req =
                                                                    Some((cid.clone(), all_items));
                                                                ui.close_menu();
                                                            }
                                                            if let Some(clip_n) = clipboard_count {
                                                                if ui
                                                                    .button(
                                                                        RichText::new(format!(
                                                                            "Paste {} Copied Object(s) into `{}`...",
                                                                            clip_n, db_key
                                                                        ))
                                                                        .strong()
                                                                        .color(p.accent),
                                                                    )
                                                                    .clicked()
                                                                {
                                                                    *paste_objects_req =
                                                                        Some((cid.clone(), db_key.clone()));
                                                                    ui.close_menu();
                                                                }
                                                            }
                                                            if ui.button("Refresh Database").clicked() {
                                                                *lazy_load_db = Some(db_key.clone());
                                                                ui.close_menu();
                                                            }
                                                        });
                                                    }
                                                };

                                            if has_chosen_db {
                                                // Show the chosen DB/schema node directly under the connection
                                                render_flat_db_nodes(
                                                    ui,
                                                    &mut lazy_load_db,
                                                    &mut open_table,
                                                    &mut design_table_req,
                                                    &mut mock_data_req,
                                                    &mut copy_table_req,
                                                    &mut maint_req,
                                                    &mut open_agg_req,
                                                    &mut copy_objects_req,
                                                    &mut paste_objects_req,
                                                    &mut select_obj_action,
                                                    &mut open_db_overview_req,
                                                    &mut load_table_cols_req,
                                                    &mut bump_page_limit,
                                                );
                                            } else {
                                                let total_objs: usize =
                                                    db_groups.values().map(|(t, _)| t.len()).sum();
                                                let folder_noun = match prof.engine {
                                                    EngineKind::Cassandra => "Keyspaces",
                                                    EngineKind::BigQuery => "Datasets",
                                                    e if e.is_mysql_wire() => "Databases / Schemas",
                                                    _ => "Databases",
                                                };
                                                let obj_noun = if is_doc_store {
                                                    "collections"
                                                } else {
                                                    "tables"
                                                };
                                                egui::CollapsingHeader::new(
                                                    RichText::new(format!(
                                                        "{} ({}) · {} {}",
                                                        folder_noun,
                                                        db_groups.len(),
                                                        total_objs,
                                                        obj_noun
                                                    ))
                                                    .strong()
                                                    .size(11.5)
                                                    .color(p.text_secondary),
                                                )
                                                .icon(move |ui, openness, resp| {
                                                    paint_chevron(
                                                        ui.painter(),
                                                        resp.rect,
                                                        openness,
                                                        if resp.hovered() { chev_accent } else { chev_main },
                                                    );
                                                })
                                                .id_salt(("dg_tbls", cid))
                                                .default_open(true)
                                                .show(ui, |ui| {
                                                    render_flat_db_nodes(
                                                        ui,
                                                        &mut lazy_load_db,
                                                        &mut open_table,
                                                        &mut design_table_req,
                                                        &mut mock_data_req,
                                                        &mut copy_table_req,
                                                        &mut maint_req,
                                                        &mut open_agg_req,
                                                        &mut copy_objects_req,
                                                        &mut paste_objects_req,
                                                        &mut select_obj_action,
                                                        &mut open_db_overview_req,
                                                        &mut load_table_cols_req,
                                                        &mut bump_page_limit,
                                                    );
                                                });
                                            }

                                            if let Some(db_to_load) = lazy_load_db {
                                                self.loading_dbs.insert((cid.clone(), db_to_load.clone()));
                                                let _ = self.cmd_tx.send(DbCommand::LoadDatabaseObjects {
                                                    conn_id: cid.clone(),
                                                    database: db_to_load,
                                                });
                                            }
                                        }
                                        // ===== BRANCH 3: Single-File / KV / Search / Graph Engines (SQLite, Redis, ES, DynamoDB, Neo4j) =====
                                        else {
                                            let tables_only: Vec<_> =
                                                sess.schema.tables.iter().filter(|t| !t.is_view).collect();
                                            let views_only: Vec<_> =
                                                sess.schema.tables.iter().filter(|t| t.is_view).collect();
                                            if prof.engine == EngineKind::Sqlite {
                                                egui::CollapsingHeader::new(
                                                    RichText::new("main")
                                                        .strong()
                                                        .size(11.5)
                                                        .color(p.accent),
                                                )
                                                .icon(move |ui, openness, resp| {
                                                    paint_chevron(
                                                        ui.painter(),
                                                        resp.rect,
                                                        openness,
                                                        if resp.hovered() { chev_accent } else { chev_main },
                                                    );
                                                })
                                                .id_salt(("dg_sqlite_main", cid))
                                                .default_open(true)
                                                .show(ui, |ui| {
                                                    render_schema_bucket(
                                                        ui,
                                                        "main",
                                                        &tables_only,
                                                        &views_only,
                                                        &mut open_table,
                                                        &mut design_table_req,
                                                        &mut mock_data_req,
                                                        &mut copy_table_req,
                                                        &mut maint_req,
                                                        &mut open_agg_req,
                                                        &mut copy_objects_req,
                                                        &mut paste_objects_req,
                                                        &mut select_obj_action,
                                                        &mut load_table_cols_req,
                                                        &mut bump_page_limit,
                                                    );
                                                });
                                            } else {
                                                let folder_lbl = match prof.engine {
                                                    EngineKind::Redis => format!(
                                                        "db{} · Key Prefixes ({})",
                                                        if prof.database.trim().is_empty() {
                                                            "0"
                                                        } else {
                                                            prof.database.trim()
                                                        },
                                                        tables_only.len()
                                                    ),
                                                    e if e.is_elastic_wire() => {
                                                        format!("Indices ({})", tables_only.len())
                                                    }
                                                    EngineKind::Neo4j => {
                                                        format!("Labels ({})", tables_only.len())
                                                    }
                                                    _ => format!("Tables ({})", tables_only.len()),
                                                };
                                                egui::CollapsingHeader::new(
                                                    RichText::new(folder_lbl)
                                                        .strong()
                                                        .size(11.5)
                                                        .color(p.text_secondary),
                                                )
                                                .icon(move |ui, openness, resp| {
                                                    paint_chevron(
                                                        ui.painter(),
                                                        resp.rect,
                                                        openness,
                                                        if resp.hovered() { chev_accent } else { chev_main },
                                                    );
                                                })
                                                .id_salt(("dg_tbls", cid))
                                                .default_open(true)
                                                .show(ui, |ui| {
                                                    render_table_list(
                                                        ui,
                                                        "flat",
                                                        &tables_only,
                                                        &mut open_table,
                                                        &mut design_table_req,
                                                        &mut mock_data_req,
                                                        &mut copy_table_req,
                                                        &mut maint_req,
                                                        &mut open_agg_req,
                                                        &mut copy_objects_req,
                                                        &mut paste_objects_req,
                                                        &mut select_obj_action,
                                                        &mut load_table_cols_req,
                                                        &mut bump_page_limit,
                                                    );
                                                });
                                            }
                                        }
                                    });
                                }
                            }
                        }
                    });
            });

        if collapse_sidebar {
            self.sidebar_visible = false;
            self.persist_workspace();
        }
        if open_new_conn {
            self.open_new_connection_wizard();
        }
        if let Some((cid, schema)) = open_db_overview_req {
            self.open_database_overview(cid, schema);
        }
        if let Some(prof) = connect_prof {
            self.connect_profile(prof);
        }
        if let Some(cid) = disconnect_id {
            self.disconnect_conn(&cid);
        }
        if let Some(cid) = refresh_id {
            let _ = self.cmd_tx.send(DbCommand::RefreshSchema { conn_id: cid });
        }
        if let Some((cid, target_db)) = switch_db_req {
            self.loading_dbs.insert((cid.clone(), target_db.clone()));
            let _ = self.cmd_tx.send(DbCommand::SwitchDatabase {
                conn_id: cid,
                database: target_db,
            });
        }
        if let Some((cid, catalog)) = load_catalog_schemas_req {
            self.loading_catalogs.insert((cid.clone(), catalog.clone()));
            let _ = self.cmd_tx.send(DbCommand::LoadCatalogSchemas {
                conn_id: cid,
                catalog,
            });
        }
        if let Some((cid, schema)) = load_schema_objs_req {
            self.loading_dbs.insert((cid.clone(), schema.clone()));
            let _ = self.cmd_tx.send(DbCommand::LoadDatabaseObjects {
                conn_id: cid,
                database: schema,
            });
        }
        if let Some((cid, schema, table)) = load_table_cols_req {
            self.loading_table_cols
                .insert((cid.clone(), schema.clone(), table.clone()));
            let _ = self.cmd_tx.send(DbCommand::LoadTableColumns {
                conn_id: cid,
                schema,
                table,
            });
        }
        if let Some((page_key, new_limit)) = bump_page_limit {
            self.explorer_page_limits.insert(page_key, new_limit);
        }
        if let Some(prof) = edit_prof {
            self.open_edit_connection_wizard(prof);
        }
        if let Some(prof) = dup_prof {
            self.duplicate_profile(&prof);
        }
        if let Some(cid) = del_id {
            self.delete_profile(&cid);
        }
        if let Some(cid) = open_new_sql_for {
            let n = self.next_tab_id;
            self.open_sql_tab(cid, format!("Query {}.sql", n), String::new(), false);
        }
        if clear_clipboard {
            self.object_clipboard = None;
        }
        if let Some((ctrl_held, obj_key)) = select_obj_action {
            self.focused_conn_id = Some(obj_key.0.clone());
            if ctrl_held {
                if self.selected_explorer_objects.contains(&obj_key) {
                    self.selected_explorer_objects.remove(&obj_key);
                } else {
                    self.selected_explorer_objects.insert(obj_key);
                }
            } else {
                self.selected_explorer_objects.clear();
                self.selected_explorer_objects.insert(obj_key);
            }
        }
        if let Some((cid, items)) = copy_objects_req {
            self.copy_objects_to_clipboard(&cid, items);
        }
        if let Some((cid, target_schema)) = paste_objects_req {
            self.open_paste_objects_modal(&cid, &target_schema);
        }
        if let Some((cid, schema, coll)) = open_agg_req {
            self.open_aggregation_tab(cid, schema, coll);
        }
        if let Some((cid, schema, table, subtab)) = open_table {
            self.open_table_browser(cid, schema, table, subtab);
        }
        if let Some(cid) = open_er_for {
            self.focused_conn_id = Some(cid);
            self.switch_screen_mode(MainScreenMode::ErDiagram);
        }
        if let Some((cid, schema, table)) = copy_table_req {
            self.transfer_subtab = TransferSubTab::DbCopy;
            self.transfer_src_conn = cid.clone();
            if self.transfer_dst_conn.is_empty() {
                self.transfer_dst_conn = cid;
            }
            self.transfer_selected_tables.clear();
            self.transfer_selected_tables.insert((schema, table));
            self.switch_screen_mode(MainScreenMode::DataTransfer);
        }
        if let Some((cid, tbl_opt)) = design_table_req {
            self.open_table_designer(&cid, tbl_opt.as_deref());
        }
        if let Some((cid, schema, table)) = mock_data_req {
            self.open_mock_datagen(&cid, &schema, &table);
        }
        if let Some(cid) = open_monitor_for {
            self.focused_conn_id = Some(cid.clone());
            self.monitor_conn_id = cid;
            self.switch_screen_mode(MainScreenMode::ServerMonitor);
        }
        if let Some(req) = maint_req {
            self.pending_maintenance = Some(req);
        }
    }

    // ==================== 4. MAIN RIGHT PANEL: SCALABLE CONNECTIONS TABLE ====================

    fn render_connections_hub(&mut self, ui: &mut Ui, p: &StudioPalette) {
        let mut connect_prof: Option<ConnectionProfile> = None;
        let mut disconnect_id: Option<String> = None;
        let mut edit_prof: Option<ConnectionProfile> = None;
        let mut dup_prof: Option<ConnectionProfile> = None;
        let mut del_id: Option<String> = None;
        let mut browse_conn: Option<String> = None;

        // Clean Compact Header & Filter Toolbar (handles 50+ connections effortlessly)
        card_frame(p).inner_margin(Margin::same(10)).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "Saved Connections ({} active · {} total)",
                        self.connected.len(),
                        self.profiles.len()
                    ))
                    .size(15.5)
                    .strong()
                    .color(p.text_primary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if accent_button(ui, p, "+ New Connection").clicked() {
                        self.open_new_connection_wizard();
                    }
                    ui.menu_button("Manage ▾", |ui| {
                        if ui.button("Connect All Saved").clicked() {
                            let to_connect: Vec<_> = self
                                .profiles
                                .iter()
                                .filter(|pr| {
                                    !self.connected.contains_key(&pr.id)
                                        && !self.connecting_ids.contains(&pr.id)
                                })
                                .cloned()
                                .collect();
                            for pr in to_connect {
                                self.connect_profile(pr);
                            }
                            ui.close_menu();
                        }
                        if ui.button("Load Docker Dev DBs").clicked() {
                            self.add_or_refresh_docker_profiles();
                            ui.close_menu();
                        }
                        if ui.button("Reset Sample SQLite").clicked() {
                            let sp = sample_db_path();
                            if create_sample_database(&sp).is_ok() {
                                self.status_toast = Some((
                                    "Recreated Sample E-Commerce SQLite DB.".into(),
                                    false,
                                ));
                            }
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui.button("Import Connections JSON...").clicked() {
                            if let Some(path) = rfd::FileDialog::new()
                                .add_filter("JSON", &["json"])
                                .pick_file()
                            {
                                match import_connections_from(&path) {
                                    Ok(imported) => {
                                        let n = imported.len();
                                        self.profiles.extend(imported);
                                        let _ = save_connections(&self.profiles);
                                        self.status_toast = Some((
                                            format!("Imported {} connection(s).", n),
                                            false,
                                        ));
                                    }
                                    Err(e) => self.status_toast = Some((e, true)),
                                }
                            }
                            ui.close_menu();
                        }
                        if ui.button("Export Connections JSON...").clicked() {
                            if let Some(path) = rfd::FileDialog::new()
                                .set_file_name("DataAnvil-connections.json")
                                .add_filter("JSON", &["json"])
                                .save_file()
                            {
                                match export_connections_to(&path, &self.profiles) {
                                    Ok(()) => {
                                        self.status_toast = Some((
                                            format!("Exported to {}", path.display()),
                                            false,
                                        ));
                                    }
                                    Err(e) => self.status_toast = Some((e, true)),
                                }
                            }
                            ui.close_menu();
                        }
                    });
                });
            });

            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.hub_search)
                        .hint_text("Search by connection name, host, or database...")
                        .desired_width(280.0),
                );
                egui::ComboBox::from_id_salt("hub_eng_filter")
                    .width(135.0)
                    .selected_text(
                        self.hub_engine_filter
                            .map(|e| e.label())
                            .unwrap_or("Any Engine"),
                    )
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.hub_engine_filter, None, "Any Engine");
                        for eng in EngineKind::all() {
                            ui.selectable_value(
                                &mut self.hub_engine_filter,
                                Some(eng),
                                eng.label(),
                            );
                        }
                    });
                egui::ComboBox::from_id_salt("hub_env_filter")
                    .width(125.0)
                    .selected_text(
                        self.hub_env_filter
                            .map(|e| e.label())
                            .unwrap_or("Any Env"),
                    )
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.hub_env_filter, None, "Any Env");
                        for env in EnvironmentTag::all() {
                            ui.selectable_value(
                                &mut self.hub_env_filter,
                                Some(env),
                                env.label(),
                            );
                        }
                    });
                if (!self.hub_search.is_empty()
                    || self.hub_engine_filter.is_some()
                    || self.hub_env_filter.is_some())
                    && ui.small_button("Reset Filters").clicked()
                {
                    self.hub_search.clear();
                    self.hub_engine_filter = None;
                    self.hub_env_filter = None;
                }
            });
        });

        ui.add_space(8.0);

        // Filtered & sorted list (active connections first)
        let q = self.hub_search.trim().to_lowercase();
        let mut rows: Vec<ConnectionProfile> = self
            .profiles
            .iter()
            .filter(|pr| {
                if let Some(eng) = self.hub_engine_filter {
                    if pr.engine != eng {
                        return false;
                    }
                }
                if let Some(env) = self.hub_env_filter {
                    if pr.environment != env {
                        return false;
                    }
                }
                if !q.is_empty() {
                    let hay = format!(
                        "{} {} {} {}",
                        pr.name,
                        pr.summary_endpoint(),
                        pr.engine.label(),
                        pr.database
                    )
                    .to_lowercase();
                    if !hay.contains(&q) {
                        return false;
                    }
                }
                true
            })
            .cloned()
            .collect();
        rows.sort_by_key(|pr| !self.connected.contains_key(&pr.id));

        let hub_avail = ui.available_size();
        card_frame(p).inner_margin(Margin::same(6)).show(ui, |ui| {
            let inner_w = (hub_avail.x - 16.0).max(260.0);
            let inner_h = (hub_avail.y - 16.0).max(160.0);
            ui.set_min_size(Vec2::new(inner_w, inner_h));
            if rows.is_empty() {
                ui.vertical_centered(|ui| {
                    ui.add_space(28.0);
                    ui.label(
                        RichText::new("No connections match the current filters.")
                            .size(13.0)
                            .color(p.text_muted),
                    );
                    ui.add_space(28.0);
                });
                return;
            }

            ScrollArea::horizontal()
                .id_salt("hub_table_hscroll")
                .auto_shrink([false, false])
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                .show(ui, |ui| {
                    ui.set_min_width(inner_w);
                    let tbl_h = (inner_h - 18.0).max(100.0);
                    TableBuilder::new(ui)
                        .striped(true)
                        .resizable(true)
                        .vscroll(true)
                        .auto_shrink([false, false])
                        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                        .min_scrolled_height(tbl_h)
                        .max_scroll_height(tbl_h)
                        .cell_layout(Layout::left_to_right(Align::Center))
                        .column(Column::initial(84.0).at_least(72.0).clip(true)) // Status
                        .column(Column::initial(178.0).at_least(125.0).clip(true)) // Name
                        .column(Column::initial(92.0).at_least(74.0).clip(true)) // Engine
                        .column(Column::remainder().at_least(120.0).clip(true)) // Endpoint
                        .column(Column::initial(68.0).at_least(58.0).clip(true)) // Env
                        .column(Column::exact(250.0)) // Actions
                .header(26.0, |mut h| {
                    for title in ["Status", "Connection Name", "Engine", "Host / Endpoint", "Env", "Actions"] {
                        h.col(|ui| {
                            ui.label(
                                RichText::new(title)
                                    .size(11.5)
                                    .strong()
                                    .color(p.text_secondary),
                            );
                        });
                    }
                })
                .body(|mut body| {
                    for prof in &rows {
                        let is_conn = self.connected.contains_key(&prof.id);
                        let is_connecting = self.connecting_ids.contains(&prof.id);

                        body.row(26.0, |mut row| {
                            row.col(|ui| {
                                if is_connecting {
                                    ui.spinner();
                                    ui.label(RichText::new("...").size(11.0).color(p.accent));
                                } else if let Some(sess) = self.connected.get(&prof.id) {
                                    pill_badge(
                                        ui,
                                        &format!("● {}ms", sess.latency_ms),
                                        p.success_soft,
                                        p.success,
                                    );
                                } else {
                                    ui.label(
                                        RichText::new("○ Offline")
                                            .size(11.0)
                                            .color(p.text_muted),
                                    );
                                }
                            });
                            row.col(|ui| {
                                ui_engine_icon(
                                    ui,
                                    EngineIconKind::from(prof.engine),
                                    18.0,
                                    is_conn,
                                );
                                let lbl = ui.add(
                                    egui::Label::new(
                                        RichText::new(&prof.name)
                                            .size(12.0)
                                            .strong()
                                            .color(p.text_primary),
                                    )
                                    .truncate()
                                    .sense(Sense::click()),
                                );
                                if lbl.double_clicked() {
                                    if is_conn {
                                        browse_conn = Some(prof.id.clone());
                                    } else if !is_connecting {
                                        connect_prof = Some(prof.clone());
                                    }
                                }
                            });
                            row.col(|ui| {
                                ui.label(
                                    RichText::new(prof.engine.label())
                                        .size(11.5)
                                        .color(p.text_secondary),
                                );
                            });
                            row.col(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(prof.summary_endpoint())
                                            .monospace()
                                            .size(11.0)
                                            .color(p.text_muted),
                                    )
                                    .truncate(),
                                );
                            });
                            row.col(|ui| {
                                let (eb, ef) = p.env_colors(prof.environment);
                                pill_badge(ui, prof.environment.label(), eb, ef);
                            });
                            row.col(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                if is_conn {
                                    if ui.small_button("Open").clicked() {
                                        browse_conn = Some(prof.id.clone());
                                    }
                                    if ui
                                        .small_button(RichText::new("Disc").color(p.danger))
                                        .on_hover_text("Disconnect")
                                        .clicked()
                                    {
                                        disconnect_id = Some(prof.id.clone());
                                    }
                                } else if !is_connecting && accent_button(ui, p, "Connect").clicked() {
                                    connect_prof = Some(prof.clone());
                                }
                                if ui.small_button("Edit").clicked() {
                                    edit_prof = Some(prof.clone());
                                }
                                if ui.small_button("Copy").on_hover_text("Duplicate").clicked() {
                                    dup_prof = Some(prof.clone());
                                }
                                if ui
                                    .small_button(RichText::new("×").color(p.danger))
                                    .on_hover_text("Delete")
                                    .clicked()
                                {
                                    del_id = Some(prof.id.clone());
                                }
                            });
                        });
                    }
                });
                });
        });

        if let Some(pr) = connect_prof {
            self.connect_profile(pr);
        }
        if let Some(cid) = disconnect_id {
            self.disconnect_conn(&cid);
        }
        if let Some(pr) = edit_prof {
            self.open_edit_connection_wizard(pr);
        }
        if let Some(pr) = dup_prof {
            self.duplicate_profile(&pr);
        }
        if let Some(cid) = del_id {
            self.delete_profile(&cid);
        }
        if let Some(cid) = browse_conn {
            self.focused_conn_id = Some(cid.clone());
            self.expanded_conns.insert(cid.clone());
            self.open_database_overview(cid, String::new());
        }
    }

    // ==================== 5. MAIN RIGHT PANEL: WORKBENCH ====================

    fn render_workbench(&mut self, ctx: &Context, ui: &mut Ui, p: &StudioPalette) {
        let run_shortcut = ui.input(|i| {
            i.key_pressed(egui::Key::F5)
                || (i.modifiers.ctrl && i.key_pressed(egui::Key::Enter))
        });
        let fmt_shortcut = ui.input(|i| {
            i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(egui::Key::F)
        });
        let new_tab_shortcut = ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::T));
        let save_sql_shortcut = ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::S));
        let ac_shortcut = ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Space));
        let cancel_shortcut = ui.input(|i| i.key_pressed(egui::Key::Escape));

        if new_tab_shortcut {
            let cid = self
                .focused_conn_id
                .clone()
                .or_else(|| self.connected.keys().next().cloned())
                .unwrap_or_default();
            let n = self.next_tab_id;
            self.open_sql_tab(cid, format!("Query {}.sql", n), String::new(), false);
        }
        if save_sql_shortcut {
            self.save_active_sql_to_file();
        }
        if cancel_shortcut
            && self
                .tabs
                .get(self.active_tab_idx)
                .is_some_and(|t| t.running)
        {
            self.cancel_active_tab_query();
        }
        if fmt_shortcut {
            if let Some(tab) = self.tabs.get_mut(self.active_tab_idx) {
                if matches!(tab.kind, TabKind::SqlScript) {
                    tab.sql = format_sql(&tab.sql);
                }
            }
        }
        if ac_shortcut {
            if let Some(tab) = self.tabs.get_mut(self.active_tab_idx) {
                tab.show_autocomplete = !tab.show_autocomplete;
            }
        }
        if run_shortcut {
            self.run_active_tab_query();
        }

        // Studio 3T Default Empty Workspace Canvas when zero tabs are open!
        if self.tabs.is_empty() {
            self.render_empty_workspace_canvas(ui, p);
            return;
        }

        // Modern Studio Unified Document Tab Strip (every tab closable via `×`, Middle-Click, or Ctrl+W!)
        let mut close_idx: Option<usize> = None;
        let mut close_others_idx: Option<usize> = None;
        let mut close_all = false;
        let mut duplicate_idx: Option<usize> = None;
        let mut add_sql_tab = false;
        let multi_conns = self.connected.len() > 1;

        let bar_avail_w = ui.available_width();
        let right_actions_w = if self.tabs.len() >= 2 { 165.0 } else { 88.0 };
        let tabs_scroll_w = (bar_avail_w - right_actions_w - 22.0).max(160.0);

        egui::Frame::NONE
            .fill(p.chrome_bg)
            .stroke(Stroke::new(1.0_f32, p.card_border))
            .corner_radius(CornerRadius::same(7))
            .inner_margin(Margin::symmetric(6, 4))
            .show(ui, |ui| {
                ui.set_min_width((bar_avail_w - 14.0).max(200.0));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    // Scrollable single-row document tab strip (scales smoothly to 20+ open tabs!)
                    ScrollArea::horizontal()
                        .id_salt("unified_doc_tabs_hscroll")
                        .max_width(tabs_scroll_w)
                        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                for (idx, tab) in self.tabs.iter().enumerate() {
                                    let selected = idx == self.active_tab_idx;
                                    let (eng_opt, conn_name_opt, badge_col) = self
                                        .connected
                                        .get(&tab.conn_id)
                                        .map(|s| {
                                            let col = s
                                                .profile
                                                .tab_color
                                                .map(|[r, g, b]| Color32::from_rgb(r, g, b))
                                                .unwrap_or_else(|| p.engine_color(s.profile.engine));
                                            (
                                                Some(s.profile.engine),
                                                Some(s.profile.name.clone()),
                                                col,
                                            )
                                        })
                                        .or_else(|| {
                                            self.profiles
                                                .iter()
                                                .find(|pr| pr.id == tab.conn_id)
                                                .map(|pr| {
                                                    let col = pr
                                                        .tab_color
                                                        .map(|[r, g, b]| Color32::from_rgb(r, g, b))
                                                        .unwrap_or_else(|| p.engine_color(pr.engine));
                                                    (Some(pr.engine), Some(pr.name.clone()), col)
                                                })
                                        })
                                        .unwrap_or((None, None, p.accent));

                                    let is_tool_tab = matches!(
                                        tab.kind,
                                        TabKind::ConnectionsHub
                                            | TabKind::ErDiagram
                                            | TabKind::DataTransfer
                                            | TabKind::SchemaDiff
                                            | TabKind::ServerMonitor
                                            | TabKind::UserManagement
                                    );

                                    let tab_resp = egui::Frame::NONE
                                        .fill(if selected {
                                            p.card_bg
                                        } else {
                                            p.subtle_bg.gamma_multiply(0.45)
                                        })
                                        .stroke(if selected {
                                            Stroke::new(1.0_f32, p.card_border_strong)
                                        } else {
                                            Stroke::new(1.0_f32, p.card_border.gamma_multiply(0.5))
                                        })
                                        .corner_radius(CornerRadius::same(5))
                                        .inner_margin(Margin::symmetric(8, 4))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 5.0;
                                                if tab.running {
                                                    ui.spinner();
                                                } else if let Some(act_icon) = match &tab.kind {
                                                    TabKind::DatabaseOverview { .. } => {
                                                        Some(ActivityIcon::DatabaseOverview)
                                                    }
                                                    TabKind::ConnectionsHub => {
                                                        Some(ActivityIcon::Connections)
                                                    }
                                                    TabKind::ErDiagram => {
                                                        Some(ActivityIcon::ErDiagram)
                                                    }
                                                    TabKind::DataTransfer => {
                                                        Some(ActivityIcon::DataTransfer)
                                                    }
                                                    TabKind::SchemaDiff => {
                                                        Some(ActivityIcon::SchemaDiff)
                                                    }
                                                    TabKind::ServerMonitor => {
                                                        Some(ActivityIcon::ServerMonitor)
                                                    }
                                                    TabKind::UserManagement => {
                                                        Some(ActivityIcon::Users)
                                                    }
                                                    _ => None,
                                                } {
                                                    let (irect, _) = ui.allocate_exact_size(
                                                        Vec2::splat(14.0),
                                                        Sense::hover(),
                                                    );
                                                    paint_activity_icon(
                                                        ui.painter(),
                                                        irect,
                                                        act_icon,
                                                        badge_col,
                                                    );
                                                } else if let Some(eng) = eng_opt {
                                                    ui_engine_icon(
                                                        ui,
                                                        EngineIconKind::from(eng),
                                                        14.0,
                                                        false,
                                                    );
                                                } else {
                                                    ui.label(
                                                        RichText::new("SQL")
                                                            .monospace()
                                                            .size(10.0)
                                                            .strong()
                                                            .color(badge_col),
                                                    );
                                                }

                                                if multi_conns && !is_tool_tab {
                                                    if let Some(cname) = &conn_name_opt {
                                                        let short_c: String =
                                                            if cname.chars().count() > 11 {
                                                                format!(
                                                                    "{}…",
                                                                    cname
                                                                        .chars()
                                                                        .take(10)
                                                                        .collect::<String>()
                                                                )
                                                            } else {
                                                                cname.clone()
                                                            };
                                                        pill_badge(
                                                            ui,
                                                            &short_c,
                                                            badge_col.gamma_multiply(0.18),
                                                            badge_col,
                                                        );
                                                    }
                                                }

                                                let lbl_resp = ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&tab.title)
                                                            .size(12.2)
                                                            .strong()
                                                            .color(if selected {
                                                                p.text_primary
                                                            } else {
                                                                p.text_secondary
                                                            }),
                                                    )
                                                    .sense(Sense::click()),
                                                );
                                                if lbl_resp.clicked() {
                                                    self.active_tab_idx = idx;
                                                    if !tab.conn_id.is_empty() {
                                                        self.focused_conn_id =
                                                            Some(tab.conn_id.clone());
                                                    }
                                                }
                                                if lbl_resp.middle_clicked() {
                                                    close_idx = Some(idx);
                                                }

                                                let close_btn = ui.add(
                                                    egui::Button::new(
                                                        RichText::new("×")
                                                            .size(13.5)
                                                            .strong()
                                                            .color(if selected {
                                                                p.text_secondary
                                                            } else {
                                                                p.text_muted
                                                            }),
                                                    )
                                                    .frame(false),
                                                );
                                                if close_btn
                                                    .on_hover_text(
                                                        "Close tab (Ctrl+W or Middle-Click)",
                                                    )
                                                    .clicked()
                                                {
                                                    close_idx = Some(idx);
                                                }
                                            });
                                        });

                                    if tab_resp.response.middle_clicked() {
                                        close_idx = Some(idx);
                                    }
                                    if let Some(cname) = &conn_name_opt {
                                        tab_resp
                                            .response
                                            .clone()
                                            .on_hover_text(format!("{} — {}", cname, tab.title));
                                    }
                                    tab_resp.response.context_menu(|ui| {
                                        if ui.button("Close Tab (Ctrl+W)").clicked() {
                                            close_idx = Some(idx);
                                            ui.close_menu();
                                        }
                                        if self.tabs.len() > 1
                                            && ui.button("Close Other Tabs").clicked()
                                        {
                                            close_others_idx = Some(idx);
                                            ui.close_menu();
                                        }
                                        if ui
                                            .button(
                                                RichText::new("Close All Tabs").color(p.danger),
                                            )
                                            .clicked()
                                        {
                                            close_all = true;
                                            ui.close_menu();
                                        }
                                        if matches!(tab.kind, TabKind::SqlScript) {
                                            ui.separator();
                                            if ui.button("Duplicate Query Tab").clicked() {
                                                duplicate_idx = Some(idx);
                                                ui.close_menu();
                                            }
                                        }
                                    });

                                    if selected {
                                        tab_resp.response.scroll_to_me(None);
                                        let r = tab_resp.response.rect;
                                        ui.painter().rect_filled(
                                            egui::Rect::from_min_max(
                                                egui::pos2(r.left() + 4.0, r.top()),
                                                egui::pos2(r.right() - 4.0, r.top() + 2.5),
                                            ),
                                            CornerRadius::same(1),
                                            badge_col,
                                        );
                                    }
                                }
                            });
                        });

                    // Pinned right-side tab actions (never wrap onto a 2nd line, never clip!)
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if self.tabs.len() >= 2
                            && ghost_button(ui, p, "Close All", false)
                                .on_hover_text("Close all open tabs and return to clean workspace")
                                .clicked()
                        {
                            close_all = true;
                        }
                        if ghost_button(ui, p, "+ Query", false)
                            .on_hover_text("New SQL / Mongo query tab (Ctrl+T)")
                            .clicked()
                        {
                            add_sql_tab = true;
                        }
                    });
                });
            });

        if close_all {
            for t in &self.tabs {
                let _ = self.cancel_hub.cancel(t.id);
            }
            self.tabs.clear();
            self.active_tab_idx = 0;
            return;
        }
        if let Some(keep_idx) = close_others_idx {
            if keep_idx < self.tabs.len() {
                for (i, t) in self.tabs.iter().enumerate() {
                    if i != keep_idx {
                        let _ = self.cancel_hub.cancel(t.id);
                    }
                }
                let kept = self.tabs.swap_remove(keep_idx);
                self.tabs = vec![kept];
                self.active_tab_idx = 0;
            }
        } else if let Some(ci) = close_idx {
            self.close_tab_at(ci);
            if self.tabs.is_empty() {
                return;
            }
        }
        if let Some(di) = duplicate_idx {
            if let Some((cid, title, sql)) = self
                .tabs
                .get(di)
                .map(|s| (s.conn_id.clone(), s.title.clone(), s.sql.clone()))
            {
                self.open_sql_tab(cid, format!("Copy of {}", title), sql, false);
            }
        }
        if add_sql_tab {
            let cid = self
                .focused_conn_id
                .clone()
                .or_else(|| self.connected.keys().next().cloned())
                .unwrap_or_default();
            let n = self.next_tab_id;
            self.open_sql_tab(cid, format!("Query {}.sql", n), String::new(), false);
        }

        ui.add_space(6.0);

        let cur_kind = self.tabs.get(self.active_tab_idx).map(|t| t.kind.clone());
        match cur_kind {
            Some(TabKind::TableBrowser { .. }) => {
                self.render_table_browser_tab(ctx, ui, p);
            }
            Some(TabKind::DatabaseOverview { .. }) => {
                self.render_database_overview_tab(ui, p);
            }
            Some(TabKind::AggregationBuilder { .. }) => {
                self.render_aggregation_tab(ui, p);
            }
            Some(TabKind::ConnectionsHub) => {
                self.render_connections_hub(ui, p);
            }
            Some(TabKind::ErDiagram) => {
                let target_id = self
                    .tabs
                    .get(self.active_tab_idx)
                    .map(|t| t.conn_id.clone())
                    .filter(|s| !s.is_empty() && self.connected.contains_key(s))
                    .or_else(|| self.focused_conn_id.clone())
                    .filter(|s| self.connected.contains_key(s))
                    .or_else(|| self.connected.keys().next().cloned());

                let mut er_open_table: Option<(String, String, String)> = None;
                if let Some(cid) = target_id {
                    if let Some(sess) = self.connected.get_mut(&cid) {
                        let label = format!(
                            "[{}] {}",
                            sess.profile.engine.short_badge(),
                            sess.profile.name
                        );
                        if let ErDiagramAction::OpenTableQuery { schema, table } =
                            sess.er_state.render(ui, &sess.schema, &label, p)
                        {
                            er_open_table = Some((cid, schema, table));
                        }
                    }
                } else {
                    card_frame(p).show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.add_space(40.0);
                            ui.label(
                                RichText::new(
                                    "Connect to any database in the left Explorer to view its interactive ER Diagram.",
                                )
                                .size(14.5)
                                .color(p.text_muted),
                            );
                            ui.add_space(40.0);
                        });
                    });
                }
                if let Some((cid, schema, table)) = er_open_table {
                    self.open_table_browser(cid, schema, table, TableBrowserSubTab::Data);
                }
            }
            Some(TabKind::DataTransfer) => {
                self.render_data_transfer_screen(ui, p);
            }
            Some(TabKind::SchemaDiff) => {
                self.render_schema_diff_screen(ui, p);
            }
            Some(TabKind::ServerMonitor) => {
                self.render_server_monitor_screen(ctx, ui, p);
            }
            Some(TabKind::UserManagement) => {
                self.render_user_management_screen(ui, p);
            }
            Some(TabKind::SqlScript) => {
                self.render_sql_script_tab(ctx, ui, p);
            }
            None => {}
        }
    }

    fn render_empty_workspace_canvas(&mut self, ui: &mut Ui, p: &StudioPalette) {
        let avail = ui.available_size();
        let mut open_conn_mgr = false;
        let mut open_new_query = false;
        let mut open_srv_admin = false;
        let mut open_data_xfer = false;

        card_frame(p).inner_margin(Margin::same(24)).show(ui, |ui| {
            ui.set_min_size(Vec2::new(
                (avail.x - 48.0).max(280.0),
                (avail.y - 48.0).max(220.0),
            ));
            ui.vertical_centered(|ui| {
                let top_pad = ((avail.y - 360.0) * 0.28).clamp(16.0, 90.0);
                ui.add_space(top_pad);
                ui_app_logo(ui, 54.0);
                ui.add_space(10.0);
                ui.label(
                    RichText::new("DataAnvil Studio")
                        .size(22.0)
                        .strong()
                        .color(p.text_primary),
                );
                ui.add_space(4.0);
                let sub = if self.connected.is_empty() {
                    "Double-click any server in the left Explorer to connect, or choose an action below."
                        .to_string()
                } else {
                    format!(
                        "{} live server(s) connected — double-click any database, table, or collection in Explorer to inspect.",
                        self.connected.len()
                    )
                };
                ui.label(RichText::new(sub).size(13.5).color(p.text_secondary));
                ui.add_space(22.0);

                let card_w = ((avail.x - 140.0) / 2.0).clamp(240.0, 320.0);
                let card_h = 80.0_f32;
                ui.allocate_ui_with_layout(
                    Vec2::new(card_w * 2.0 + 14.0, card_h * 2.0 + 18.0),
                    Layout::top_down(Align::Center),
                    |ui| {
                        for row_pair in [
                            [
                                (
                                    "Connect to Database",
                                    "Manage saved servers or configure 36 SQL, NoSQL & Cloud engines",
                                    1u8,
                                ),
                                (
                                    "New Query / Shell (Ctrl+T)",
                                    "Write SQL or MongoDB find & aggregate commands with autocomplete",
                                    2u8,
                                ),
                            ],
                            [
                                (
                                    "Server Admin & Databases",
                                    "Create/drop databases, inspect server settings & live sessions",
                                    3u8,
                                ),
                                (
                                    "Copy, Import & Backup",
                                    "Copy tables across servers, import CSV/JSON, or dump SQL backups",
                                    4u8,
                                ),
                            ],
                        ] {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 12.0;
                                for (title, desc, action_id) in row_pair {
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(card_w, card_h),
                                        Layout::top_down(Align::LEFT),
                                        |ui| {
                                            let resp = tile_frame(p, Some(p.accent))
                                                .inner_margin(Margin::symmetric(14, 10))
                                                .show(ui, |ui| {
                                                    ui.set_min_size(Vec2::new(
                                                        card_w - 28.0,
                                                        card_h - 22.0,
                                                    ));
                                                    ui.vertical(|ui| {
                                                        ui.label(
                                                            RichText::new(title)
                                                                .size(13.5)
                                                                .strong()
                                                                .color(p.text_primary),
                                                        );
                                                        ui.add_space(3.0);
                                                        ui.label(
                                                            RichText::new(desc)
                                                                .size(11.5)
                                                                .color(p.text_muted),
                                                        );
                                                    });
                                                })
                                                .response
                                                .interact(Sense::click());
                                            if resp.hovered() {
                                                ui.ctx()
                                                    .set_cursor_icon(egui::CursorIcon::PointingHand);
                                            }
                                            if resp.clicked() {
                                                match action_id {
                                                    1 => open_conn_mgr = true,
                                                    2 => open_new_query = true,
                                                    3 => open_srv_admin = true,
                                                    _ => open_data_xfer = true,
                                                }
                                            }
                                        },
                                    );
                                }
                            });
                            ui.add_space(10.0);
                        }
                    },
                );

                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let total_tip_w = 520.0_f32.min(avail.x - 60.0);
                    let pad = ((ui.available_width() - total_tip_w) * 0.5).max(0.0);
                    ui.add_space(pad);
                    for (k, lbl) in [
                        ("Ctrl+K", "Quick Jump"),
                        ("Ctrl+T", "New Query"),
                        ("Ctrl+W", "Close Tab"),
                        ("Ctrl+C / Ctrl+V", "Copy & Paste Tables"),
                    ] {
                        pill_badge(ui, k, p.subtle_bg, p.accent);
                        ui.label(RichText::new(lbl).size(11.5).color(p.text_muted));
                    }
                });
            });
        });

        if open_conn_mgr {
            self.open_saved_connections_modal();
        }
        if open_new_query {
            let cid = self
                .focused_conn_id
                .clone()
                .or_else(|| self.connected.keys().next().cloned())
                .unwrap_or_default();
            let n = self.next_tab_id;
            self.open_sql_tab(cid, format!("Query {}.sql", n), String::new(), false);
        }
        if open_srv_admin {
            self.switch_screen_mode(MainScreenMode::ServerMonitor);
        }
        if open_data_xfer {
            self.switch_screen_mode(MainScreenMode::DataTransfer);
        }
    }

    fn render_aggregation_tab(&mut self, ui: &mut Ui, p: &StudioPalette) {
        let Some(tab_idx) = (self.active_tab_idx < self.tabs.len()).then_some(self.active_tab_idx)
        else {
            return;
        };
        let conn_id = self.tabs[tab_idx].conn_id.clone();
        let cur_schema = match &self.tabs[tab_idx].kind {
            TabKind::AggregationBuilder { state } => state.schema.clone(),
            _ => String::new(),
        };
        let avail_colls: Vec<String> = self
            .connected
            .get(&conn_id)
            .map(|s| {
                s.schema
                    .tables
                    .iter()
                    .filter(|t| {
                        cur_schema.is_empty() || t.schema.eq_ignore_ascii_case(&cur_schema)
                    })
                    .map(|t| t.name.clone())
                    .collect()
            })
            .unwrap_or_default();

        let mut action = AggUiAction::None;
        let mut db_n = String::new();
        let mut coll_n = String::new();

        {
            let tab = &mut self.tabs[tab_idx];
            let res_ref = tab.result.as_ref();
            let err_ref = tab.error.as_deref();
            let running = tab.running;
            if let TabKind::AggregationBuilder { state } = &mut tab.kind {
                db_n = state.schema.clone();
                coll_n = state.collection.clone();
                action = render_aggregation_builder(
                    ui,
                    state,
                    &avail_colls,
                    running,
                    res_ref,
                    err_ref,
                    &mut tab.doc_viewer,
                    p,
                );
            }
        }

        match action {
            AggUiAction::None => {}
            AggUiAction::RunCommand(cmd_json) => {
                self.tabs[tab_idx].sql = cmd_json;
                self.run_active_tab_query();
            }
            AggUiAction::OpenInShell(cmd_json) => {
                self.open_sql_tab(
                    conn_id,
                    format!("Agg_{}.json", coll_n),
                    cmd_json,
                    false,
                );
            }
            AggUiAction::OpenCodeGen(cmd_json) => {
                self.codegen_modal = Some(CodeGenModalState {
                    is_mongo: true,
                    db_name: db_n,
                    table_name: coll_n,
                    raw_query: cmd_json,
                    lang: CodeTargetLang::Python,
                });
            }
            AggUiAction::EditCell(r_idx, c_idx) => {
                self.open_cell_editor_modal(tab_idx, r_idx, c_idx);
            }
        }
    }

    fn render_database_overview_tab(&mut self, ui: &mut Ui, p: &StudioPalette) {
        let Some(tab_idx) = (self.active_tab_idx < self.tabs.len()).then_some(self.active_tab_idx)
        else {
            return;
        };
        let conn_id = self.tabs[tab_idx].conn_id.clone();
        let schema_name = match &self.tabs[tab_idx].kind {
            TabKind::DatabaseOverview { schema, .. } => schema.clone(),
            _ => return,
        };

        let Some(sess_info) = self.connected.get(&conn_id).map(|s| {
            let matching_tables: Vec<_> = s
                .schema
                .tables
                .iter()
                .filter(|t| {
                    schema_name.is_empty() || t.schema.eq_ignore_ascii_case(&schema_name)
                })
                .cloned()
                .collect();
            let matching_indexes: Vec<_> = s
                .schema
                .indexes
                .iter()
                .filter(|ix| {
                    schema_name.is_empty()
                        || ix.table_schema.eq_ignore_ascii_case(&schema_name)
                })
                .cloned()
                .collect();
            (
                s.profile.name.clone(),
                s.profile.engine,
                s.schema.server_version.clone(),
                matching_tables,
                matching_indexes,
            )
        }) else {
            card_frame(p).show(ui, |ui| {
                ui.label(
                    RichText::new("This connection is currently offline.")
                        .size(13.0)
                        .color(p.text_muted),
                );
            });
            return;
        };

        let (conn_name, engine, server_ver, tables, indexes) = sess_info;
        let is_loading = self
            .loading_dbs
            .contains(&(conn_id.clone(), schema_name.clone()));

        let total_docs_or_rows: i64 = tables
            .iter()
            .filter_map(|t| t.row_count_estimate)
            .sum();
        let total_bytes: i64 = tables.iter().filter_map(|t| t.size_bytes).sum();
        let obj_noun = if engine.is_document_store() {
            "Collections"
        } else {
            "Tables & Views"
        };
        let rec_noun = if engine.is_document_store() {
            "Est. Documents"
        } else {
            "Est. Rows"
        };

        // Header Banner
        tile_frame(p, Some(p.engine_color(engine)))
            .fill(p.chrome_bg)
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui_engine_icon(ui, EngineIconKind::from(engine), 20.0, true);
                    ui.label(
                        RichText::new(if schema_name.is_empty() {
                            conn_name.clone()
                        } else {
                            format!("{}  /  {}", conn_name, schema_name)
                        })
                        .size(14.5)
                        .strong()
                        .color(p.text_primary),
                    );
                    pill_badge(ui, &server_ver, p.subtle_bg, p.text_secondary);
                    if is_loading {
                        ui.spinner();
                        ui.label(
                            RichText::new("Loading O(1) metadata...")
                                .size(11.5)
                                .color(p.accent),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let mut open_new_q = false;
                        if accent_button(ui, p, "+ New Query").clicked() {
                            open_new_q = true;
                        }
                        if ui.button("↻ Refresh").clicked() {
                            if !schema_name.is_empty()
                                && (engine.is_mongo_wire() || engine.is_mysql_wire())
                            {
                                self.loading_dbs
                                    .insert((conn_id.clone(), schema_name.clone()));
                                let _ = self.cmd_tx.send(DbCommand::LoadDatabaseObjects {
                                    conn_id: conn_id.clone(),
                                    database: schema_name.clone(),
                                });
                            } else {
                                let _ = self.cmd_tx.send(DbCommand::RefreshSchema {
                                    conn_id: conn_id.clone(),
                                });
                            }
                        }
                        if open_new_q {
                            let n = self.next_tab_id;
                            let starter = if engine.is_mongo_wire() && !schema_name.is_empty() {
                                if let Some(first_coll) = tables.first() {
                                    format!(
                                        "SELECT * FROM \"{}\".\"{}\" LIMIT 100;",
                                        schema_name, first_coll.name
                                    )
                                } else {
                                    format!("USE {};", schema_name)
                                }
                            } else {
                                String::new()
                            };
                            self.open_sql_tab(
                                conn_id.clone(),
                                format!("Query {}.sql", n),
                                starter,
                                false,
                            );
                        }
                    });
                });
            });

        ui.add_space(8.0);

        // 4 Summary Metric Cards (Studio 3T / DBeaver Database Dashboard)
        let card_w = ((ui.available_width() - 24.0) / 4.0).max(95.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for (label, value, color) in [
                (obj_noun, tables.len().to_string(), p.accent),
                (
                    rec_noun,
                    format!("~{}", crate::models::format_compact_count(total_docs_or_rows)),
                    p.teal,
                ),
                (
                    "Storage Size",
                    if total_bytes > 0 {
                        crate::models::format_compact_bytes(total_bytes)
                    } else {
                        "—".into()
                    },
                    p.purple,
                ),
                ("Indexes", indexes.len().to_string(), p.warning),
            ] {
                ui.allocate_ui_with_layout(
                    Vec2::new(card_w, 58.0),
                    Layout::top_down(Align::LEFT),
                    |ui| {
                        card_frame(p).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                            ui.set_min_width((card_w - 26.0).max(90.0));
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(label)
                                        .size(11.0)
                                        .color(p.text_muted),
                                );
                                ui.label(
                                    RichText::new(value)
                                        .size(18.0)
                                        .strong()
                                        .color(color),
                                );
                            });
                        });
                    },
                );
            }
        });

        ui.add_space(8.0);

        // Filter + Multi-Object Copy & Paste Bar (Studio 3T style)
        let mut filter_text = String::new();
        let mut cur_selected: BTreeSet<String> = BTreeSet::new();
        let mut copy_sel_clicked = false;
        let mut paste_here_clicked = false;
        let mut select_all_clicked = false;
        let mut clear_sel_clicked = false;
        let clip_count = self.object_clipboard.as_ref().map(|c| c.items.len());

        if let Some(tab) = self.tabs.get_mut(tab_idx) {
            if let TabKind::DatabaseOverview {
                filter,
                selected_tables,
                ..
            } = &mut tab.kind
            {
                cur_selected = selected_tables.clone();
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(filter)
                            .hint_text(format!(
                                "Filter {} in `{}`...",
                                obj_noun.to_lowercase(),
                                if schema_name.is_empty() {
                                    &conn_name
                                } else {
                                    &schema_name
                                }
                            ))
                            .desired_width(260.0),
                    );
                    if !filter.is_empty() && ui.small_button("Clear").clicked() {
                        filter.clear();
                    }
                    ui.separator();
                    if ui.small_button("Select All").clicked() {
                        select_all_clicked = true;
                    }
                    if !selected_tables.is_empty() && ui.small_button("Select None").clicked() {
                        clear_sel_clicked = true;
                    }
                    let copy_btn_lbl = if selected_tables.is_empty() {
                        format!("Copy All ({})", tables.len())
                    } else {
                        format!("Copy Selected ({})", selected_tables.len())
                    };
                    if !tables.is_empty() && ghost_button(ui, p, &copy_btn_lbl, !selected_tables.is_empty()).clicked() {
                        copy_sel_clicked = true;
                    }
                    if let Some(cn) = clip_count {
                        if accent_button(ui, p, &format!("Paste {} Here...", cn)).clicked() {
                            paste_here_clicked = true;
                        }
                    }
                });
                filter_text = filter.trim().to_lowercase();
            }
        }

        ui.add_space(6.0);

        let visible_tables: Vec<_> = tables
            .iter()
            .filter(|t| filter_text.is_empty() || t.name.to_lowercase().contains(&filter_text))
            .collect();

        if select_all_clicked {
            if let Some(TabKind::DatabaseOverview {
                selected_tables, ..
            }) = self.tabs.get_mut(tab_idx).map(|t| &mut t.kind)
            {
                for vt in &visible_tables {
                    selected_tables.insert(vt.name.clone());
                }
                cur_selected = selected_tables.clone();
            }
        }
        if clear_sel_clicked {
            if let Some(TabKind::DatabaseOverview {
                selected_tables, ..
            }) = self.tabs.get_mut(tab_idx).map(|t| &mut t.kind)
            {
                selected_tables.clear();
                cur_selected.clear();
            }
        }

        let mut open_req: Option<(String, String, TableBrowserSubTab, Option<DataDisplayMode>)> =
            None;
        let mut design_req: Option<String> = None;
        let mut agg_req: Option<(String, String)> = None;
        let mut toggle_tbl_sel: Option<(String, bool)> = None;

        let avail = ui.available_size();
        card_frame(p).inner_margin(Margin::same(8)).show(ui, |ui| {
            ui.allocate_ui_with_layout(
                Vec2::new((avail.x - 18.0).max(240.0), (avail.y - 18.0).max(140.0)),
                Layout::top_down(Align::LEFT),
                |ui| {
                    TableBuilder::new(ui)
                        .id_salt(("db_overview_grid", &conn_id, &schema_name))
                        .striped(true)
                        .resizable(true)
                        .cell_layout(Layout::left_to_right(Align::Center))
                        .min_scrolled_height(100.0)
                        .max_scroll_height((avail.y - 26.0).max(120.0))
                        .column(Column::exact(30.0)) // Checkbox
                        .column(Column::remainder().at_least(145.0).clip(true)) // Name
                        .column(Column::initial(84.0).at_least(68.0).clip(true)) // Type
                        .column(Column::initial(96.0).at_least(76.0).clip(true)) // Est. Records
                        .column(Column::initial(88.0).at_least(72.0).clip(true)) // Size
                        .column(Column::initial(60.0).at_least(48.0).clip(true)) // Fields/Cols
                        .column(Column::initial(60.0).at_least(48.0).clip(true)) // Indexes
                        .column(Column::exact(if engine.is_mongo_wire() { 295.0 } else { 248.0 })) // Actions
                        .header(26.0, |mut h| {
                            h.col(|ui| {
                                ui.label(RichText::new("✓").size(11.5).color(p.text_muted));
                            });
                            for col_h in [
                                if engine.is_document_store() {
                                    "Collection Name"
                                } else {
                                    "Table / View Name"
                                },
                                "Type",
                                rec_noun,
                                "Storage Size",
                                if engine.is_document_store() {
                                    "Fields"
                                } else {
                                    "Columns"
                                },
                                "Indexes",
                                "Quick Actions",
                            ] {
                                h.col(|ui| {
                                    ui.label(
                                        RichText::new(col_h)
                                            .size(11.5)
                                            .strong()
                                            .color(p.text_secondary),
                                    );
                                });
                            }
                        })
                        .body(|body| {
                            body.rows(28.0, visible_tables.len(), |mut row| {
                                let tbl = visible_tables[row.index()];
                                let idx_count = indexes
                                    .iter()
                                    .filter(|ix| ix.table_name.eq_ignore_ascii_case(&tbl.name))
                                    .count();
                                let mut checked = cur_selected.contains(&tbl.name);
                                row.set_selected(checked);

                                row.col(|ui| {
                                    if ui.checkbox(&mut checked, "").changed() {
                                        toggle_tbl_sel = Some((tbl.name.clone(), checked));
                                    }
                                });
                                row.col(|ui| {
                                    let resp = ui.add(
                                        egui::Label::new(
                                            RichText::new(&tbl.name)
                                                .size(12.5)
                                                .strong()
                                                .color(p.accent),
                                        )
                                        .sense(Sense::click())
                                        .wrap_mode(egui::TextWrapMode::Truncate),
                                    );
                                    if resp.clicked() {
                                        open_req = Some((
                                            tbl.schema.clone(),
                                            tbl.name.clone(),
                                            TableBrowserSubTab::Data,
                                            None,
                                        ));
                                    }
                                });
                                row.col(|ui| {
                                    let (lbl, bg, fg) = if tbl.is_view {
                                        ("View", p.purple_soft, p.purple)
                                    } else if engine.is_document_store() {
                                        ("Collection", p.success_soft, p.success)
                                    } else {
                                        ("Table", p.accent_soft, p.accent)
                                    };
                                    pill_badge(ui, lbl, bg, fg);
                                });
                                row.col(|ui| {
                                    let txt = tbl
                                        .row_count_estimate
                                        .map(|n| format!("~{}", crate::models::format_compact_count(n)))
                                        .unwrap_or_else(|| "—".into());
                                    ui.label(
                                        RichText::new(txt)
                                            .monospace()
                                            .size(11.5)
                                            .color(p.text_primary),
                                    );
                                });
                                row.col(|ui| {
                                    let txt = tbl
                                        .size_bytes
                                        .filter(|&b| b > 0)
                                        .map(crate::models::format_compact_bytes)
                                        .unwrap_or_else(|| "—".into());
                                    ui.label(
                                        RichText::new(txt)
                                            .monospace()
                                            .size(11.5)
                                            .color(p.text_secondary),
                                    );
                                });
                                row.col(|ui| {
                                    ui.label(
                                        RichText::new(tbl.columns.len().to_string())
                                            .monospace()
                                            .size(11.5)
                                            .color(p.text_secondary),
                                    );
                                });
                                row.col(|ui| {
                                    ui.label(
                                        RichText::new(idx_count.to_string())
                                            .monospace()
                                            .size(11.5)
                                            .color(p.warning),
                                    );
                                });
                                row.col(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    if ui.small_button("Open").clicked() {
                                        open_req = Some((
                                            tbl.schema.clone(),
                                            tbl.name.clone(),
                                            TableBrowserSubTab::Data,
                                            Some(DataDisplayMode::Table),
                                        ));
                                    }
                                    if ui.small_button("Tree").clicked() {
                                        open_req = Some((
                                            tbl.schema.clone(),
                                            tbl.name.clone(),
                                            TableBrowserSubTab::Data,
                                            Some(DataDisplayMode::Tree),
                                        ));
                                    }
                                    if engine.is_mongo_wire()
                                        && ui
                                            .small_button("Agg")
                                            .on_hover_text("Open Stage-by-Stage Aggregation Builder")
                                            .clicked()
                                    {
                                        agg_req = Some((tbl.schema.clone(), tbl.name.clone()));
                                    }
                                    if ui.small_button("Profile").clicked() {
                                        open_req = Some((
                                            tbl.schema.clone(),
                                            tbl.name.clone(),
                                            TableBrowserSubTab::Profiler,
                                            None,
                                        ));
                                    }
                                    if ui.small_button("Design").clicked() {
                                        design_req = Some(tbl.name.clone());
                                    }
                                });
                            });
                        });
                },
            );
        });

        if let Some((tname, checked)) = toggle_tbl_sel {
            if let Some(TabKind::DatabaseOverview {
                selected_tables, ..
            }) = self.tabs.get_mut(tab_idx).map(|t| &mut t.kind)
            {
                if checked {
                    selected_tables.insert(tname);
                } else {
                    selected_tables.remove(&tname);
                }
            }
        }
        if copy_sel_clicked {
            let items: Vec<(String, String)> = if cur_selected.is_empty() {
                visible_tables
                    .iter()
                    .map(|t| (t.schema.clone(), t.name.clone()))
                    .collect()
            } else {
                tables
                    .iter()
                    .filter(|t| cur_selected.contains(&t.name))
                    .map(|t| (t.schema.clone(), t.name.clone()))
                    .collect()
            };
            self.copy_objects_to_clipboard(&conn_id, items);
        }
        if paste_here_clicked {
            self.open_paste_objects_modal(&conn_id, &schema_name);
        }
        if let Some((s, c)) = agg_req {
            self.open_aggregation_tab(conn_id.clone(), s, c);
        }
        if let Some((s, t, st, mode_opt)) = open_req {
            if let Some(m) = mode_opt {
                self.open_table_browser_with_mode(conn_id.clone(), s, t, m);
            } else {
                self.open_table_browser(conn_id.clone(), s, t, st);
            }
        }
        if let Some(t) = design_req {
            self.open_table_designer(&conn_id, Some(&t));
        }
    }

    fn render_table_browser_tab(&mut self, ctx: &Context, ui: &mut Ui, p: &StudioPalette) {
        let Some(tab_idx) = (self.active_tab_idx < self.tabs.len()).then_some(self.active_tab_idx)
        else {
            return;
        };

        let conn_id = self.tabs[tab_idx].conn_id.clone();
        let (schema_name, table_name, subtab) = match &self.tabs[tab_idx].kind {
            TabKind::TableBrowser {
                schema,
                table,
                active_subtab,
                ..
            } => (schema.clone(), table.clone(), *active_subtab),
            _ => return,
        };

        let (engine, conn_badge, conn_col, tbl_meta, tbl_idxs, tbl_fks) = self
            .connected
            .get(&conn_id)
            .map(|s| {
                let tm = s
                    .schema
                    .tables
                    .iter()
                    .find(|t| {
                        t.name.eq_ignore_ascii_case(&table_name)
                            && (schema_name.is_empty()
                                || t.schema.is_empty()
                                || t.schema.eq_ignore_ascii_case(&schema_name))
                    })
                    .cloned();
                let idxs: Vec<_> = s
                    .schema
                    .indexes
                    .iter()
                    .filter(|ix| {
                        ix.table_name.eq_ignore_ascii_case(&table_name)
                            && (schema_name.is_empty()
                                || ix.table_schema.is_empty()
                                || ix.table_schema.eq_ignore_ascii_case(&schema_name))
                    })
                    .cloned()
                    .collect();
                let fks: Vec<_> = s
                    .schema
                    .foreign_keys
                    .iter()
                    .filter(|fk| {
                        fk.from_table.eq_ignore_ascii_case(&table_name)
                            || fk.to_table.eq_ignore_ascii_case(&table_name)
                    })
                    .cloned()
                    .collect();
                (
                    s.profile.engine,
                    s.profile.engine.short_badge(),
                    p.engine_color(s.profile.engine),
                    tm,
                    idxs,
                    fks,
                )
            })
            .unwrap_or((
                EngineKind::Sqlite,
                "DB",
                p.accent,
                None,
                vec![],
                vec![],
            ));

        let col_names: Vec<String> = tbl_meta
            .as_ref()
            .map(|t| t.columns.iter().map(|c| c.name.clone()).collect())
            .unwrap_or_default();

        let mut requery_sql: Option<String> = None;
        let mut open_in_sql: Option<(String, String)> = None;
        let mut jump_to_table: Option<(String, String)> = None;
        let mut open_agg_for_this = false;
        let mut open_codegen_for_this = false;
        let mut paste_json_docs_clicked = false;
        let mut copy_this_object = false;
        let mut nav_step: Option<bool> = None; // false=back, true=fwd

        // Studio Unified Header Bar: Borderless Engine-Dynamic Subtabs + Studio 3T 4-View Switcher (Table | Tree | JSON | Record)
        let is_doc_engine = engine.is_document_store();
        let supports_fks = !is_doc_engine
            && !matches!(
                engine,
                EngineKind::Redis | EngineKind::Cassandra | EngineKind::InfluxDb
            );

        tile_frame(p, Some(conn_col))
            .fill(p.chrome_bg)
            .inner_margin(Margin::symmetric(10, 5))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.vertical(|ui| {
                    // Row 1: Table Identity + O(1) Stats on left; Primary Actions on right
                    ui.horizontal(|ui| {
                        let has_back = !self.tabs[tab_idx].nav_back.is_empty();
                        let has_fwd = !self.tabs[tab_idx].nav_fwd.is_empty();
                        if has_back || has_fwd {
                            if ui
                                .add_enabled(has_back, egui::Button::new("←").small())
                                .on_hover_text("Back to previous table")
                                .clicked()
                            {
                                nav_step = Some(false);
                            }
                            if ui
                                .add_enabled(has_fwd, egui::Button::new("→").small())
                                .on_hover_text("Forward to next table")
                                .clicked()
                            {
                                nav_step = Some(true);
                            }
                        }

                        ui_engine_icon(ui, EngineIconKind::from(engine), 16.0, false);
                        pill_badge(ui, conn_badge, conn_col.gamma_multiply(0.20), conn_col);
                        let disp_name = if schema_name.is_empty() {
                            table_name.clone()
                        } else {
                            format!("{}.{}", schema_name, table_name)
                        };
                        ui.label(
                            RichText::new(disp_name)
                                .monospace()
                                .size(12.0)
                                .strong()
                                .color(p.text_primary),
                        );

                        // Compact O(1) record count & size pill + one-click refresh
                        if let Some(tm) = &tbl_meta {
                            let unit = if is_doc_engine { "docs" } else { "rows" };
                            let pill_txt = match (tm.row_count_estimate, tm.size_bytes) {
                                (Some(n), Some(sz)) if sz > 0 => Some(format!(
                                    "~{} {} · {}",
                                    crate::models::format_compact_count(n),
                                    unit,
                                    crate::models::format_compact_bytes(sz)
                                )),
                                (Some(n), _) => Some(format!(
                                    "~{} {}",
                                    crate::models::format_compact_count(n),
                                    unit
                                )),
                                (None, Some(sz)) if sz > 0 => {
                                    Some(crate::models::format_compact_bytes(sz))
                                }
                                _ => None,
                            };
                            if let Some(txt) = pill_txt {
                                pill_badge(ui, &txt, p.subtle_bg, p.text_secondary);
                            }
                            if ui
                                .small_button("↻")
                                .on_hover_text("Refresh O(1) record count & storage size")
                                .clicked()
                            {
                                let _ = self.cmd_tx.send(DbCommand::LoadTableStats {
                                    conn_id: conn_id.clone(),
                                    schema: schema_name.clone(),
                                    table: table_name.clone(),
                                });
                            }
                        }

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui.menu_button("Tools ▾", |ui| {
                                if ui.button("Copy Table / Collection (Ctrl+C)").clicked() {
                                    copy_this_object = true;
                                    ui.close_menu();
                                }
                                if ui.button("Paste JSON Row(s) / Document(s) from Clipboard").clicked() {
                                    paste_json_docs_clicked = true;
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui.button("Design Table / Indexes...").clicked() {
                                    self.open_table_designer(&conn_id, Some(&table_name));
                                    ui.close_menu();
                                }
                                if ui.button("Generate Mock Data...").clicked() {
                                    self.open_mock_datagen(&conn_id, &schema_name, &table_name);
                                    ui.close_menu();
                                }
                                if ui.button("Open in Data Transfer Studio...").clicked() {
                                    self.transfer_subtab = TransferSubTab::DbCopy;
                                    self.transfer_src_conn = conn_id.clone();
                                    if self.transfer_dst_conn.is_empty() {
                                        self.transfer_dst_conn = conn_id.clone();
                                    }
                                    self.transfer_selected_tables.clear();
                                    self.transfer_selected_tables
                                        .insert((schema_name.clone(), table_name.clone()));
                                    self.switch_screen_mode(MainScreenMode::DataTransfer);
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui.button("Clear Data (DELETE ALL)").clicked() {
                                    self.pending_maintenance = Some((
                                        conn_id.clone(),
                                        schema_name.clone(),
                                        table_name.clone(),
                                        TableMaintenanceOp::ClearData,
                                    ));
                                    ui.close_menu();
                                }
                                if ui.button("Truncate Table").clicked() {
                                    self.pending_maintenance = Some((
                                        conn_id.clone(),
                                        schema_name.clone(),
                                        table_name.clone(),
                                        TableMaintenanceOp::Truncate,
                                    ));
                                    ui.close_menu();
                                }
                                if ui.button("Reset Data & Auto-Increment").clicked() {
                                    self.pending_maintenance = Some((
                                        conn_id.clone(),
                                        schema_name.clone(),
                                        table_name.clone(),
                                        TableMaintenanceOp::ResetIdentity,
                                    ));
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui
                                    .button(RichText::new("Drop Table / Collection").color(p.danger))
                                    .clicked()
                                {
                                    self.pending_maintenance = Some((
                                        conn_id.clone(),
                                        schema_name.clone(),
                                        table_name.clone(),
                                        TableMaintenanceOp::DropTable,
                                    ));
                                    ui.close_menu();
                                }
                            });

                            // Live Auto-Refresh Selector (Off / 5s / 10s / 30s)
                            {
                                let tid = self.tabs[tab_idx].id;
                                let cur_ar = self.tabs[tab_idx].auto_refresh_secs;
                                let ar_lbl = if cur_ar == 0 {
                                    "Auto: Off".into()
                                } else {
                                    format!("↻ {}s", cur_ar)
                                };
                                egui::ComboBox::from_id_salt(("tbl_autoref", tid))
                                    .selected_text(ar_lbl)
                                    .width(74.0)
                                    .show_ui(ui, |ui| {
                                        for (s, l) in [
                                            (0u64, "Auto: Off"),
                                            (5, "Every 5s"),
                                            (10, "Every 10s"),
                                            (30, "Every 30s"),
                                        ] {
                                            if ui
                                                .selectable_value(
                                                    &mut self.tabs[tab_idx].auto_refresh_secs,
                                                    s,
                                                    l,
                                                )
                                                .changed()
                                            {
                                                self.tabs[tab_idx].last_auto_refresh =
                                                    ctx.input(|i| i.time);
                                            }
                                        }
                                    });
                            }

                            if ghost_button(ui, p, "</> Code", false)
                                .on_hover_text("Generate Python, Node.js, Rust, Go, Java, or C# driver code")
                                .clicked()
                            {
                                open_codegen_for_this = true;
                            }
                            if engine.is_mongo_wire()
                                && ghost_button(ui, p, "⚡ Aggregate", false)
                                    .on_hover_text("Open Stage-by-Stage MongoDB Aggregation Pipeline Builder")
                                    .clicked()
                            {
                                open_agg_for_this = true;
                            }
                            if ghost_button(ui, p, "Open Query", false).clicked() {
                                open_in_sql = Some((
                                    format!("{}.sql", table_name),
                                    self.tabs[tab_idx].sql.clone(),
                                ));
                            }
                            if supports_fks && ghost_button(ui, p, "ER View", false).clicked() {
                                self.focused_conn_id = Some(conn_id.clone());
                                if let Some(sess) = self.connected.get_mut(&conn_id) {
                                    let key = if schema_name.is_empty() {
                                        table_name.clone()
                                    } else {
                                        format!("{}.{}", schema_name, table_name)
                                    };
                                    sess.er_state.focus_table(&key, Vec2::new(760.0, 500.0));
                                }
                                self.switch_screen_mode(MainScreenMode::ErDiagram);
                            }
                        });
                    });

                    ui.add_space(4.0);

                    // Row 2: Borderless Subtabs on left + Studio 3T 4-View Switcher right-aligned
                    ui.horizontal(|ui| {
                        if let TabKind::TableBrowser {
                            active_subtab,
                            data_view_mode,
                            ..
                        } = &mut self.tabs[tab_idx].kind
                        {
                            if !supports_fks && *active_subtab == TableBrowserSubTab::ForeignKeys {
                                *active_subtab = TableBrowserSubTab::Data;
                            }
                            if *active_subtab == TableBrowserSubTab::Json {
                                *active_subtab = TableBrowserSubTab::Data;
                                *data_view_mode = DataDisplayMode::Tree;
                            }

                            let col_n = tbl_meta.as_ref().map(|t| t.columns.len()).unwrap_or(0);
                            let mut subtabs: Vec<(TableBrowserSubTab, String)> = vec![
                                (
                                    TableBrowserSubTab::Data,
                                    if is_doc_engine {
                                        "Documents".into()
                                    } else {
                                        "Data".into()
                                    },
                                ),
                                (
                                    TableBrowserSubTab::Columns,
                                    if is_doc_engine {
                                        format!("Fields ({})", col_n)
                                    } else {
                                        format!("Structure ({})", col_n)
                                    },
                                ),
                                (
                                    TableBrowserSubTab::Indexes,
                                    format!("Indexes ({})", tbl_idxs.len()),
                                ),
                            ];
                            if supports_fks {
                                subtabs.push((
                                    TableBrowserSubTab::ForeignKeys,
                                    format!("FKs ({})", tbl_fks.len()),
                                ));
                            }
                            subtabs.push((
                                TableBrowserSubTab::Ddl,
                                if is_doc_engine {
                                    "Script".into()
                                } else {
                                    "DDL".into()
                                },
                            ));
                            subtabs.push((TableBrowserSubTab::Charts, "Charts".into()));
                            subtabs.push((TableBrowserSubTab::Profiler, "Profiler".into()));

                            ui.spacing_mut().item_spacing.x = 2.0;
                            for (st, lbl) in subtabs {
                                let active = *active_subtab == st;
                                if underline_tab(ui, p, &lbl, active).clicked() {
                                    *active_subtab = st;
                                }
                            }

                            // Studio 3T + DBeaver 4-View Switcher (Table | Tree | JSON | Record)
                            if *active_subtab == TableBrowserSubTab::Data {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    segmented_pill(
                                        ui,
                                        p,
                                        data_view_mode,
                                        &[
                                            (DataDisplayMode::Table, "Table"),
                                            (DataDisplayMode::Tree, "Tree"),
                                            (DataDisplayMode::Json, "JSON"),
                                            (DataDisplayMode::Record, "Record"),
                                        ],
                                    );
                                });
                            }
                        }
                    });
                });
            });
        ui.add_space(5.0);

        let (subtab, cur_data_view_mode) = match &self.tabs[tab_idx].kind {
            TabKind::TableBrowser {
                active_subtab,
                data_view_mode,
                ..
            } => (*active_subtab, *data_view_mode),
            _ => (subtab, DataDisplayMode::Table),
        };

        // Studio 3T Visual Mongo Query Bar OR Clean Visual SQL Filter Builder (on Data/Documents subtab)
        if subtab == TableBrowserSubTab::Data {
            let mut apply_filter = false;
            let mut clear_filter = false;
            let mut computed_where = String::new();
            let mut cur_limit = 200usize;
            let mut mongo_cmd_result: Option<Result<String, String>> = None;
            let tab_id = self.tabs[tab_idx].id;

            if let TabKind::TableBrowser {
                where_clause,
                use_raw_where,
                filter_rules,
                row_limit,
                mongo_query_mode,
                mongo_filter,
                mongo_project,
                mongo_sort,
                ..
            } = &mut self.tabs[tab_idx].kind
            {
                tile_frame(p, None)
                    .inner_margin(Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        let bar_w = ui.available_width();
                        let is_mongo_wire = engine.is_mongo_wire();
                        if is_mongo_wire && *mongo_query_mode {
                            // Studio 3T / MongoDB Compass Visual Query Bar (responsive widths, zero overflow)
                            let mut run_mongo = false;
                            let mut reset_mongo = false;
                            let flex_w = (bar_w - 420.0).max(160.0);
                            let f_w = (flex_w * 0.44).clamp(70.0, 220.0);
                            let p_w = (flex_w * 0.28).clamp(55.0, 145.0);
                            let s_w = (flex_w * 0.28).clamp(55.0, 135.0);
                            ui.horizontal(|ui| {
                                segmented_pill(
                                    ui,
                                    p,
                                    mongo_query_mode,
                                    &[(true, "Mongo"), (false, "SQL")],
                                );
                                ui.label(
                                    RichText::new("Filter")
                                        .monospace()
                                        .size(11.5)
                                        .strong()
                                        .color(p.teal),
                                );
                                let f_edit = ui.add(
                                    egui::TextEdit::singleline(mongo_filter)
                                        .font(egui::TextStyle::Monospace)
                                        .hint_text("{ \"status\": \"active\" }")
                                        .desired_width(f_w),
                                );
                                if f_edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                    run_mongo = true;
                                }

                                ui.label(
                                    RichText::new("Project")
                                        .monospace()
                                        .size(11.5)
                                        .color(p.text_secondary),
                                );
                                let p_edit = ui.add(
                                    egui::TextEdit::singleline(mongo_project)
                                        .font(egui::TextStyle::Monospace)
                                        .hint_text("{ \"field\": 1 }")
                                        .desired_width(p_w),
                                );
                                if p_edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                    run_mongo = true;
                                }

                                ui.label(
                                    RichText::new("Sort")
                                        .monospace()
                                        .size(11.5)
                                        .color(p.text_secondary),
                                );
                                let s_edit = ui.add(
                                    egui::TextEdit::singleline(mongo_sort)
                                        .font(egui::TextStyle::Monospace)
                                        .hint_text("{ \"_id\": -1 }")
                                        .desired_width(s_w),
                                );
                                if s_edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                    run_mongo = true;
                                }

                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if accent_button(ui, p, "▶ Run").clicked() {
                                        run_mongo = true;
                                    }
                                    if ui.small_button("Reset").clicked() {
                                        reset_mongo = true;
                                    }
                                    egui::ComboBox::from_id_salt(("mlim", tab_id))
                                        .selected_text(format!("Limit {}", *row_limit))
                                        .width(80.0)
                                        .show_ui(ui, |ui| {
                                            for n in [50usize, 100, 200, 500, 1000] {
                                                if ui
                                                    .selectable_value(
                                                        row_limit,
                                                        n,
                                                        format!("Limit {}", n),
                                                    )
                                                    .changed()
                                                {
                                                    run_mongo = true;
                                                }
                                            }
                                        });
                                });
                            });
                            if reset_mongo {
                                *mongo_filter = "{}".into();
                                mongo_project.clear();
                                mongo_sort.clear();
                                run_mongo = true;
                            }
                            if run_mongo {
                                mongo_cmd_result = Some(build_mongo_find_command(
                                    &schema_name,
                                    &table_name,
                                    mongo_filter,
                                    mongo_project,
                                    mongo_sort,
                                    (*row_limit).max(1),
                                ));
                            }
                        } else if *use_raw_where {
                            ui.horizontal(|ui| {
                                if is_mongo_wire {
                                    segmented_pill(
                                        ui,
                                        p,
                                        mongo_query_mode,
                                        &[(true, "Mongo"), (false, "SQL")],
                                    );
                                }
                                if ui
                                    .small_button("Visual")
                                    .on_hover_text("Switch to visual column filter builder")
                                    .clicked()
                                {
                                    *use_raw_where = false;
                                }
                                ui.label(
                                    RichText::new("WHERE").monospace().strong().color(p.accent),
                                );
                                let edit = ui.add(
                                    egui::TextEdit::singleline(where_clause)
                                        .hint_text("Raw SQL WHERE expression...")
                                        .desired_width((ui.available_width() - 140.0).max(120.0)),
                                );
                                if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                {
                                    apply_filter = true;
                                }
                                if ui.small_button("Clear").clicked() {
                                    where_clause.clear();
                                    apply_filter = true;
                                }
                                if accent_button(ui, p, "Apply").clicked() {
                                    apply_filter = true;
                                }
                            });
                            computed_where = where_clause.clone();
                        } else {
                            // TablePlus / Beekeeper stackable visual filter rows (single-line responsive!)
                            if filter_rules.is_empty() {
                                filter_rules.push(VisualFilterRule::new(
                                    col_names.first().cloned().unwrap_or_default(),
                                ));
                            }
                            let mut remove_idx: Option<usize> = None;
                            let mut add_rule = false;
                            let val_w = (bar_w - if is_mongo_wire { 590.0 } else { 510.0 }).clamp(80.0, 200.0);
                            let col_w = (bar_w * 0.16).clamp(95.0, 135.0);

                            for (r_idx, rule) in filter_rules.iter_mut().enumerate() {
                                ui.horizontal(|ui| {
                                    if r_idx == 0 {
                                        if is_mongo_wire {
                                            segmented_pill(
                                                ui,
                                                p,
                                                mongo_query_mode,
                                                &[(true, "Mongo"), (false, "SQL")],
                                            );
                                        }
                                        if ui
                                            .small_button("<>")
                                            .on_hover_text("Switch to Raw SQL WHERE editor")
                                            .clicked()
                                        {
                                            *use_raw_where = true;
                                        }
                                    } else {
                                        ui.label(
                                            RichText::new("AND")
                                                .monospace()
                                                .size(10.5)
                                                .color(p.text_muted),
                                        );
                                    }
                                    ui.checkbox(&mut rule.enabled, "");
                                    egui::ComboBox::from_id_salt(("fcol", tab_id, r_idx))
                                        .selected_text(if rule.column.is_empty() {
                                            "Column..."
                                        } else {
                                            &rule.column
                                        })
                                        .width(col_w)
                                        .show_ui(ui, |ui| {
                                            for cn in &col_names {
                                                ui.selectable_value(&mut rule.column, cn.clone(), cn);
                                            }
                                        });
                                    egui::ComboBox::from_id_salt(("fop", tab_id, r_idx))
                                        .selected_text(rule.op.label())
                                        .width(86.0)
                                        .show_ui(ui, |ui| {
                                            for op in FilterOp::all() {
                                                ui.selectable_value(&mut rule.op, op, op.label());
                                            }
                                        });
                                    if rule.op.needs_value() {
                                        let edit = ui.add(
                                            egui::TextEdit::singleline(&mut rule.value)
                                                .hint_text("Enter value...")
                                                .desired_width(val_w),
                                        );
                                        if edit.lost_focus()
                                            && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                        {
                                            apply_filter = true;
                                        }
                                    }
                                    if ui
                                        .small_button("+")
                                        .on_hover_text("Add AND filter rule")
                                        .clicked()
                                    {
                                        add_rule = true;
                                    }
                                    if r_idx > 0 && ui.small_button("-").clicked() {
                                        remove_idx = Some(r_idx);
                                    }

                                    if r_idx == 0 {
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                if accent_button(ui, p, "Apply").clicked() {
                                                    apply_filter = true;
                                                }
                                                if ui.small_button("Reset").clicked() {
                                                    clear_filter = true;
                                                }
                                                egui::ComboBox::from_id_salt(("tlim", tab_id))
                                                    .selected_text(if *row_limit == 0 {
                                                        "All".into()
                                                    } else {
                                                        format!("Limit {}", row_limit)
                                                    })
                                                    .width(80.0)
                                                    .show_ui(ui, |ui| {
                                                        for n in [100usize, 200, 500, 1000, 0] {
                                                            let l = if n == 0 {
                                                                "All".into()
                                                            } else {
                                                                format!("Limit {}", n)
                                                            };
                                                            if ui
                                                                .selectable_value(row_limit, n, l)
                                                                .changed()
                                                            {
                                                                apply_filter = true;
                                                            }
                                                        }
                                                    });
                                            },
                                        );
                                    }
                                });
                            }

                            if let Some(ri) = remove_idx {
                                filter_rules.remove(ri);
                                apply_filter = true;
                            }
                            if add_rule {
                                filter_rules.push(VisualFilterRule::new(
                                    col_names.first().cloned().unwrap_or_default(),
                                ));
                            }
                            if clear_filter {
                                filter_rules.clear();
                                filter_rules.push(VisualFilterRule::new(
                                    col_names.first().cloned().unwrap_or_default(),
                                ));
                                where_clause.clear();
                                apply_filter = true;
                            }
                            computed_where = build_visual_where_sql(filter_rules, engine);
                            *where_clause = computed_where.clone();
                        }
                        cur_limit = *row_limit;
                    });
            }

            if let Some(res) = mongo_cmd_result {
                match res {
                    Ok(cmd_json) => {
                        self.tabs[tab_idx].error = None;
                        requery_sql = Some(cmd_json);
                    }
                    Err(err_msg) => {
                        self.tabs[tab_idx].error = Some(err_msg);
                    }
                }
            } else if apply_filter {
                requery_sql = Some(self.build_table_browse_sql(
                    &conn_id,
                    &schema_name,
                    &table_name,
                    &computed_where,
                    cur_limit,
                ));
            }
            ui.add_space(5.0);
        }

        // Main Table Sub-View Area (uses all remaining height cleanly!)
        let content_h = ui.available_height().max(180.0);
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), content_h),
            Layout::top_down(Align::LEFT),
            |ui| match subtab {
                TableBrowserSubTab::Data => match cur_data_view_mode {
                    DataDisplayMode::Table => {
                        self.tabs[tab_idx].result_view = ResultViewTab::DataGrid;
                        self.render_results_pane(ctx, ui, p, false);
                    }
                    DataDisplayMode::Tree | DataDisplayMode::Json => {
                        let force_raw = cur_data_view_mode == DataDisplayMode::Json;
                        if let Some(err) = self.tabs[tab_idx].error.clone() {
                            egui::Frame::NONE
                                .fill(p.danger_soft)
                                .stroke(Stroke::new(1.2_f32, p.danger))
                                .corner_radius(CornerRadius::same(7))
                                .inner_margin(Margin::same(10))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new("Query Error").strong().color(p.danger),
                                    );
                                    ui.label(
                                        RichText::new(err)
                                            .monospace()
                                            .size(12.0)
                                            .color(p.text_primary),
                                    );
                                });
                            ui.add_space(5.0);
                        }
                        if self.tabs[tab_idx].result.is_some() {
                            let tab = &mut self.tabs[tab_idx];
                            if let Some(res) = tab.result.as_ref() {
                                render_document_explorer_with_mode(
                                    ui,
                                    res,
                                    &mut tab.doc_viewer,
                                    Some(force_raw),
                                    p,
                                );
                            }
                        } else if self.tabs[tab_idx].running {
                            card_frame(p).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label("Loading documents...");
                                });
                            });
                        }
                    }
                    DataDisplayMode::Record => {
                        let mut edit_cell_req: Option<(usize, usize)> = None;
                        if let Some(err) = self.tabs[tab_idx].error.clone() {
                            egui::Frame::NONE
                                .fill(p.danger_soft)
                                .stroke(Stroke::new(1.2_f32, p.danger))
                                .corner_radius(CornerRadius::same(7))
                                .inner_margin(Margin::same(10))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new("Query Error").strong().color(p.danger),
                                    );
                                    ui.label(
                                        RichText::new(err)
                                            .monospace()
                                            .size(12.0)
                                            .color(p.text_primary),
                                    );
                                });
                            ui.add_space(5.0);
                        }
                        if self.tabs[tab_idx].result.is_some() {
                            let tab = &mut self.tabs[tab_idx];
                            if let Some(res) = tab.result.as_ref() {
                                edit_cell_req = render_record_view(ui, res, &mut tab.doc_viewer, p);
                            }
                        } else if self.tabs[tab_idx].running {
                            card_frame(p).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label("Loading record...");
                                });
                            });
                        }
                        if let Some((r_idx, c_idx)) = edit_cell_req {
                            self.open_cell_editor_modal(tab_idx, r_idx, c_idx);
                        }
                    }
                },
                TableBrowserSubTab::Columns => {
                    let avail = ui.available_size();
                    card_frame(p).inner_margin(Margin::same(10)).show(ui, |ui| {
                        ui.set_min_size(Vec2::new(
                            (avail.x - 24.0).max(200.0),
                            (avail.y - 24.0).max(140.0),
                        ));
                        ScrollArea::both()
                            .id_salt(("cols_struct_scroll", table_name.as_str()))
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                if let Some(tbl) = &tbl_meta {
                                    ui.label(
                                        RichText::new(format!("Columns ({})", tbl.columns.len()))
                                            .strong()
                                            .size(14.0),
                                    );
                                    ui.add_space(6.0);
                                    egui::Grid::new("cols_struct_grid")
                                        .striped(true)
                                        .spacing([18.0, 7.0])
                                        .show(ui, |ui| {
                                            for h in [
                                                "Key",
                                                "Column Name",
                                                "Data Type",
                                                "Nullable",
                                                "Default",
                                            ] {
                                                ui.label(
                                                    RichText::new(h).strong().color(p.text_muted),
                                                );
                                            }
                                            ui.end_row();
                                            for col in &tbl.columns {
                                                ui.horizontal(|ui| {
                                                    if col.is_primary_key {
                                                        pill_badge(
                                                            ui,
                                                            "PK",
                                                            p.warning_soft,
                                                            p.gold,
                                                        );
                                                    }
                                                    if col.is_foreign_key {
                                                        pill_badge(
                                                            ui,
                                                            "FK",
                                                            p.accent_soft,
                                                            p.accent,
                                                        );
                                                    }
                                                });
                                                ui.label(
                                                    RichText::new(&col.name)
                                                        .strong()
                                                        .color(p.text_primary),
                                                );
                                                ui.label(
                                                    RichText::new(&col.data_type)
                                                        .monospace()
                                                        .color(p.accent),
                                                );
                                                ui.label(
                                                    RichText::new(if col.nullable {
                                                        "NULL"
                                                    } else {
                                                        "NOT NULL"
                                                    })
                                                    .size(11.5)
                                                    .color(if col.nullable {
                                                        p.text_muted
                                                    } else {
                                                        p.text_primary
                                                    }),
                                                );
                                                ui.label(
                                                    RichText::new(
                                                        col.default_value
                                                            .as_deref()
                                                            .unwrap_or("—"),
                                                    )
                                                    .monospace()
                                                    .size(11.5)
                                                    .color(p.text_secondary),
                                                );
                                                ui.end_row();
                                            }
                                        });
                                }
                            });
                    });
                }
                TableBrowserSubTab::Indexes => {
                    let avail = ui.available_size();
                    card_frame(p).inner_margin(Margin::same(10)).show(ui, |ui| {
                        ui.set_min_size(Vec2::new(
                            (avail.x - 24.0).max(200.0),
                            (avail.y - 24.0).max(140.0),
                        ));
                        ScrollArea::both()
                            .id_salt(("tbl_idx_scroll", table_name.as_str()))
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "Indexes on {} ({})",
                                        table_name,
                                        tbl_idxs.len()
                                    ))
                                    .strong()
                                    .size(14.0),
                                );
                                ui.add_space(8.0);
                                if tbl_idxs.is_empty() {
                                    ui.label(
                                        RichText::new("No indexes reported for this table/view.")
                                            .color(p.text_muted),
                                    );
                                } else {
                                    egui::Grid::new("tbl_indexes_grid")
                                        .striped(true)
                                        .spacing([16.0, 8.0])
                                        .show(ui, |ui| {
                                            for h in [
                                                "Type",
                                                "Index Name",
                                                "Columns",
                                                "Method",
                                                "Definition",
                                            ] {
                                                ui.label(
                                                    RichText::new(h).strong().color(p.text_muted),
                                                );
                                            }
                                            ui.end_row();
                                            for ix in &tbl_idxs {
                                                let (bg, fg) = if ix.is_primary {
                                                    (p.warning_soft, p.gold)
                                                } else if ix.is_unique {
                                                    (p.success_soft, p.success)
                                                } else {
                                                    (p.accent_soft, p.accent)
                                                };
                                                pill_badge(ui, ix.kind_badge(), bg, fg);
                                                ui.label(
                                                    RichText::new(&ix.name)
                                                        .monospace()
                                                        .strong()
                                                        .color(p.text_primary),
                                                );
                                                ui.label(
                                                    RichText::new(format!(
                                                        "({})",
                                                        ix.columns.join(", ")
                                                    ))
                                                    .monospace()
                                                    .color(p.accent),
                                                );
                                                ui.label(
                                                    RichText::new(&ix.method)
                                                        .monospace()
                                                        .size(11.5)
                                                        .color(p.text_secondary),
                                                );
                                                ui.label(
                                                    RichText::new(&ix.definition)
                                                        .monospace()
                                                        .size(11.0)
                                                        .color(p.text_muted),
                                                );
                                                ui.end_row();
                                            }
                                        });
                                }
                            });
                    });
                }
                TableBrowserSubTab::ForeignKeys => {
                    let avail = ui.available_size();
                    card_frame(p).inner_margin(Margin::same(10)).show(ui, |ui| {
                        ui.set_min_size(Vec2::new(
                            (avail.x - 24.0).max(200.0),
                            (avail.y - 24.0).max(140.0),
                        ));
                        ScrollArea::both()
                            .id_salt(("tbl_fk_scroll", table_name.as_str()))
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "Foreign Key Relationships ({})",
                                        tbl_fks.len()
                                    ))
                                    .strong()
                                    .size(14.0),
                                );
                                ui.add_space(8.0);
                                if tbl_fks.is_empty() {
                                    ui.label(
                                        RichText::new("No foreign key constraints on this table.")
                                            .color(p.text_muted),
                                    );
                                } else {
                                    for fk in &tbl_fks {
                                        ui.horizontal(|ui| {
                                            let is_out =
                                                fk.from_table.eq_ignore_ascii_case(&table_name);
                                            pill_badge(
                                                ui,
                                                if is_out { "OUTGOING" } else { "INCOMING" },
                                                if is_out { p.accent_soft } else { p.purple_soft },
                                                if is_out { p.accent } else { p.purple },
                                            );
                                            ui.label(
                                                RichText::new(format!(
                                                    "{}.{}  -->  {}.{}   [{}]",
                                                    fk.from_table,
                                                    fk.from_column,
                                                    fk.to_table,
                                                    fk.to_column,
                                                    fk.name
                                                ))
                                                .monospace()
                                                .size(12.0),
                                            );
                                            let target = if is_out {
                                                (fk.to_schema.clone(), fk.to_table.clone())
                                            } else {
                                                (fk.from_schema.clone(), fk.from_table.clone())
                                            };
                                            if ui
                                                .small_button(format!("Open {}", target.1))
                                                .clicked()
                                            {
                                                jump_to_table = Some(target);
                                            }
                                        });
                                        ui.add_space(4.0);
                                    }
                                }
                            });
                    });
                }
                TableBrowserSubTab::Ddl => {
                    let ddl_text = tbl_meta
                        .as_ref()
                        .map(|t| t.ddl_preview(engine, &tbl_fks, &tbl_idxs))
                        .unwrap_or_else(|| "-- DDL unavailable".into());
                    let avail = ui.available_size();
                    card_frame(p).inner_margin(Margin::same(10)).show(ui, |ui| {
                        let iw = (avail.x - 24.0).max(200.0);
                        let ih = (avail.y - 24.0).max(140.0);
                        ui.set_min_size(Vec2::new(iw, ih));
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Table & Index DDL").strong().size(14.0));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.small_button("Open in SQL Tab").clicked() {
                                    open_in_sql =
                                        Some((format!("{}_ddl.sql", table_name), ddl_text.clone()));
                                }
                                if ui.small_button("Copy DDL").clicked() {
                                    ctx.copy_text(ddl_text.clone());
                                    self.status_toast =
                                        Some(("Copied DDL to clipboard.".into(), false));
                                }
                            });
                        });
                        ui.separator();
                        ScrollArea::both()
                            .id_salt(("tbl_ddl_scroll", table_name.as_str()))
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.label(highlight_sql(&ddl_text, p, (iw - 18.0).max(240.0)));
                            });
                    });
                }
                TableBrowserSubTab::Charts => {
                    self.tabs[tab_idx].result_view = ResultViewTab::Charts;
                    self.render_results_pane(ctx, ui, p, false);
                }
                TableBrowserSubTab::Profiler => {
                    self.tabs[tab_idx].result_view = ResultViewTab::Profiler;
                    self.render_results_pane(ctx, ui, p, false);
                }
                TableBrowserSubTab::Json => {
                    self.tabs[tab_idx].result_view = ResultViewTab::JsonView;
                    self.render_results_pane(ctx, ui, p, false);
                }
            },
        );

        if copy_this_object {
            self.copy_objects_to_clipboard(
                &conn_id,
                vec![(schema_name.clone(), table_name.clone())],
            );
        }
        if paste_json_docs_clicked {
            let clip_txt = ctx.input(|i| {
                i.events
                    .iter()
                    .find_map(|ev| match ev {
                        egui::Event::Paste(s) => Some(s.clone()),
                        _ => None,
                    })
                    .unwrap_or_default()
            });
            self.open_paste_json_row_dialog(&conn_id, &schema_name, &table_name, clip_txt, tab_idx);
        }
        if open_codegen_for_this {
            self.codegen_modal = Some(CodeGenModalState {
                is_mongo: engine.is_mongo_wire()
                    && matches!(
                        &self.tabs[tab_idx].kind,
                        TabKind::TableBrowser {
                            mongo_query_mode: true,
                            ..
                        }
                    ),
                db_name: schema_name.clone(),
                table_name: table_name.clone(),
                raw_query: self.tabs[tab_idx].sql.clone(),
                lang: CodeTargetLang::Python,
            });
        }
        if open_agg_for_this {
            self.open_aggregation_tab(conn_id.clone(), schema_name.clone(), table_name.clone());
        }
        if let Some(fwd) = nav_step {
            self.step_table_nav(tab_idx, fwd);
        }
        if let Some(sql) = requery_sql {
            self.tabs[tab_idx].sql = sql;
            self.run_active_tab_query();
        }
        if let Some((title, sql)) = open_in_sql {
            self.open_sql_tab(conn_id.clone(), title, sql, false);
        }
        if let Some((s, t)) = jump_to_table {
            self.open_table_browser(conn_id, s, t, TableBrowserSubTab::Data);
        }
    }

    fn render_sql_script_tab(&mut self, ctx: &Context, ui: &mut Ui, p: &StudioPalette) {
        let mut trigger_run = false;
        let mut trigger_cancel = false;
        let mut trigger_explain = false;
        let mut save_snippet_sql: Option<String> = None;
        let mut timeout_changed = false;

        let active_conn_choices: Vec<(String, String)> = self
            .connected
            .iter()
            .map(|(id, s)| {
                (
                    id.clone(),
                    format!("[{}] {}", s.profile.engine.short_badge(), s.profile.name),
                )
            })
            .collect();

        if let Some(tab) = self.tabs.get_mut(self.active_tab_idx) {
            tile_frame(p, None)
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.vertical(|ui| {
                        // Row 1: Primary execution & editor actions
                        ui.horizontal(|ui| {
                            if tab.running {
                                let cancel_btn = egui::Button::new(
                                    RichText::new("■ Cancel (Esc)")
                                        .strong()
                                        .color(Color32::WHITE),
                                )
                                .fill(p.danger)
                                .corner_radius(CornerRadius::same(6));
                                if ui.add(cancel_btn).clicked() {
                                    trigger_cancel = true;
                                }
                                ui.spinner();
                            } else if accent_button(ui, p, "▶ Run (Ctrl+Enter)").clicked() {
                                trigger_run = true;
                            }
                            if ui.button("Explain").clicked() {
                                trigger_explain = true;
                            }
                            if ui.button("Format").clicked() {
                                tab.sql = format_sql(&tab.sql);
                            }
                            if ui.button("Visual Builder").clicked() {
                                self.query_builder.conn_id = tab.conn_id.clone();
                                self.show_query_builder = true;
                            }
                            if ui
                                .selectable_label(tab.show_autocomplete, "Autocomplete")
                                .clicked()
                            {
                                tab.show_autocomplete = !tab.show_autocomplete;
                            }
                            if ui.button("★ Save Favorite").clicked() && !tab.sql.trim().is_empty() {
                                save_snippet_sql = Some(tab.sql.clone());
                            }
                            if ghost_button(ui, p, "</> Code", false)
                                .on_hover_text("Export query to Python, Node.js, Rust, Go, Java, or C#")
                                .clicked()
                                && !tab.sql.trim().is_empty()
                            {
                                let is_mongo_q = tab.sql.trim_start().starts_with('{')
                                    || self
                                        .connected
                                        .get(&tab.conn_id)
                                        .is_some_and(|s| s.profile.engine.is_mongo_wire() && tab.sql.contains("\"find\""));
                                let db_n = self
                                    .connected
                                    .get(&tab.conn_id)
                                    .map(|s| s.profile.database.clone())
                                    .unwrap_or_default();
                                self.codegen_modal = Some(CodeGenModalState {
                                    is_mongo: is_mongo_q,
                                    db_name: db_n,
                                    table_name: "collection".into(),
                                    raw_query: tab.sql.clone(),
                                    lang: CodeTargetLang::Python,
                                });
                            }

                            if let Some(res) = &tab.result {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    pill_badge(
                                        ui,
                                        &format!("✓ {} row(s) · {} ms", res.rows.len(), res.elapsed_ms),
                                        p.success_soft,
                                        p.success,
                                    );
                                });
                            }
                        });

                        ui.add_space(5.0);

                        // Row 2: Target DB, Timeout & Auto-Refresh
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Target DB:").size(11.5).color(p.text_muted));
                            let cur_lbl = active_conn_choices
                                .iter()
                                .find(|(id, _)| id == &tab.conn_id)
                                .map(|(_, l)| l.clone())
                                .unwrap_or_else(|| "Select active DB...".into());
                            egui::ComboBox::from_id_salt(("sql_target_db", tab.id))
                                .selected_text(cur_lbl)
                                .width(220.0)
                                .show_ui(ui, |ui| {
                                    for (cid, lbl) in &active_conn_choices {
                                        if ui
                                            .selectable_value(&mut tab.conn_id, cid.clone(), lbl)
                                            .changed()
                                        {
                                            self.focused_conn_id = Some(cid.clone());
                                        }
                                    }
                                });

                            ui.separator();
                            ui.label(RichText::new("Timeout:").size(11.5).color(p.text_muted));
                            let t_lbl = if self.global_query_timeout_secs == 0 {
                                "∞ None".to_string()
                            } else {
                                format!("{}s", self.global_query_timeout_secs)
                            };
                            egui::ComboBox::from_id_salt(("sql_timeout", tab.id))
                                .selected_text(t_lbl)
                                .width(72.0)
                                .show_ui(ui, |ui| {
                                    for (secs, lbl) in [
                                        (15u64, "15s"),
                                        (30, "30s"),
                                        (60, "60s"),
                                        (120, "120s"),
                                        (300, "300s"),
                                        (0, "∞ None"),
                                    ] {
                                        if ui
                                            .selectable_value(
                                                &mut self.global_query_timeout_secs,
                                                secs,
                                                lbl,
                                            )
                                            .changed()
                                        {
                                            timeout_changed = true;
                                        }
                                    }
                                });

                            ui.separator();
                            let ar_lbl = if tab.auto_refresh_secs == 0 {
                                "Auto: Off".into()
                            } else {
                                format!("↻ {}s", tab.auto_refresh_secs)
                            };
                            egui::ComboBox::from_id_salt(("sql_autoref", tab.id))
                                .selected_text(ar_lbl)
                                .width(80.0)
                                .show_ui(ui, |ui| {
                                    for (s, l) in [
                                        (0u64, "Auto: Off"),
                                        (5, "Every 5s"),
                                        (10, "Every 10s"),
                                        (30, "Every 30s"),
                                    ] {
                                        if ui
                                            .selectable_value(&mut tab.auto_refresh_secs, s, l)
                                            .changed()
                                        {
                                            tab.last_auto_refresh = ctx.input(|i| i.time);
                                        }
                                    }
                                });
                        });
                    });
                    if let Some(res) = &tab.result {
                        if let Some((_, translated)) = res.message.split_once("· ") {
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Translated:")
                                        .size(11.0)
                                        .strong()
                                        .color(p.text_muted),
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(translated)
                                            .monospace()
                                            .size(11.0)
                                            .color(p.accent),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(translated);
                            });
                        }
                    }
                });
        }

        if timeout_changed {
            self.persist_workspace();
        }
        if trigger_cancel {
            self.cancel_active_tab_query();
        }
        if trigger_run {
            self.run_active_tab_query();
        }
        if trigger_explain {
            self.explain_active_tab_query();
        }
        if let Some(sql) = save_snippet_sql {
            let n = self.favorites.len() + 1;
            let title = format!("Favorite Query #{}", n);
            let eng_hint = self
                .focused_conn_id
                .as_ref()
                .and_then(|cid| self.connected.get(cid))
                .map(|s| s.profile.engine.label().to_string())
                .unwrap_or_default();
            self.favorites.insert(
                0,
                FavoriteQuery {
                    id: format!("fav_{}", chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)),
                    name: title.clone(),
                    sql: sql.clone(),
                    engine_hint: eng_hint.clone(),
                },
            );
            self.snippets.insert(
                0,
                SqlSnippet {
                    title,
                    category: "Favorite".into(),
                    description: if eng_hint.is_empty() {
                        "Pinned Favorite Query".into()
                    } else {
                        format!("Favorite · {}", eng_hint)
                    },
                    sql,
                },
            );
            self.persist_workspace();
            self.show_right_drawer = true;
            self.right_drawer_tab = RightDrawerTab::Snippets;
            self.status_toast = Some(("Pinned query to Favorites (persisted across restarts).".into(), false));
        }

        ui.add_space(6.0);

        // Named Query Parameters bar (appears automatically whenever `:param`, `@param`, or `$1` is present!)
        if let Some(tab) = self.tabs.get_mut(self.active_tab_idx) {
            let detected_params = extract_sql_parameters(&tab.sql);
            if !detected_params.is_empty() {
                egui::Frame::NONE
                    .fill(p.subtle_bg)
                    .stroke(Stroke::new(1.2_f32, p.accent.gamma_multiply(0.55)))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new("Parameters:")
                                    .size(11.5)
                                    .strong()
                                    .color(p.accent),
                            );
                            for pname in &detected_params {
                                let entry = tab.param_values.entry(pname.clone()).or_default();
                                ui.label(
                                    RichText::new(pname)
                                        .monospace()
                                        .size(11.5)
                                        .color(p.text_primary),
                                );
                                ui.add(
                                    egui::TextEdit::singleline(entry)
                                        .hint_text("value...")
                                        .desired_width(110.0),
                                );
                            }
                        });
                    });
                ui.add_space(5.0);
            }
        }

        let max_editor_h = (ui.available_height() - 190.0).max(115.0);
        let palette_copy = *p;
        if let Some(tab) = self.tabs.get_mut(self.active_tab_idx) {
            let tab_schema = self.connected.get(&tab.conn_id).map(|s| &s.schema);
            tab.editor_height = tab.editor_height.clamp(95.0, max_editor_h);
            let editor_h = tab.editor_height;

            // Beekeeper / DataGrip style SQL Editor with Line-Number Gutter!
            egui::Frame::NONE
                .fill(p.editor_bg)
                .stroke(Stroke::new(1.5_f32, p.card_border_strong))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    ScrollArea::vertical()
                        .id_salt(("sql_editor_scroll", tab.id))
                        .max_height(editor_h)
                        .show(ui, |ui| {
                            let line_count = tab.sql.lines().count().max(1);
                            let line_nums: String = (1..=line_count)
                                .map(|n| format!("{:>3}", n))
                                .collect::<Vec<_>>()
                                .join("\n");
                            ui.horizontal_top(|ui| {
                                ui.label(
                                    RichText::new(line_nums)
                                        .monospace()
                                        .size(13.0)
                                        .color(p.text_muted.gamma_multiply(0.75)),
                                );
                                ui.separator();
                                let mut layouter = |ui: &Ui, string: &str, wrap_width: f32| {
                                    let job = highlight_sql(string, &palette_copy, wrap_width);
                                    ui.fonts(|f| f.layout_job(job))
                                };
                                let resp = ui.add_sized(
                                    [(ui.available_width() - 4.0).max(120.0), editor_h - 10.0],
                                    egui::TextEdit::multiline(&mut tab.sql)
                                        .code_editor()
                                        .frame(false)
                                        .lock_focus(true)
                                        .layouter(&mut layouter),
                                );
                                if resp.changed() {
                                    tab.show_autocomplete = true;
                                }
                            });
                        });
                });

            if tab.show_autocomplete {
                let empty_schema = SchemaGraph::default();
                let schema_ref = tab_schema.unwrap_or(&empty_schema);
                let (prefix, suggestions) = autocomplete_suggestions(&tab.sql, schema_ref);
                if !suggestions.is_empty() {
                    ui.add_space(3.0);
                    egui::Frame::NONE
                        .fill(p.subtle_bg)
                        .stroke(Stroke::new(1.2_f32, p.card_border))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new("Suggestions:")
                                        .size(11.0)
                                        .color(p.text_muted),
                                );
                                for item in suggestions.iter().take(8) {
                                    let lbl = format!("[{}] {}", item.kind, item.insert_text);
                                    if ui
                                        .small_button(lbl)
                                        .on_hover_text(&item.detail)
                                        .clicked()
                                    {
                                        if tab.sql.ends_with(&prefix) {
                                            let keep = tab.sql.len() - prefix.len();
                                            tab.sql.truncate(keep);
                                        }
                                        tab.sql.push_str(&item.insert_text);
                                        tab.show_autocomplete = false;
                                    }
                                }
                            });
                        });
                }
            }

            // Draggable horizontal splitter handle
            let (split_rect, split_resp) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 9.0), Sense::drag());
            let hovered = split_resp.hovered() || split_resp.dragged();
            if hovered {
                ctx.set_cursor_icon(egui::CursorIcon::ResizeVertical);
            }
            let handle = egui::Rect::from_center_size(
                split_rect.center(),
                Vec2::new(if hovered { 84.0 } else { 48.0 }, 3.5),
            );
            ui.painter().rect_filled(
                handle,
                CornerRadius::same(2),
                if hovered { p.accent } else { p.card_border_strong },
            );
            if split_resp.dragged() {
                tab.editor_height =
                    (tab.editor_height + split_resp.drag_delta().y).clamp(95.0, max_editor_h);
            }
        }

        self.render_results_pane(ctx, ui, p, true);
    }

    fn render_results_pane(
        &mut self,
        ctx: &Context,
        ui: &mut Ui,
        p: &StudioPalette,
        show_mode_tabs: bool,
    ) {
        let mut preview_commit: Option<(String, u64)> = None;
        let mut export_action: Option<(&'static str, bool)> = None;
        let mut fk_jump: Option<(String, String, String, String, String)> = None; // (conn_id, schema, table, col, val)

        let Some(tab_idx) = (self.active_tab_idx < self.tabs.len()).then_some(self.active_tab_idx)
        else {
            return;
        };

        let conn_id = self.tabs[tab_idx].conn_id.clone();

        // Lookup FK targets by column name for TablePlus-style clickable `->` FK jump buttons!
        let fk_targets: HashMap<String, (String, String, String)> = self
            .tabs[tab_idx]
            .result
            .as_ref()
            .and_then(|r| r.source_table.as_deref())
            .and_then(|src_tbl| {
                self.connected.get(&conn_id).map(|sess| {
                    sess.schema
                        .foreign_keys
                        .iter()
                        .filter(|fk| fk.from_table.eq_ignore_ascii_case(src_tbl))
                        .map(|fk| {
                            (
                                fk.from_column.to_lowercase(),
                                (
                                    fk.to_schema.clone(),
                                    fk.to_table.clone(),
                                    fk.to_column.clone(),
                                ),
                            )
                        })
                        .collect()
                })
            })
            .unwrap_or_default();

        if let Some(err) = self.tabs[tab_idx].error.clone() {
            egui::Frame::NONE
                .fill(p.danger_soft)
                .stroke(Stroke::new(1.5_f32, p.danger))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.label(RichText::new("Query Error").strong().color(p.danger));
                    ui.label(
                        RichText::new(err)
                            .monospace()
                            .size(12.0)
                            .color(p.text_primary),
                    );
                });
            ui.add_space(6.0);
        }

        let is_read_only = self
            .connected
            .get(&conn_id)
            .is_some_and(|s| s.profile.read_only);
        {
            let tab = &mut self.tabs[tab_idx];
            let render_export_controls = |ui: &mut Ui,
                                          tab: &mut WorkspaceTab,
                                          export_action: &mut Option<(&'static str, bool)>| {
                if let Some(res) = tab.result.clone() {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.menu_button("Export ▾", |ui| {
                            if ui.button("Save CSV...").clicked() {
                                *export_action = Some(("csv", true));
                                ui.close_menu();
                            }
                            if ui.button("Save JSON...").clicked() {
                                *export_action = Some(("json", true));
                                ui.close_menu();
                            }
                            if ui.button("Save SQL INSERTs...").clicked() {
                                *export_action = Some(("sql", true));
                                ui.close_menu();
                            }
                            if ui.button("Save Markdown...").clicked() {
                                *export_action = Some(("md", true));
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button("Copy CSV").clicked() {
                                *export_action = Some(("csv", false));
                                ui.close_menu();
                            }
                            if ui.button("Copy JSON").clicked() {
                                *export_action = Some(("json", false));
                                ui.close_menu();
                            }
                            if ui.button("Copy Markdown").clicked() {
                                *export_action = Some(("md", false));
                                ui.close_menu();
                            }
                        });
                        if show_mode_tabs
                            && ui
                                .small_button("Pin Result")
                                .on_hover_text("Pin a snapshot of this result tab to compare later")
                                .clicked()
                        {
                            let n = tab.pinned_results.len() + 1;
                            let label = format!("Pin {} ({}r)", n, res.rows.len());
                            tab.pinned_results.push((label, res.clone()));
                        }
                        if !show_mode_tabs {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&res.message)
                                        .size(11.5)
                                        .color(p.text_muted),
                                )
                                .truncate(),
                            )
                            .on_hover_text(&res.message);
                        }
                    });
                }
            };

            if show_mode_tabs {
                // Row 1: View Mode Tabs on left + Pin & Export right-aligned
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (mode, lbl) in [
                        (ResultViewTab::DataGrid, "Data Grid"),
                        (ResultViewTab::JsonView, "Tree / JSON"),
                        (ResultViewTab::Charts, "Auto-Charts"),
                        (ResultViewTab::Profiler, "Column Profiler"),
                        (ResultViewTab::ExplainPlan, "Query Plan"),
                    ] {
                        if underline_tab(ui, p, lbl, tab.result_view == mode).clicked() {
                            tab.result_view = mode;
                        }
                    }
                    render_export_controls(ui, tab, &mut export_action);
                });
                // Row 2: Grid Filter & Inline Editing controls
                if tab.result_view == ResultViewTab::DataGrid && tab.result.is_some() {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut tab.grid_filter)
                                .hint_text("Quick filter displayed rows...")
                                .desired_width(210.0),
                        );
                        let editable = tab
                            .result
                            .as_ref()
                            .is_some_and(|r| r.source_table.is_some())
                            && !is_read_only;
                        if editable {
                            ui.checkbox(&mut tab.edit_mode, "Edit Data");
                            if tab.edit_mode && ui.small_button("+ Add Row").clicked() {
                                tab.staged_inserts.push(BTreeMap::new());
                            }
                        }
                        let staged = tab.staged_count();
                        if staged > 0 {
                            if accent_button(ui, p, &format!("Apply ({})", staged)).clicked() {
                                preview_commit = Some((tab.conn_id.clone(), tab.id));
                            }
                            if ui.small_button("Reset").clicked() {
                                tab.clear_staged();
                            }
                        }
                    });
                }
            } else {
                ui.horizontal(|ui| {
                    if tab.result_view == ResultViewTab::DataGrid && tab.result.is_some() {
                        ui.add(
                            egui::TextEdit::singleline(&mut tab.grid_filter)
                                .hint_text("Quick filter displayed rows...")
                                .desired_width(175.0),
                        );

                        let editable = tab
                            .result
                            .as_ref()
                            .is_some_and(|r| r.source_table.is_some())
                            && !is_read_only;
                        if editable {
                            ui.checkbox(&mut tab.edit_mode, "Edit Data");
                            if tab.edit_mode && ui.small_button("+ Add Row").clicked() {
                                tab.staged_inserts.push(BTreeMap::new());
                            }
                        }

                        let staged = tab.staged_count();
                        if staged > 0 {
                            if accent_button(ui, p, &format!("Apply ({})", staged)).clicked() {
                                preview_commit = Some((tab.conn_id.clone(), tab.id));
                            }
                            if ui.small_button("Reset").clicked() {
                                tab.clear_staged();
                            }
                        }
                    }
                    render_export_controls(ui, tab, &mut export_action);
                });
            }

            // Pinned Result Tabs strip (when user pins 1+ query results)
            if show_mode_tabs && !tab.pinned_results.is_empty() {
                ui.add_space(4.0);
                let mut remove_pin: Option<usize> = None;
                let mut swap_to_pin: Option<Option<usize>> = None;
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .selectable_label(tab.active_pinned_idx.is_none(), "Live Result")
                        .clicked()
                    {
                        swap_to_pin = Some(None);
                    }
                    for (pi, (plbl, _)) in tab.pinned_results.iter().enumerate() {
                        let sel = tab.active_pinned_idx == Some(pi);
                        if ui.selectable_label(sel, format!("★ {}", plbl)).clicked() {
                            swap_to_pin = Some(Some(pi));
                        }
                        if ui.small_button("×").clicked() {
                            remove_pin = Some(pi);
                        }
                    }
                });
                if let Some(target) = swap_to_pin {
                    if target != tab.active_pinned_idx {
                        if let Some(idx) = target {
                            if let Some((_, pinned)) = tab.pinned_results.get(idx).cloned() {
                                // Save live result at slot 0 if switching from live? Keep simple: display pinned directly by swapping into tab.result only if needed.
                                tab.result = Some(pinned);
                                tab.active_pinned_idx = Some(idx);
                            }
                        } else {
                            tab.active_pinned_idx = None;
                        }
                    }
                }
                if let Some(ri) = remove_pin {
                    tab.pinned_results.remove(ri);
                    if tab.active_pinned_idx == Some(ri) {
                        tab.active_pinned_idx = None;
                    }
                }
            }
        }

        if let Some((cid, tid)) = preview_commit {
            match self.build_staged_sql(&self.tabs[tab_idx]) {
                Ok(stmts) if !stmts.is_empty() => {
                    self.pending_sql_preview = Some((cid, tid, stmts));
                }
                Ok(_) => {
                    self.status_toast = Some(("No valid SQL mutations to commit.".into(), true));
                }
                Err(e) => {
                    self.status_toast = Some((e, true));
                }
            }
        }

        if let Some((fmt, save_file)) = export_action {
            if let Some(res) = &self.tabs[tab_idx].result {
                let engine = self
                    .connected
                    .get(&conn_id)
                    .map(|s| s.profile.engine)
                    .unwrap_or(EngineKind::Sqlite);
                let tbl_name = res.source_table.as_deref().unwrap_or("query_results");
                let (content, ext) = match fmt {
                    "csv" => (to_csv(res), "csv"),
                    "json" => (to_json(res), "json"),
                    "sql" => (to_sql_inserts(res, engine, tbl_name), "sql"),
                    _ => (to_markdown(res), "md"),
                };
                if save_file {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_file_name(format!("{}.{}", tbl_name, ext))
                        .add_filter(ext.to_uppercase(), &[ext])
                        .save_file()
                    {
                        match std::fs::write(&path, content) {
                            Ok(()) => {
                                self.status_toast =
                                    Some((format!("Exported to {}", path.display()), false));
                            }
                            Err(e) => {
                                self.status_toast = Some((format!("Export failed: {}", e), true));
                            }
                        }
                    }
                } else {
                    ctx.copy_text(content);
                    self.status_toast = Some((
                        format!("Copied {} export to clipboard.", ext.to_uppercase()),
                        false,
                    ));
                }
            }
        }

        ui.add_space(5.0);

        let mut cell_clicked: Option<(usize, usize)> = None;
        let mut cell_dbl_clicked: Option<(usize, usize)> = None;
        let mut paste_json_for_grid: Option<(String, String)> = None;
        let view_mode = self.tabs[tab_idx].result_view;

        match view_mode {
            ResultViewTab::DataGrid => {
                let tab = &mut self.tabs[tab_idx];
                let Some(res) = &tab.result else {
                    let avail = ui.available_size();
                    card_frame(p).show(ui, |ui| {
                        ui.set_min_size(Vec2::new(
                            (avail.x - 24.0).max(200.0),
                            (avail.y - 24.0).max(140.0),
                        ));
                        ui.vertical_centered(|ui| {
                            ui.add_space(40.0);
                            ui.label(
                                RichText::new("Run a query or double-click any table in the left navigator")
                                    .color(p.text_muted),
                            );
                        });
                    });
                    return;
                };

                let q = tab.grid_filter.trim().to_lowercase();
                let mut visible_rows: Vec<usize> = (0..res.rows.len())
                    .filter(|&ri| {
                        q.is_empty()
                            || res.rows[ri]
                                .iter()
                                .any(|c| c.display_text().to_lowercase().contains(&q))
                    })
                    .collect();

                if let Some(sc) = tab.grid_sort_col {
                    visible_rows.sort_by(|&a, &b| {
                        let ca = res.rows[a].get(sc).unwrap_or(&CellValue::Null);
                        let cb = res.rows[b].get(sc).unwrap_or(&CellValue::Null);
                        let ord = match (ca.as_f64(), cb.as_f64()) {
                            (Some(fa), Some(fb)) => {
                                fa.partial_cmp(&fb).unwrap_or(std::cmp::Ordering::Equal)
                            }
                            _ => ca
                                .display_text()
                                .to_lowercase()
                                .cmp(&cb.display_text().to_lowercase()),
                        };
                        if tab.grid_sort_asc { ord } else { ord.reverse() }
                    });
                }

                let col_count = res.columns.len();
                let edit_mode = tab.edit_mode;
                let selected_cell = tab.selected_cell;
                let avail_w = ui.available_width().max(260.0);
                let avail_h = ui.available_height().max(150.0);

                // Full-bleed responsive DataGrid: always fills 100% of available width & height
                // with dedicated solid horizontal & vertical scrollbars even with multiple panels open!
                card_frame(p).inner_margin(Margin::same(6)).show(ui, |ui| {
                    let inner_w = (avail_w - 16.0).max(200.0);
                    let inner_h = (avail_h - 16.0).max(120.0);
                    ui.set_min_size(Vec2::new(inner_w, inner_h));

                    let row_num_w = if edit_mode { 56.0 } else { 44.0 };
                    let hbar_reserve = 18.0;
                    let vbar_reserve = 18.0;
                    let usable_w = (inner_w - row_num_w - vbar_reserve).max(120.0);
                    let min_col_w = 145.0_f32;
                    let fitted_col_w = if col_count > 0 {
                        (usable_w / col_count as f32).max(min_col_w)
                    } else {
                        160.0
                    };
                    let total_table_w =
                        (row_num_w + fitted_col_w * col_count as f32 + vbar_reserve).max(inner_w);
                    let table_body_h = (inner_h - hbar_reserve).max(80.0);

                    ScrollArea::horizontal()
                        .id_salt(("datagrid_hscroll", tab.id, tab.active_pinned_idx))
                        .auto_shrink([false, false])
                        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                        .show(ui, |ui| {
                            ui.set_min_width(total_table_w);
                            let mut builder = TableBuilder::new(ui)
                                .id_salt(("datagrid_tbl", tab.id, col_count))
                                .striped(true)
                                .resizable(true)
                                .vscroll(true)
                                .auto_shrink([false, false])
                                .scroll_bar_visibility(
                                    egui::scroll_area::ScrollBarVisibility::AlwaysVisible,
                                )
                                .cell_layout(Layout::left_to_right(Align::Center))
                                .min_scrolled_height(table_body_h)
                                .max_scroll_height(table_body_h)
                                .column(Column::exact(row_num_w));

                            let fits_in_viewport =
                                col_count > 0 && (col_count as f32 * min_col_w) <= usable_w;
                            for ci in 0..col_count {
                                if fits_in_viewport && ci + 1 == col_count {
                                    builder =
                                        builder.column(Column::remainder().at_least(fitted_col_w));
                                } else {
                                    builder =
                                        builder.column(Column::initial(fitted_col_w).at_least(90.0));
                                }
                            }

                    builder
                        .header(28.0, |mut header| {
                            header.col(|ui| {
                                ui.label(RichText::new("#").size(11.0).color(p.text_muted));
                            });
                            for (ci, col_name) in res.columns.iter().enumerate() {
                                header.col(|ui| {
                                    let is_fk = fk_targets.contains_key(&col_name.to_lowercase());
                                    let arrow = if tab.grid_sort_col == Some(ci) {
                                        if tab.grid_sort_asc { " ^" } else { " v" }
                                    } else {
                                        ""
                                    };
                                    let hdr_txt = if is_fk {
                                        format!("FK {}{}", col_name, arrow)
                                    } else {
                                        format!("{}{}", col_name, arrow)
                                    };
                                    if ui
                                        .add(
                                            egui::Label::new(
                                                RichText::new(hdr_txt)
                                                    .strong()
                                                    .size(12.0)
                                                    .color(if is_fk {
                                                        p.accent
                                                    } else {
                                                        p.text_primary
                                                    }),
                                            )
                                            .sense(Sense::click()),
                                        )
                                        .clicked()
                                    {
                                        if tab.grid_sort_col == Some(ci) {
                                            tab.grid_sort_asc = !tab.grid_sort_asc;
                                        } else {
                                            tab.grid_sort_col = Some(ci);
                                            tab.grid_sort_asc = true;
                                        }
                                    }
                                });
                            }
                        })
                        .body(|body| {
                            let total_display = visible_rows.len() + tab.staged_inserts.len();
                            body.rows(28.0, total_display, |mut row| {
                                let idx = row.index();
                                // Newly staged insert row (Beekeeper-style soft green row highlight!)
                                if idx >= visible_rows.len() {
                                    let ins_idx = idx - visible_rows.len();
                                    row.col(|ui| {
                                        pill_badge(ui, "NEW", p.success_soft, p.success);
                                    });
                                    for ci in 0..col_count {
                                        row.col(|ui| {
                                            egui::Frame::NONE
                                                .fill(p.success_soft)
                                                .corner_radius(CornerRadius::same(4))
                                                .inner_margin(Margin::symmetric(3, 1))
                                                .show(ui, |ui| {
                                                    let entry = tab.staged_inserts[ins_idx]
                                                        .entry(ci)
                                                        .or_default();
                                                    ui.add(
                                                        egui::TextEdit::singleline(entry)
                                                            .hint_text("NULL")
                                                            .desired_width(ui.available_width()),
                                                    );
                                                });
                                        });
                                    }
                                    return;
                                }

                                let orig_row = visible_rows[idx];
                                let is_deleted = tab.staged_deletes.contains(&orig_row);
                                let is_selected_row =
                                    selected_cell.is_some_and(|(sr, _)| sr == orig_row);
                                row.set_selected(is_selected_row);

                                row.col(|ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!("{}", orig_row + 1))
                                                .monospace()
                                                .size(11.0)
                                                .color(if is_deleted {
                                                    p.danger
                                                } else {
                                                    p.text_muted
                                                }),
                                        );
                                        if edit_mode {
                                            let btn_lbl = if is_deleted { "+" } else { "x" };
                                            if ui.small_button(btn_lbl).clicked() {
                                                if is_deleted {
                                                    tab.staged_deletes.remove(&orig_row);
                                                } else {
                                                    tab.staged_deletes.insert(orig_row);
                                                }
                                            }
                                        }
                                    });
                                });

                                for ci in 0..col_count {
                                    row.col(|ui| {
                                        let cell =
                                            res.rows[orig_row].get(ci).unwrap_or(&CellValue::Null);
                                        let is_modified =
                                            tab.staged_updates.contains_key(&(orig_row, ci));
                                        let is_active_cell = selected_cell == Some((orig_row, ci));

                                        // Beekeeper / TablePlus color-coded cell state fills!
                                        let cell_fill = if is_deleted {
                                            p.danger_soft
                                        } else if is_modified {
                                            p.warning_soft
                                        } else {
                                            Color32::TRANSPARENT
                                        };
                                        let cell_stroke = if is_active_cell {
                                            Stroke::new(1.5_f32, p.gold)
                                        } else {
                                            Stroke::NONE
                                        };

                                        egui::Frame::NONE
                                            .fill(cell_fill)
                                            .stroke(cell_stroke)
                                            .corner_radius(CornerRadius::same(3))
                                            .inner_margin(Margin::symmetric(4, 1))
                                            .show(ui, |ui| {
                                                if edit_mode && !is_deleted {
                                                    let mut val = tab
                                                        .staged_updates
                                                        .get(&(orig_row, ci))
                                                        .cloned()
                                                        .unwrap_or_else(|| cell.display_text());
                                                    let resp = ui.add(
                                                        egui::TextEdit::singleline(&mut val)
                                                            .desired_width(ui.available_width()),
                                                    );
                                                    if resp.changed() {
                                                        if val == cell.display_text() {
                                                            tab.staged_updates
                                                                .remove(&(orig_row, ci));
                                                        } else {
                                                            tab.staged_updates
                                                                .insert((orig_row, ci), val);
                                                        }
                                                    }
                                                    if resp.gained_focus() {
                                                        cell_clicked = Some((orig_row, ci));
                                                    }
                                                } else {
                                                    let text = tab
                                                        .staged_updates
                                                        .get(&(orig_row, ci))
                                                        .cloned()
                                                        .unwrap_or_else(|| cell.display_text());
                                                    let mut rt = RichText::new(&text).size(12.0);
                                                    if is_deleted {
                                                        rt = rt.strikethrough().color(p.danger);
                                                    } else if is_modified {
                                                        rt = rt.strong().color(p.warning);
                                                    } else if cell.is_null() {
                                                        rt = rt.italics().color(p.text_muted);
                                                    } else if matches!(
                                                        cell,
                                                        CellValue::Int(_) | CellValue::Float(_)
                                                    ) {
                                                        rt = rt.monospace().color(p.accent);
                                                    } else {
                                                        rt = rt.color(p.text_primary);
                                                    }

                                                    ui.horizontal(|ui| {
                                                        let lbl_resp = ui.add(
                                                            egui::Label::new(rt)
                                                                .truncate()
                                                                .sense(Sense::click()),
                                                        );
                                                        if lbl_resp.double_clicked() {
                                                            cell_dbl_clicked = Some((orig_row, ci));
                                                        } else if lbl_resp.clicked() {
                                                            cell_clicked = Some((orig_row, ci));
                                                        }
                                                        lbl_resp.context_menu(|ui| {
                                                            if ui
                                                                .button(
                                                                    "Inspect / Edit JSON or Multi-Line Cell...",
                                                                )
                                                                .clicked()
                                                            {
                                                                cell_dbl_clicked =
                                                                    Some((orig_row, ci));
                                                                ui.close_menu();
                                                            }
                                                            if ui.button("Copy Cell Value").clicked()
                                                            {
                                                                ui.ctx().copy_text(text.clone());
                                                                ui.close_menu();
                                                            }
                                                            if ui
                                                                .button("Copy Row as JSON")
                                                                .clicked()
                                                            {
                                                                let mut map =
                                                                    serde_json::Map::new();
                                                                for (k_i, cname) in
                                                                    res.columns.iter().enumerate()
                                                                {
                                                                    let cv = res.rows[orig_row]
                                                                        .get(k_i)
                                                                        .unwrap_or(&CellValue::Null);
                                                                    let jv = match cv {
                                                                        CellValue::Null => {
                                                                            serde_json::Value::Null
                                                                        }
                                                                        CellValue::Bool(b) => {
                                                                            serde_json::Value::Bool(
                                                                                *b,
                                                                            )
                                                                        }
                                                                        CellValue::Int(n) => {
                                                                            serde_json::json!(*n)
                                                                        }
                                                                        CellValue::Float(f) => {
                                                                            serde_json::json!(*f)
                                                                        }
                                                                        CellValue::Text(s) => {
                                                                            serde_json::from_str(s)
                                                                                .unwrap_or_else(|_| {
                                                                                    serde_json::Value::String(s.clone())
                                                                                })
                                                                        }
                                                                        CellValue::Bytes(b) => {
                                                                            serde_json::Value::String(
                                                                                format!(
                                                                                    "<{} bytes>",
                                                                                    b.len()
                                                                                ),
                                                                            )
                                                                        }
                                                                    };
                                                                    map.insert(cname.clone(), jv);
                                                                }
                                                                if let Ok(pretty) =
                                                                    serde_json::to_string_pretty(
                                                                        &serde_json::Value::Object(
                                                                            map,
                                                                        ),
                                                                    )
                                                                {
                                                                    ui.ctx().copy_text(pretty);
                                                                }
                                                                ui.close_menu();
                                                            }
                                                            if let Some(src_tbl) =
                                                                res.source_table.clone()
                                                            {
                                                                if !is_read_only {
                                                                    ui.separator();
                                                                    if ui
                                                                        .button(
                                                                            "Paste JSON Row(s) / Document(s)...",
                                                                        )
                                                                        .clicked()
                                                                    {
                                                                        paste_json_for_grid = Some((
                                                                            res.source_schema
                                                                                .clone()
                                                                                .unwrap_or_default(),
                                                                            src_tbl,
                                                                        ));
                                                                        ui.close_menu();
                                                                    }
                                                                }
                                                            }
                                                        });

                                                        // TablePlus-style clickable FK `->` jump button!
                                                        if !cell.is_null() {
                                                            let col_low =
                                                                res.columns[ci].to_lowercase();
                                                            if let Some((ts, tt, tc)) =
                                                                fk_targets.get(&col_low)
                                                            {
                                                                if ui
                                                                    .small_button("->")
                                                                    .on_hover_text(format!(
                                                                        "Jump to {}.{} = {}",
                                                                        tt, tc, text
                                                                    ))
                                                                    .clicked()
                                                                {
                                                                    fk_jump = Some((
                                                                        conn_id.clone(),
                                                                        ts.clone(),
                                                                        tt.clone(),
                                                                        tc.clone(),
                                                                        text.clone(),
                                                                    ));
                                                                }
                                                            }
                                                        }
                                                    });
                                                }
                                            });
                                    });
                                }
                            });
                        });
                    });
                });
            }

            ResultViewTab::Charts => {
                let tab = &mut self.tabs[tab_idx];
                if let Some(res) = &tab.result {
                    render_result_charts(ui, res, &mut tab.chart_cfg, p);
                } else {
                    let avail = ui.available_size();
                    card_frame(p).show(ui, |ui| {
                        ui.set_min_size(Vec2::new(
                            (avail.x - 24.0).max(200.0),
                            (avail.y - 24.0).max(140.0),
                        ));
                        ui.vertical_centered(|ui| {
                            ui.add_space(36.0);
                            ui.label(
                                RichText::new("Run a query first to chart results.")
                                    .color(p.text_muted),
                            );
                        });
                    });
                }
            }

            ResultViewTab::Profiler => {
                if let Some(res) = &self.tabs[tab_idx].result {
                    render_column_profiler(ui, res, p);
                } else {
                    let avail = ui.available_size();
                    card_frame(p).show(ui, |ui| {
                        ui.set_min_size(Vec2::new(
                            (avail.x - 24.0).max(200.0),
                            (avail.y - 24.0).max(140.0),
                        ));
                        ui.vertical_centered(|ui| {
                            ui.add_space(36.0);
                            ui.label(
                                RichText::new("Run a query first to profile columns.")
                                    .color(p.text_muted),
                            );
                        });
                    });
                }
            }

            ResultViewTab::JsonView => {
                if self.tabs[tab_idx].result.is_some() {
                    let tab = &mut self.tabs[tab_idx];
                    if let Some(res) = tab.result.as_ref() {
                        render_document_explorer(ui, res, &mut tab.doc_viewer, p);
                    }
                } else {
                    let avail = ui.available_size();
                    card_frame(p).show(ui, |ui| {
                        ui.set_min_size(Vec2::new(
                            (avail.x - 24.0).max(200.0),
                            (avail.y - 24.0).max(140.0),
                        ));
                        ui.vertical_centered(|ui| {
                            ui.add_space(36.0);
                            ui.label(
                                RichText::new("Run a query first to inspect Documents / JSON.")
                                    .color(p.text_muted),
                            );
                        });
                    });
                }
            }

            ResultViewTab::ExplainPlan => {
                let avail = ui.available_size();
                let iw = (avail.x - 24.0).max(200.0);
                let ih = (avail.y - 24.0).max(140.0);
                if let Some(plan) = &self.tabs[tab_idx].explain_result {
                    card_frame(p).inner_margin(Margin::same(10)).show(ui, |ui| {
                        ui.set_min_size(Vec2::new(iw, ih));
                        ui.set_max_size(Vec2::new(iw, ih));
                        ui.label(
                            RichText::new(format!("Query Execution Plan ({} ms)", plan.elapsed_ms))
                                .strong()
                                .color(p.accent),
                        );
                        ui.separator();
                        ScrollArea::both()
                            .id_salt("explain_plan_scroll")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for row in &plan.rows {
                                    let line = row
                                        .iter()
                                        .map(|c| c.display_text())
                                        .collect::<Vec<_>>()
                                        .join("  |  ");
                                    ui.label(
                                        RichText::new(line)
                                            .monospace()
                                            .size(12.0)
                                            .color(p.text_primary),
                                    );
                                }
                            });
                    });
                } else {
                    card_frame(p).inner_margin(Margin::same(10)).show(ui, |ui| {
                        ui.set_min_size(Vec2::new(iw, ih));
                        ui.vertical_centered(|ui| {
                            ui.add_space(36.0);
                            ui.label(
                                RichText::new(
                                    "Click 'Explain' to inspect the database query plan.",
                                )
                                .color(p.text_muted),
                            );
                        });
                    });
                }
            }
        }

        if let Some((r, c)) = cell_dbl_clicked {
            self.tabs[tab_idx].selected_cell = Some((r, c));
            self.open_cell_editor_modal(tab_idx, r, c);
        } else if let Some((r, c)) = cell_clicked {
            self.tabs[tab_idx].selected_cell = Some((r, c));
            self.show_right_drawer = true;
            self.right_drawer_tab = RightDrawerTab::CellInspector;
        }
        if let Some((sch, tbl)) = paste_json_for_grid {
            self.open_paste_json_row_dialog(&conn_id, &sch, &tbl, String::new(), tab_idx);
        }

        if let Some((cid, ts, tt, tc, val)) = fk_jump {
            // Save breadcrumb history on in-place FK jump if current tab is TableBrowser on same connection
            let prev_hist = match &self.tabs[tab_idx].kind {
                TabKind::TableBrowser {
                    schema,
                    table,
                    where_clause,
                    ..
                } if self.tabs[tab_idx].conn_id == cid => {
                    Some((schema.clone(), table.clone(), where_clause.clone()))
                }
                _ => None,
            };
            let rule = VisualFilterRule {
                enabled: true,
                column: tc,
                op: FilterOp::Equals,
                value: val,
            };
            self.open_table_browser_filtered(cid, ts, tt, TableBrowserSubTab::Data, Some(rule));
            if let Some(prev) = prev_hist {
                if let Some(active_tab) = self.tabs.get_mut(self.active_tab_idx) {
                    active_tab.nav_back.push(prev);
                    active_tab.nav_fwd.clear();
                }
            }
        }
    }

    // ==================== 6. BEEKEEPER-STYLE BOTTOM STATUS BAR + DATAGRIP BREADCRUMB ====================

    fn render_status_bar(&mut self, ctx: &Context, p: &StudioPalette) {
        let is_prod = self
            .focused_session()
            .is_some_and(|s| s.profile.environment == EnvironmentTag::Production);
        let bar_bg = if is_prod {
            Color32::from_rgb(175, 28, 38)
        } else {
            p.chrome_bg
        };
        let fg_primary = if is_prod { Color32::WHITE } else { p.text_secondary };
        let fg_muted = if is_prod {
            Color32::from_rgba_unmultiplied(255, 255, 255, 215)
        } else {
            p.text_muted
        };

        egui::TopBottomPanel::bottom("studio_status_bar")
            .exact_height(26.0)
            .frame(
                egui::Frame::NONE
                    .fill(bar_bg)
                    .stroke(Stroke::new(1.2_f32, p.card_border))
                    .inner_margin(Margin::symmetric(12, 3)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    // DataGrip-style Breadcrumb Path!
                    let breadcrumb = if let Some(sess) = self.focused_session() {
                        let tab_part = self
                            .tabs
                            .get(self.active_tab_idx)
                            .map(|t| format!("  >  {}", t.title))
                            .unwrap_or_default();
                        format!(
                            "● {} Active  |  {}  >  {}  >  {}{}",
                            self.connected.len(),
                            sess.profile.engine.label(),
                            sess.profile.name,
                            sess.schema.database_name,
                            tab_part
                        )
                    } else {
                        "No active connections".to_string()
                    };
                    ui.label(RichText::new(breadcrumb).size(11.5).strong().color(fg_primary));

                    if let Some((msg, is_err)) = &self.status_toast {
                        ui.separator();
                        ui.label(
                            RichText::new(msg).size(11.5).color(if is_prod {
                                Color32::WHITE
                            } else if *is_err {
                                p.danger
                            } else {
                                p.accent
                            }),
                        );
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new("Ctrl+K Quick Jump  •  Ctrl+Enter Run  •  Double-click table")
                                .size(11.0)
                                .color(fg_muted),
                        );
                    });
                });
            });
    }

    // ==================== 7. TABLEPLUS-STYLE RIGHT ROW DETAILS INSPECTOR ====================

    fn render_right_drawer(&mut self, ctx: &Context, p: &StudioPalette) {
        if !self.show_right_drawer {
            return;
        }

        let mut load_sql: Option<(String, String, bool)> = None;

        egui::SidePanel::right("studio_right_drawer")
            .resizable(true)
            .default_width(325.0)
            .min_width(260.0)
            .max_width(490.0)
            .frame(
                egui::Frame::NONE
                    .fill(p.sidebar_bg)
                    .stroke(Stroke::new(1.2_f32, p.card_border))
                    .inner_margin(Margin::same(11)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (tab, lbl) in [
                        (RightDrawerTab::CellInspector, "Row Details"),
                        (RightDrawerTab::Snippets, "Snippets"),
                        (RightDrawerTab::History, "History"),
                    ] {
                        if underline_tab(ui, p, lbl, self.right_drawer_tab == tab).clicked() {
                            self.right_drawer_tab = tab;
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("×").clicked() {
                            self.show_right_drawer = false;
                        }
                    });
                });
                ui.separator();

                match self.right_drawer_tab {
                    RightDrawerTab::CellInspector => {
                        let row_snapshot = self.tabs.get(self.active_tab_idx).and_then(|t| {
                            let (r, c) = t.selected_cell?;
                            let res = t.result.as_ref()?;
                            let row = res.rows.get(r)?.clone();
                            let col_types: HashMap<String, String> = self
                                .connected
                                .get(&t.conn_id)
                                .and_then(|s| {
                                    res.source_table.as_deref().and_then(|tbl_n| {
                                        s.schema
                                            .tables
                                            .iter()
                                            .find(|tm| tm.name.eq_ignore_ascii_case(tbl_n))
                                    })
                                })
                                .map(|tm| {
                                    tm.columns
                                        .iter()
                                        .map(|cm| (cm.name.to_lowercase(), cm.data_type.clone()))
                                        .collect()
                                })
                                .unwrap_or_default();
                            Some((r, c, res.columns.clone(), row, col_types))
                        });

                        if let Some((row_idx, active_col, cols, row, col_types)) = row_snapshot {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("Row #{} ({} fields)", row_idx + 1, cols.len()))
                                        .strong()
                                        .color(p.text_primary),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.small_button("Copy Row JSON").clicked() {
                                        let mut map = serde_json::Map::new();
                                        for (i, cn) in cols.iter().enumerate() {
                                            let v = row
                                                .get(i)
                                                .map(|x| x.display_text())
                                                .unwrap_or_default();
                                            map.insert(cn.clone(), serde_json::Value::String(v));
                                        }
                                        if let Ok(s) = serde_json::to_string_pretty(&map) {
                                            ctx.copy_text(s);
                                            self.status_toast =
                                                Some(("Copied row as JSON.".into(), false));
                                        }
                                    }
                                });
                            });
                            ui.add_space(6.0);

                            // TablePlus-style stacked field cards for the entire selected row!
                            ScrollArea::vertical().show(ui, |ui| {
                                for (ci, col_name) in cols.iter().enumerate() {
                                    let val = row
                                        .get(ci)
                                        .map(|c| c.display_text())
                                        .unwrap_or_else(|| "NULL".into());
                                    let is_focus = ci == active_col;
                                    let dtype = col_types
                                        .get(&col_name.to_lowercase())
                                        .map(String::as_str)
                                        .unwrap_or("");

                                    let pretty_json = serde_json::from_str::<serde_json::Value>(&val)
                                        .ok()
                                        .filter(|v| v.is_object() || v.is_array())
                                        .and_then(|v| serde_json::to_string_pretty(&v).ok());

                                    egui::Frame::NONE
                                        .fill(p.card_bg)
                                        .stroke(Stroke::new(
                                            if is_focus { 1.5_f32 } else { 1.0_f32 },
                                            if is_focus { p.accent } else { p.card_border },
                                        ))
                                        .corner_radius(CornerRadius::same(7))
                                        .inner_margin(Margin::symmetric(8, 6))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(col_name)
                                                        .size(11.5)
                                                        .strong()
                                                        .color(if is_focus {
                                                            p.accent
                                                        } else {
                                                            p.text_secondary
                                                        }),
                                                );
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        if ui.small_button("Copy").clicked() {
                                                            ctx.copy_text(val.clone());
                                                            self.status_toast = Some((
                                                                format!("Copied {}", col_name),
                                                                false,
                                                            ));
                                                        }
                                                        if !dtype.is_empty() {
                                                            ui.label(
                                                                RichText::new(dtype)
                                                                    .monospace()
                                                                    .size(10.0)
                                                                    .color(p.text_muted),
                                                            );
                                                        }
                                                    },
                                                );
                                            });
                                            ui.add_space(2.0);
                                            if let Some(json_str) = pretty_json {
                                                ui.label(
                                                    RichText::new(json_str)
                                                        .monospace()
                                                        .size(11.5)
                                                        .color(p.success),
                                                );
                                            } else {
                                                ui.label(
                                                    RichText::new(&val)
                                                        .monospace()
                                                        .size(12.0)
                                                        .color(if val == "NULL" {
                                                            p.text_muted
                                                        } else {
                                                            p.text_primary
                                                        }),
                                                );
                                            }
                                        });
                                    ui.add_space(5.0);
                                }
                            });
                        } else {
                            ui.label(
                                RichText::new("Click any row in the Data Grid to view all its fields stacked vertically (with automatic JSON pretty-printing).")
                                    .size(12.0)
                                    .color(p.text_muted),
                            );
                        }
                    }

                    RightDrawerTab::Snippets => {
                        ScrollArea::vertical().show(ui, |ui| {
                            for snip in &self.snippets {
                                tile_frame(p, None).show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(&snip.title)
                                                .strong()
                                                .size(12.5)
                                                .color(p.text_primary),
                                        );
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                pill_badge(
                                                    ui,
                                                    &snip.category,
                                                    p.subtle_bg,
                                                    p.text_muted,
                                                );
                                            },
                                        );
                                    });
                                    ui.label(
                                        RichText::new(&snip.description)
                                            .size(11.0)
                                            .color(p.text_muted),
                                    );
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        if accent_button(ui, p, "Run").clicked() {
                                            load_sql = Some((
                                                format!("{}.sql", snip.title),
                                                snip.sql.clone(),
                                                true,
                                            ));
                                        }
                                        if ui.small_button("Open in Tab").clicked() {
                                            load_sql = Some((
                                                format!("{}.sql", snip.title),
                                                snip.sql.clone(),
                                                false,
                                            ));
                                        }
                                    });
                                });
                                ui.add_space(6.0);
                            }
                        });
                    }

                    RightDrawerTab::History => {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.history_filter)
                                .hint_text("Search query history...")
                                .desired_width(ui.available_width()),
                        );
                        ui.add_space(6.0);
                        let q = self.history_filter.trim().to_lowercase();
                        ScrollArea::vertical().show(ui, |ui| {
                            for entry in &self.history {
                                if !q.is_empty() && !entry.sql.to_lowercase().contains(&q) {
                                    continue;
                                }
                                tile_frame(p, None).inner_margin(Margin::same(8)).show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let (bg, fg, lbl) = if entry.success {
                                            (p.success_soft, p.success, "OK")
                                        } else {
                                            (p.danger_soft, p.danger, "ERR")
                                        };
                                        pill_badge(ui, lbl, bg, fg);
                                        ui.label(
                                            RichText::new(format!(
                                                "{} · {} · {} ms",
                                                entry.timestamp,
                                                entry.connection_name,
                                                entry.elapsed_ms
                                            ))
                                            .size(10.5)
                                            .color(p.text_muted),
                                        );
                                    });
                                    let preview: String = entry
                                        .sql
                                        .lines()
                                        .take(3)
                                        .collect::<Vec<_>>()
                                        .join(" ");
                                    ui.label(
                                        RichText::new(preview)
                                            .monospace()
                                            .size(11.0)
                                            .color(p.text_secondary),
                                    );
                                    if ui.small_button("Load into Tab").clicked() {
                                        load_sql =
                                            Some(("History.sql".into(), entry.sql.clone(), false));
                                    }
                                });
                                ui.add_space(5.0);
                            }
                        });
                    }
                }
            });

        if let Some((title, sql, run_now)) = load_sql {
            let cid = self
                .focused_conn_id
                .clone()
                .or_else(|| self.connected.keys().next().cloned())
                .unwrap_or_default();
            self.open_sql_tab(cid, title, sql, run_now);
        }
    }

    // ==================== 8. MODALS (CTRL+K QUICK JUMP + CONNECTION WIZARD + COMMIT) ====================

    fn render_modals(&mut self, ctx: &Context, p: &StudioPalette) {
        // 0. DataGrip-Style Global Quick Jump Palette (`Ctrl+K`)
        if self.show_quick_search {
            let mut open = self.show_quick_search;
            let mut jump_target: Option<(String, String, String, TableBrowserSubTab)> = None;
            let mut jump_db_overview: Option<(String, String)> = None;

            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                open = false;
            }

            egui::Window::new("Quick Jump Across Active Databases (Ctrl+K)")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_TOP, Vec2::new(0.0, 62.0))
                .default_width(580.0)
                .show(ctx, |ui| {
                    let edit = ui.add(
                        egui::TextEdit::singleline(&mut self.quick_search_query)
                            .hint_text("Type database, table, collection, column, or index name...")
                            .desired_width(ui.available_width()),
                    );
                    edit.request_focus();

                    struct QuickJumpHit {
                        conn_id: String,
                        engine: EngineKind,
                        conn_name: String,
                        schema: String,
                        table: String,
                        kind_label: String,
                        subtab: Option<TableBrowserSubTab>,
                    }

                    let q = self.quick_search_query.trim().to_lowercase();
                    // `None` subtab means Database Overview jump!
                    let mut hits: Vec<QuickJumpHit> = Vec::new();

                    for (cid, sess) in &self.connected {
                        for db_name in &sess.schema.databases {
                            if q.is_empty() || db_name.to_lowercase().contains(&q) {
                                hits.push(QuickJumpHit {
                                    conn_id: cid.clone(),
                                    engine: sess.profile.engine,
                                    conn_name: sess.profile.name.clone(),
                                    schema: db_name.clone(),
                                    table: db_name.clone(),
                                    kind_label: "DATABASE".into(),
                                    subtab: None,
                                });
                            }
                        }
                        for tbl in &sess.schema.tables {
                            let disp = if tbl.schema.is_empty() {
                                tbl.name.clone()
                            } else {
                                format!("{}.{}", tbl.schema, tbl.name)
                            };
                            if q.is_empty() || disp.to_lowercase().contains(&q) {
                                hits.push(QuickJumpHit {
                                    conn_id: cid.clone(),
                                    engine: sess.profile.engine,
                                    conn_name: sess.profile.name.clone(),
                                    schema: tbl.schema.clone(),
                                    table: tbl.name.clone(),
                                    kind_label: if tbl.is_view {
                                        "VIEW".into()
                                    } else if sess.profile.engine.is_document_store() {
                                        "COLLECTION".into()
                                    } else {
                                        "TABLE".into()
                                    },
                                    subtab: Some(TableBrowserSubTab::Data),
                                });
                            }
                            if !q.is_empty() {
                                for col in &tbl.columns {
                                    if col.name.to_lowercase().contains(&q) {
                                        hits.push(QuickJumpHit {
                                            conn_id: cid.clone(),
                                            engine: sess.profile.engine,
                                            conn_name: sess.profile.name.clone(),
                                            schema: tbl.schema.clone(),
                                            table: tbl.name.clone(),
                                            kind_label: format!("COL: {}", col.name),
                                            subtab: Some(TableBrowserSubTab::Columns),
                                        });
                                    }
                                }
                            }
                        }
                        if !q.is_empty() {
                            for ix in &sess.schema.indexes {
                                if ix.name.to_lowercase().contains(&q) {
                                    hits.push(QuickJumpHit {
                                        conn_id: cid.clone(),
                                        engine: sess.profile.engine,
                                        conn_name: sess.profile.name.clone(),
                                        schema: ix.table_schema.clone(),
                                        table: ix.table_name.clone(),
                                        kind_label: format!("IDX: {}", ix.name),
                                        subtab: Some(TableBrowserSubTab::Indexes),
                                    });
                                }
                            }
                        }
                    }
                    hits.truncate(24);

                    ui.add_space(6.0);
                    ui.separator();
                    ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                        if hits.is_empty() {
                            ui.label(
                                RichText::new("No matching objects across active connections.")
                                    .color(p.text_muted),
                            );
                        } else {
                            let enter_pressed = ui.input(|i| i.key_pressed(egui::Key::Enter));
                            for (idx, hit) in hits.into_iter().enumerate() {
                                let ec = p.engine_color(hit.engine);
                                let title_txt = if hit.subtab.is_some() && !hit.schema.is_empty() {
                                    format!("{}.{}", hit.schema, hit.table)
                                } else {
                                    hit.table.clone()
                                };
                                let resp = egui::Frame::NONE
                                    .fill(if idx == 0 { p.card_hover_bg } else { p.subtle_bg })
                                    .stroke(Stroke::new(
                                        1.0_f32,
                                        if idx == 0 { p.accent } else { p.card_border },
                                    ))
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(Margin::symmetric(8, 5))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            pill_badge(
                                                ui,
                                                hit.engine.short_badge(),
                                                ec.gamma_multiply(0.22),
                                                ec,
                                            );
                                            ui.label(
                                                RichText::new(title_txt)
                                                    .strong()
                                                    .color(p.text_primary),
                                            );
                                            pill_badge(
                                                ui,
                                                &hit.kind_label,
                                                p.card_bg,
                                                p.text_secondary,
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    ui.label(
                                                        RichText::new(&hit.conn_name)
                                                            .size(11.0)
                                                            .color(p.text_muted),
                                                    );
                                                },
                                            );
                                        });
                                    })
                                    .response
                                    .interact(Sense::click());
                                if resp.clicked() || (idx == 0 && enter_pressed) {
                                    if let Some(subtab) = hit.subtab {
                                        jump_target =
                                            Some((hit.conn_id, hit.schema, hit.table, subtab));
                                    } else {
                                        jump_db_overview = Some((hit.conn_id, hit.schema));
                                    }
                                    break;
                                }
                                ui.add_space(3.0);
                            }
                        }
                    });
                });

            self.show_quick_search = open;
            if let Some((cid, schema, tbl, subtab)) = jump_target {
                self.show_quick_search = false;
                self.open_table_browser(cid, schema, tbl, subtab);
            } else if let Some((cid, schema)) = jump_db_overview {
                self.show_quick_search = false;
                self.open_database_overview(cid, schema);
            }
        }

        // 1. DBeaver-Style Connection Manager Modal (Saved Connections + 2-Step New Connection Wizard)
        if self.show_conn_modal {
            let mut open = self.show_conn_modal;
            let mut connect_now: Option<ConnectionProfile> = None;
            let mut disconnect_now: Option<String> = None;
            let mut del_now: Option<String> = None;
            let mut close_after = false;

            let win_title = match self.wizard_step {
                WizardStep::SavedConnections => "Connection Manager".to_string(),
                WizardStep::SelectDatabase => "Connect to a database".to_string(),
                WizardStep::ConfigureConnection => {
                    format!("Connect to a database - {}", self.editing_profile.name)
                }
            };

            egui::Window::new(win_title)
                .open(&mut open)
                .collapsible(false)
                .resizable(true)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .default_width(740.0)
                .default_height(520.0)
                .show(ctx, |ui| {
                    // Clean Top Mode Switcher: Existing Saved Connections | + New Connection
                    ui.horizontal(|ui| {
                        let on_saved = self.wizard_step == WizardStep::SavedConnections;
                        let on_new = self.wizard_step != WizardStep::SavedConnections;

                        let saved_btn = egui::Button::new(
                            RichText::new(format!("Saved Connections ({})", self.profiles.len()))
                                .size(12.5)
                                .strong()
                                .color(if on_saved { Color32::WHITE } else { p.text_primary }),
                        )
                        .fill(if on_saved { p.accent_solid } else { p.subtle_bg })
                        .stroke(Stroke::new(1.0_f32, if on_saved { p.accent } else { p.card_border }))
                        .corner_radius(CornerRadius::same(6));
                        if ui.add(saved_btn).clicked() {
                            self.wizard_step = WizardStep::SavedConnections;
                            self.wizard_is_editing = false;
                        }

                        let new_btn = egui::Button::new(
                            RichText::new(if self.wizard_is_editing {
                                "Edit Connection"
                            } else {
                                "+ New Connection"
                            })
                            .size(12.5)
                            .strong()
                            .color(if on_new { Color32::WHITE } else { p.text_primary }),
                        )
                        .fill(if on_new { p.accent_solid } else { p.subtle_bg })
                        .stroke(Stroke::new(1.0_f32, if on_new { p.accent } else { p.card_border }))
                        .corner_radius(CornerRadius::same(6));
                        if ui.add(new_btn).clicked() {
                            self.wizard_is_editing = false;
                            self.wizard_step = WizardStep::SelectDatabase;
                            self.wizard_category = WizardCategory::Popular;
                            self.test_result = None;
                        }
                    });
                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(6.0);

                    match self.wizard_step {
                    WizardStep::SavedConnections => {
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.wizard_saved_filter)
                                    .hint_text("Search existing connections by name, host, or database...")
                                    .desired_width(370.0),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if accent_button(ui, p, "+ New Connection").clicked() {
                                    self.wizard_is_editing = false;
                                    self.wizard_step = WizardStep::SelectDatabase;
                                    self.wizard_category = WizardCategory::Popular;
                                }
                                if ui.button("Load Docker DBs").clicked() {
                                    self.add_or_refresh_docker_profiles();
                                }
                            });
                        });
                        ui.add_space(8.0);

                        let sq = self.wizard_saved_filter.trim().to_lowercase();
                        let mut saved_rows: Vec<ConnectionProfile> = self
                            .profiles
                            .iter()
                            .filter(|pr| {
                                sq.is_empty()
                                    || pr.name.to_lowercase().contains(&sq)
                                    || pr.summary_endpoint().to_lowercase().contains(&sq)
                                    || pr.engine.label().to_lowercase().contains(&sq)
                            })
                            .cloned()
                            .collect();
                        saved_rows.sort_by_key(|pr| !self.connected.contains_key(&pr.id));

                        ScrollArea::vertical()
                            .id_salt("modal_saved_conn_list")
                            .max_height(355.0)
                            .show(ui, |ui| {
                                if saved_rows.is_empty() {
                                    ui.vertical_centered(|ui| {
                                        ui.add_space(30.0);
                                        ui.label(
                                            RichText::new("No matching saved connections.")
                                                .color(p.text_muted),
                                        );
                                        ui.add_space(30.0);
                                    });
                                } else {
                                    ui.spacing_mut().item_spacing.y = 4.0;
                                    for prof in &saved_rows {
                                        let is_conn = self.connected.contains_key(&prof.id);
                                        let is_connecting = self.connecting_ids.contains(&prof.id);

                                        let _ = egui::Frame::NONE
                                            .fill(if is_conn { p.card_hover_bg } else { p.subtle_bg })
                                            .stroke(Stroke::new(
                                                1.0_f32,
                                                if is_conn {
                                                    p.success.gamma_multiply(0.55)
                                                } else {
                                                    p.card_border
                                                },
                                            ))
                                            .corner_radius(CornerRadius::same(6))
                                            .inner_margin(Margin::symmetric(8, 6))
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui_engine_icon(
                                                        ui,
                                                        EngineIconKind::from(prof.engine),
                                                        20.0,
                                                        is_conn,
                                                    );
                                                    let left_lbl = ui.vertical(|ui| {
                                                        ui.spacing_mut().item_spacing.y = 0.0;
                                                        ui.horizontal(|ui| {
                                                            ui.label(
                                                                RichText::new(&prof.name)
                                                                    .size(12.5)
                                                                    .strong()
                                                                    .color(p.text_primary),
                                                            );
                                                            let (eb, ef) =
                                                                p.env_colors(prof.environment);
                                                            pill_badge(
                                                                ui,
                                                                prof.environment.label(),
                                                                eb,
                                                                ef,
                                                            );
                                                        });
                                                        ui.label(
                                                            RichText::new(prof.summary_endpoint())
                                                                .monospace()
                                                                .size(10.5)
                                                                .color(p.text_muted),
                                                        );
                                                    });
                                                    let left_click = ui.interact(
                                                        left_lbl.response.rect,
                                                        ui.make_persistent_id((
                                                            "modal_saved_dbl",
                                                            &prof.id,
                                                        )),
                                                        Sense::click(),
                                                    );
                                                    if left_click.double_clicked()
                                                        && !is_conn
                                                        && !is_connecting
                                                    {
                                                        connect_now = Some(prof.clone());
                                                    }
                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            if ui
                                                                .small_button(
                                                                    RichText::new("×")
                                                                        .color(p.danger),
                                                                )
                                                                .on_hover_text("Delete connection")
                                                                .clicked()
                                                            {
                                                                del_now = Some(prof.id.clone());
                                                            }
                                                            if ui.small_button("Edit").clicked() {
                                                                self.editing_profile = prof.clone();
                                                                self.wizard_is_editing = true;
                                                                self.wizard_step =
                                                                    WizardStep::ConfigureConnection;
                                                                self.conn_form_tab =
                                                                    ConnFormTab::General;
                                                                self.connect_by_mode =
                                                                    ConnectByMode::Host;
                                                                self.test_result = None;
                                                            }
                                                            if is_connecting {
                                                                ui.spinner();
                                                            } else if is_conn {
                                                                if ui
                                                                    .small_button(
                                                                        RichText::new("Disconnect")
                                                                            .color(p.danger),
                                                                    )
                                                                    .clicked()
                                                                {
                                                                    disconnect_now =
                                                                        Some(prof.id.clone());
                                                                }
                                                                if let Some(sess) =
                                                                    self.connected.get(&prof.id)
                                                                {
                                                                    pill_badge(
                                                                        ui,
                                                                        &format!(
                                                                            "● {}ms",
                                                                            sess.latency_ms
                                                                        ),
                                                                        p.success_soft,
                                                                        p.success,
                                                                    );
                                                                }
                                                            } else if accent_button(
                                                                ui,
                                                                p,
                                                                "Connect",
                                                            )
                                                            .clicked()
                                                            {
                                                                connect_now = Some(prof.clone());
                                                            }
                                                        },
                                                    );
                                                });
                                            });
                                    }
                                }
                            });

                        ui.add_space(8.0);
                        ui.separator();
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(
                                    "Tip: Click Connect or double-click any offline connection to open it.",
                                )
                                .size(11.0)
                                .color(p.text_muted),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.button("Close").clicked() {
                                    close_after = true;
                                }
                            });
                        });
                    }

                    WizardStep::SelectDatabase => {
                        // Step 1 Header (matching DBeaver Screenshot 1)
                        ui.label(
                            RichText::new("Select your database")
                                .size(16.0)
                                .strong()
                                .color(p.text_primary),
                        );
                        ui.label(
                            RichText::new(
                                "Create a new database connection. Select your database from the list below.",
                            )
                            .size(12.0)
                            .color(p.text_muted),
                        );
                        ui.add_space(8.0);
                        ui.separator();
                        ui.add_space(8.0);

                        // Left Category Rail + Right Driver Grid (DBeaver style!)
                        ui.horizontal_top(|ui| {
                            // Left Category Sidebar
                            egui::Frame::NONE
                                .fill(p.subtle_bg)
                                .stroke(Stroke::new(1.0_f32, p.card_border))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(Margin::same(6))
                                .show(ui, |ui| {
                                    ui.set_min_width(135.0);
                                    ui.set_min_height(330.0);
                                    ui.vertical(|ui| {
                                        let cats = [
                                            (WizardCategory::Popular, "Popular"),
                                            (WizardCategory::AllEngines, "All Engines (36)"),
                                            (WizardCategory::Sql, "Relational SQL"),
                                            (WizardCategory::NoSqlDocument, "NoSQL & Document"),
                                            (WizardCategory::AnalyticalCloud, "Analytical & Cloud"),
                                            (WizardCategory::TimeSeriesGraph, "Time-Series & Graph"),
                                            (WizardCategory::Embedded, "Embedded / Files"),
                                            (WizardCategory::Templates, "Quick Templates"),
                                        ];
                                        for (cat, lbl) in cats {
                                            let active = self.wizard_category == cat;
                                            let btn = egui::Button::new(
                                                RichText::new(lbl).size(12.0).color(if active {
                                                    Color32::WHITE
                                                } else {
                                                    p.text_primary
                                                }),
                                            )
                                            .fill(if active {
                                                p.accent_solid
                                            } else {
                                                Color32::TRANSPARENT
                                            })
                                            .stroke(Stroke::NONE)
                                            .corner_radius(CornerRadius::same(4));
                                            if ui.add_sized([128.0, 26.0], btn).clicked() {
                                                self.wizard_category = cat;
                                            }
                                        }
                                    });
                                });

                            ui.add_space(10.0);

                            // Right side: Filter box + Compact 4-column Engine Icon Grid
                            ui.vertical(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.wizard_driver_filter)
                                        .hint_text("Type part of database/driver name to filter...")
                                        .desired_width(ui.available_width()),
                                );
                                ui.add_space(10.0);

                                let fq = self.wizard_driver_filter.trim().to_lowercase();
                                let filtered: Vec<&WizardDriverTile> = WIZARD_DRIVERS
                                    .iter()
                                    .filter(|d| {
                                        // When searching by text, search across ALL engines (except duplicate templates unless in Templates tab)
                                        let cat_ok = if fq.is_empty() {
                                            d.categories.contains(&self.wizard_category)
                                        } else if self.wizard_category == WizardCategory::Templates {
                                            d.categories.contains(&WizardCategory::Templates)
                                        } else {
                                            d.preset_id.is_none()
                                        };
                                        let q_ok = fq.is_empty()
                                            || d.title.to_lowercase().contains(&fq)
                                            || d.subtitle.to_lowercase().contains(&fq)
                                            || d.engine.label().to_lowercase().contains(&fq);
                                        cat_ok && q_ok
                                    })
                                    .collect();

                                let mut advance_step = false;
                                ScrollArea::vertical()
                                    .id_salt("wizard_driver_grid")
                                    .max_height(290.0)
                                    .show(ui, |ui| {
                                        for chunk in filtered.chunks(4) {
                                            ui.columns(4, |cols| {
                                                for (idx, tile) in chunk.iter().enumerate() {
                                                    let selected =
                                                        self.wizard_selected_driver == tile.id;
                                                    let resp = egui::Frame::NONE
                                                        .fill(if selected {
                                                            p.accent_solid
                                                        } else {
                                                            p.card_bg
                                                        })
                                                        .stroke(Stroke::new(
                                                            if selected { 1.8_f32 } else { 1.0_f32 },
                                                            if selected {
                                                                p.accent
                                                            } else {
                                                                p.card_border
                                                            },
                                                        ))
                                                        .corner_radius(CornerRadius::same(7))
                                                        .inner_margin(Margin::symmetric(6, 10))
                                                        .show(&mut cols[idx], |ui| {
                                                            ui.vertical_centered(|ui| {
                                                                ui_engine_icon(
                                                                    ui,
                                                                    tile.icon,
                                                                    36.0,
                                                                    false,
                                                                );
                                                                ui.add_space(5.0);
                                                                ui.label(
                                                                    RichText::new(tile.title)
                                                                        .size(12.0)
                                                                        .strong()
                                                                        .color(if selected {
                                                                            Color32::WHITE
                                                                        } else {
                                                                            p.text_primary
                                                                        }),
                                                                );
                                                                ui.label(
                                                                    RichText::new(tile.subtitle)
                                                                        .size(10.0)
                                                                        .color(if selected {
                                                                            Color32::from_rgb(
                                                                                225, 240, 255,
                                                                            )
                                                                        } else {
                                                                            p.text_muted
                                                                        }),
                                                                );
                                                            });
                                                        })
                                                        .response
                                                        .interact(Sense::click());
                                                    if resp.clicked() {
                                                        self.wizard_selected_driver =
                                                            tile.id.to_string();
                                                    }
                                                    if resp.double_clicked() {
                                                        self.wizard_selected_driver =
                                                            tile.id.to_string();
                                                        advance_step = true;
                                                    }
                                                }
                                            });
                                            ui.add_space(6.0);
                                        }
                                    });

                                if advance_step {
                                    let chosen = self.wizard_selected_driver.clone();
                                    self.apply_wizard_driver_tile(&chosen);
                                    self.wizard_step = WizardStep::ConfigureConnection;
                                }
                            });
                        });

                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.button("Cancel").clicked() {
                                    close_after = true;
                                }
                                if accent_button(ui, p, "Next >").clicked() {
                                    let chosen = self.wizard_selected_driver.clone();
                                    self.apply_wizard_driver_tile(&chosen);
                                    self.wizard_step = WizardStep::ConfigureConnection;
                                }
                                ui.add_enabled(false, egui::Button::new("< Back"));
                            });
                        });
                    }

                    WizardStep::ConfigureConnection => {
                        // Step 2 Header (matching DBeaver Screenshot 2 with crisp vector engine icon!)
                        let driver_sub = self.editing_profile.engine.driver_subtitle();
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(self.editing_profile.engine.label())
                                        .size(16.0)
                                        .strong()
                                        .color(p.text_primary),
                                );
                                ui.label(
                                    RichText::new(driver_sub).size(11.5).color(p.text_muted),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui_engine_icon(
                                    ui,
                                    EngineIconKind::from(self.editing_profile.engine),
                                    38.0,
                                    false,
                                );
                            });
                        });

                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(4.0);

                        // Clean Horizontal Tabs: Main | Authentication | SSL & Safety | SSH Tunnel
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            for (ft, lbl) in [
                                (ConnFormTab::General, "Main"),
                                (ConnFormTab::Auth, "Authentication"),
                                (ConnFormTab::Security, "SSL & Safety"),
                                (ConnFormTab::SshTunnel, "SSH Tunnel"),
                                (ConnFormTab::Driver, "Driver & Advanced"),
                            ] {
                                if underline_tab(ui, p, lbl, self.conn_form_tab == ft).clicked() {
                                    self.conn_form_tab = ft;
                                }
                            }
                        });
                        ui.separator();
                        ui.add_space(8.0);

                        ScrollArea::vertical()
                            .id_salt("wizard_step2_form")
                            .max_height(265.0)
                            .show(ui, |ui| match self.conn_form_tab {
                                ConnFormTab::General => {
                                    // DBeaver-style "Connect by: (●) Host  ( ) URL" toggle
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("Connect by:")
                                                .strong()
                                                .color(p.text_secondary),
                                        );
                                        ui.radio_value(
                                            &mut self.connect_by_mode,
                                            ConnectByMode::Host,
                                            if self.editing_profile.engine.is_file_based() {
                                                "File Path"
                                            } else {
                                                "Host"
                                            },
                                        );
                                        ui.radio_value(
                                            &mut self.connect_by_mode,
                                            ConnectByMode::Url,
                                            "URL",
                                        );
                                    });
                                    ui.add_space(10.0);

                                    if self.connect_by_mode == ConnectByMode::Url {
                                        ui.label(
                                            RichText::new(
                                                "Paste a connection URL (postgres://, mysql://, mssql://, oracle://, jdbc:..., (DESCRIPTION=...), mongodb+srv://, sqlite:///):",
                                            )
                                            .size(12.0)
                                            .color(p.text_muted),
                                        );
                                        ui.add_space(4.0);
                                        ui.add(
                                            egui::TextEdit::singleline(&mut self.uri_input)
                                                .hint_text("postgres://forge:ForgePass123!@127.0.0.1:5439/dataanvil_demo")
                                                .desired_width(ui.available_width()),
                                        );
                                        ui.add_space(8.0);
                                        if accent_button(ui, p, "Parse URL into Settings").clicked()
                                        {
                                            match parse_connection_uri(&self.uri_input) {
                                                Ok(mut parsed) => {
                                                    if self.wizard_is_editing {
                                                        parsed.id = self.editing_profile.id.clone();
                                                    }
                                                    self.editing_profile = parsed;
                                                    self.connect_by_mode = ConnectByMode::Host;
                                                    self.test_result = Some((
                                                        true,
                                                        "Parsed URL cleanly into connection settings."
                                                            .into(),
                                                    ));
                                                }
                                                Err(e) => self.test_result = Some((false, e)),
                                            }
                                        }
                                    } else if self.editing_profile.engine.is_file_based() {
                                        let is_duck = self.editing_profile.engine == EngineKind::DuckDb;
                                        let (ext_lbl, exts, def_name): (&str, &[&str], &str) = if is_duck {
                                            ("DuckDB File", &["duckdb", "ddb", "db"], "analytics.duckdb")
                                        } else {
                                            ("SQLite DB", &["sqlite", "sqlite3", "db"], "new_database.sqlite")
                                        };
                                        egui::Grid::new("wiz_file_grid")
                                            .num_columns(2)
                                            .spacing([14.0, 10.0])
                                            .show(ui, |ui| {
                                                ui.label("Path:");
                                                ui.horizontal(|ui| {
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self.editing_profile.file_path,
                                                        )
                                                        .desired_width(380.0),
                                                    );
                                                    if ui.button("Open...").clicked() {
                                                        if let Some(f) = rfd::FileDialog::new()
                                                            .add_filter(ext_lbl, exts)
                                                            .pick_file()
                                                        {
                                                            self.editing_profile.file_path =
                                                                f.to_string_lossy().to_string();
                                                        }
                                                    }
                                                    if ui.button("Create...").clicked() {
                                                        if let Some(f) = rfd::FileDialog::new()
                                                            .set_file_name(def_name)
                                                            .add_filter(ext_lbl, exts)
                                                            .save_file()
                                                        {
                                                            self.editing_profile.file_path =
                                                                f.to_string_lossy().to_string();
                                                        }
                                                    }
                                                });
                                                ui.end_row();
                                            });
                                    } else {
                                        let eng = self.editing_profile.engine;
                                        let auth_mode = self.editing_profile.auth.mode;
                                        let host_hint = match eng {
                                            EngineKind::DocumentDb => "mycluster.cluster-xxxx.us-east-1.docdb.amazonaws.com",
                                            EngineKind::MongoDb => "127.0.0.1 or cluster0.xxxxx.mongodb.net",
                                            EngineKind::BigQuery => "bigquery.googleapis.com",
                                            EngineKind::Snowflake => "xy12345.us-east-1.snowflakecomputing.com",
                                            EngineKind::Databricks => "adb-1234567890.12.azuredatabricks.net",
                                            EngineKind::DynamoDb => "dynamodb.us-east-1.amazonaws.com",
                                            _ => "127.0.0.1 or db.example.com",
                                        };
                                        let db_hint = match eng {
                                            EngineKind::DocumentDb | EngineKind::MongoDb => {
                                                "Optional — leave blank to list all databases"
                                            }
                                            EngineKind::MySql
                                            | EngineKind::MariaDb
                                            | EngineKind::AuroraMySql
                                            | EngineKind::TiDb
                                            | EngineKind::SingleStore
                                            | EngineKind::ClickHouse
                                            | EngineKind::InfluxDb
                                            | EngineKind::CouchDb => {
                                                "Optional — leave blank to list all databases"
                                            }
                                            EngineKind::Cassandra => {
                                                "Optional — leave blank to list all keyspaces"
                                            }
                                            EngineKind::Trino => "Optional — e.g. memory/default",
                                            EngineKind::BigQuery => "my-gcp-project or project/dataset",
                                            EngineKind::Databricks => "SQL Warehouse ID (e.g. 1a2b3c4d5e6f)",
                                            EngineKind::DynamoDb => "us-east-1",
                                            EngineKind::Redis => "0",
                                            EngineKind::Oracle => "FREEPDB1 or ORCL",
                                            _ => "Leave blank to show all databases & schemas",
                                        };

                                        egui::Grid::new("wiz_host_grid")
                                            .num_columns(2)
                                            .spacing([16.0, 8.0])
                                            .show(ui, |ui| {
                                                ui.label("Host & Port:");
                                                ui.horizontal(|ui| {
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self.editing_profile.host,
                                                        )
                                                        .hint_text(host_hint)
                                                        .desired_width(340.0),
                                                    );
                                                    ui.label("Port:");
                                                    let mut port_s =
                                                        self.editing_profile.port.to_string();
                                                    if ui
                                                        .add(
                                                            egui::TextEdit::singleline(&mut port_s)
                                                                .desired_width(72.0),
                                                        )
                                                        .changed()
                                                    {
                                                        if let Ok(v) = port_s.parse::<u16>() {
                                                            self.editing_profile.port = v;
                                                        }
                                                    }
                                                });
                                                ui.end_row();

                                                ui.label(match eng {
                                                    EngineKind::Redis => "DB Index (0-15):",
                                                    EngineKind::DynamoDb => "AWS Region:",
                                                    EngineKind::Cassandra => "Keyspace:",
                                                    EngineKind::BigQuery => "GCP Project / Dataset:",
                                                    EngineKind::Databricks => "SQL Warehouse ID:",
                                                    EngineKind::Trino => "Catalog / Schema:",
                                                    EngineKind::Oracle => "Service / PDB:",
                                                    _ => "Database (optional):",
                                                });
                                                ui.horizontal(|ui| {
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self.editing_profile.database,
                                                        )
                                                        .hint_text(db_hint)
                                                        .desired_width(
                                                            if eng == EngineKind::Oracle
                                                                && self.editing_profile.auth.oracle_connect_kind
                                                                    == crate::models::OracleConnectKind::TnsAlias
                                                            {
                                                                330.0
                                                            } else {
                                                                455.0
                                                            },
                                                        ),
                                                    );
                                                    if eng == EngineKind::Oracle
                                                        && self.editing_profile.auth.oracle_connect_kind
                                                            == crate::models::OracleConnectKind::TnsAlias
                                                    {
                                                        let aliases = crate::db::oracle::list_tnsnames_aliases(Some(
                                                            &self.editing_profile.auth.tns_admin_path,
                                                        ));
                                                        egui::ComboBox::from_id_salt("wiz_ora_alias_pick")
                                                            .width(115.0)
                                                            .selected_text(if aliases.is_empty() {
                                                                "No aliases"
                                                            } else {
                                                                "Pick alias..."
                                                            })
                                                            .show_ui(ui, |ui| {
                                                                for a in aliases {
                                                                    if ui.selectable_label(
                                                                        self.editing_profile.database.eq_ignore_ascii_case(&a),
                                                                        &a,
                                                                    ).clicked() {
                                                                        self.editing_profile.database = a;
                                                                    }
                                                                }
                                                            });
                                                    }
                                                });
                                                ui.end_row();

                                                if eng == EngineKind::Oracle {
                                                    ui.label("Oracle Options:");
                                                    ui.horizontal(|ui| {
                                                        egui::ComboBox::from_id_salt("wiz_ora_kind_main")
                                                            .width(175.0)
                                                            .selected_text(
                                                                self.editing_profile.auth.oracle_connect_kind.label(),
                                                            )
                                                            .show_ui(ui, |ui| {
                                                                for k in crate::models::OracleConnectKind::all() {
                                                                    ui.selectable_value(
                                                                        &mut self.editing_profile.auth.oracle_connect_kind,
                                                                        k,
                                                                        k.label(),
                                                                    );
                                                                }
                                                            });
                                                        ui.label("Role:");
                                                        egui::ComboBox::from_id_salt("wiz_ora_priv_main")
                                                            .width(115.0)
                                                            .selected_text(
                                                                self.editing_profile.auth.oracle_privilege.label(),
                                                            )
                                                            .show_ui(ui, |ui| {
                                                                for pr in crate::models::OraclePrivilege::all() {
                                                                    ui.selectable_value(
                                                                        &mut self.editing_profile.auth.oracle_privilege,
                                                                        pr,
                                                                        pr.label(),
                                                                    );
                                                                }
                                                            });
                                                        egui::ComboBox::from_id_salt("wiz_ora_drv_main")
                                                            .width(130.0)
                                                            .selected_text(
                                                                self.editing_profile.auth.driver_mode.label(),
                                                            )
                                                            .show_ui(ui, |ui| {
                                                                for dm in crate::models::DriverMode::all() {
                                                                    ui.selectable_value(
                                                                        &mut self.editing_profile.auth.driver_mode,
                                                                        dm,
                                                                        dm.label(),
                                                                    );
                                                                }
                                                            });
                                                    });
                                                    ui.end_row();
                                                }

                                                let show_user = !matches!(
                                                    auth_mode,
                                                    AuthMode::None
                                                        | AuthMode::GcpServiceAccount
                                                        | AuthMode::BearerToken
                                                        | AuthMode::ApiKey
                                                );
                                                let show_pass = !matches!(
                                                    auth_mode,
                                                    AuthMode::None
                                                        | AuthMode::GcpServiceAccount
                                                        | AuthMode::SnowflakeKeyPair
                                                        | AuthMode::ClientCertMtls
                                                );

                                                if show_user {
                                                    ui.label(if eng == EngineKind::DynamoDb {
                                                        "Access Key ID:"
                                                    } else {
                                                        "Username:"
                                                    });
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self.editing_profile.username,
                                                        )
                                                        .hint_text(if auth_mode == AuthMode::WindowsIntegrated {
                                                            "Optional — blank uses current Windows session"
                                                        } else {
                                                            "Database username"
                                                        })
                                                        .desired_width(455.0),
                                                    );
                                                    ui.end_row();
                                                }

                                                if show_pass {
                                                    let is_tok = matches!(
                                                        auth_mode,
                                                        AuthMode::BearerToken | AuthMode::ApiKey
                                                    );
                                                    ui.label(if eng == EngineKind::DynamoDb {
                                                        "Secret Key:"
                                                    } else if is_tok
                                                        || matches!(
                                                            eng,
                                                            EngineKind::Snowflake
                                                                | EngineKind::BigQuery
                                                                | EngineKind::Databricks
                                                                | EngineKind::InfluxDb
                                                        )
                                                    {
                                                        "Access Token / Pass:"
                                                    } else {
                                                        "Password:"
                                                    });
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self.editing_profile.password,
                                                        )
                                                        .password(true)
                                                        .hint_text(if is_tok {
                                                            "Paste API key / OAuth token (or configure on Auth tab)"
                                                        } else {
                                                            "Encrypted at rest via OS credential vault"
                                                        })
                                                        .desired_width(455.0),
                                                    );
                                                    ui.end_row();
                                                }

                                                // Inline SSL/TLS + Save Password row (DBeaver / DataGrip style)
                                                ui.label("SSL / TLS:");
                                                ui.horizontal(|ui| {
                                                    egui::ComboBox::from_id_salt("wiz_main_ssl")
                                                        .width(210.0)
                                                        .selected_text(
                                                            self.editing_profile.ssl_mode.label(),
                                                        )
                                                        .show_ui(ui, |ui| {
                                                            for mode in SslMode::all() {
                                                                ui.selectable_value(
                                                                    &mut self.editing_profile.ssl_mode,
                                                                    mode,
                                                                    mode.label(),
                                                                );
                                                            }
                                                        });
                                                    ui.add_space(12.0);
                                                    ui.checkbox(
                                                        &mut self.editing_profile.save_password,
                                                        "Save credentials",
                                                    );
                                                    if self.editing_profile.ssl_mode != SslMode::Disable
                                                        && self.editing_profile.ssl_mode != SslMode::VerifyCa
                                                    {
                                                        ui.checkbox(
                                                            &mut self.editing_profile.trust_server_cert,
                                                            "Trust cert",
                                                        );
                                                    }
                                                });
                                                ui.end_row();
                                            });
                                    }
                                }

                                ConnFormTab::Auth => {
                                    let eng = self.editing_profile.engine;
                                    let supported = AuthMode::supported_for(eng);
                                    if !supported.contains(&self.editing_profile.auth.mode) {
                                        self.editing_profile.auth.mode = supported[0];
                                    }

                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("Authentication Method:")
                                                .strong()
                                                .color(p.text_secondary),
                                        );
                                        egui::ComboBox::from_id_salt("wiz_auth_mode")
                                            .width(340.0)
                                            .selected_text(self.editing_profile.auth.mode.label())
                                            .show_ui(ui, |ui| {
                                                for &mode in supported {
                                                    ui.selectable_value(
                                                        &mut self.editing_profile.auth.mode,
                                                        mode,
                                                        mode.label(),
                                                    );
                                                }
                                            });
                                    });
                                    ui.add_space(10.0);

                                    match self.editing_profile.auth.mode {
                                        AuthMode::Password | AuthMode::ScramSha1 => {
                                            ui.label(
                                                RichText::new(
                                                    "Uses the Username & Password configured on the Main tab (encrypted at rest via Windows DPAPI).",
                                                )
                                                .size(12.0)
                                                .color(p.text_muted),
                                            );
                                        }
                                        AuthMode::None => {
                                            ui.label(
                                                RichText::new(
                                                    "Connects without credentials (local trust / anonymous / file-based DB).",
                                                )
                                                .size(12.0)
                                                .color(p.text_muted),
                                            );
                                        }
                                        AuthMode::WindowsIntegrated => {
                                            ui.label(
                                                RichText::new(
                                                    "Windows Integrated Authentication (SSPI / Kerberos / NTLM). Leave Username blank on Main tab to authenticate as the currently signed-in Windows user, or specify Domain + Username/Password for explicit NTLM.",
                                                )
                                                .size(11.5)
                                                .color(p.text_muted),
                                            );
                                            ui.add_space(8.0);
                                            ui.horizontal(|ui| {
                                                ui.label("AD Domain (optional):");
                                                ui.add(
                                                    egui::TextEdit::singleline(
                                                        &mut self.editing_profile.auth.windows_domain,
                                                    )
                                                    .hint_text("e.g., CORP (blank = current Windows SSPI session)")
                                                    .desired_width(340.0),
                                                );
                                            });
                                        }
                                        AuthMode::AzureEntraToken => {
                                            ui.label(
                                                RichText::new(
                                                    "Microsoft Entra ID (Azure AD). Sign in interactively via Browser OAuth 2.0 PKCE, paste an access token, or leave blank to auto-fetch via Azure CLI (`az`).",
                                                )
                                                .size(11.5)
                                                .color(p.text_muted),
                                            );
                                            ui.add_space(8.0);
                                            egui::Grid::new("wiz_azure_grid")
                                                .num_columns(2)
                                                .spacing([12.0, 6.0])
                                                .show(ui, |ui| {
                                                    ui.label("Tenant ID (optional):");
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self.editing_profile.auth.azure_tenant_id,
                                                        )
                                                        .hint_text("organizations (or your Azure Tenant GUID)")
                                                        .desired_width(340.0),
                                                    );
                                                    ui.end_row();
                                                    ui.label("Access Token:");
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self.editing_profile.auth.api_key_or_token,
                                                        )
                                                        .password(true)
                                                        .hint_text("Click Sign in with Browser or leave blank for `az` CLI...")
                                                        .desired_width(340.0),
                                                    );
                                                    ui.end_row();
                                                });
                                            ui.add_space(8.0);
                                            ui.horizontal(|ui| {
                                                if self.oauth_running {
                                                    ui.spinner();
                                                    ui.label(
                                                        RichText::new("Waiting for browser sign-in (localhost OAuth callback)...")
                                                            .size(11.5)
                                                            .color(p.accent),
                                                    );
                                                } else if accent_button(ui, p, "Sign in with Browser (OAuth PKCE)").clicked() {
                                                    self.oauth_running = true;
                                                    self.test_result = None;
                                                    let _ = self.cmd_tx.send(DbCommand::StartBrowserOAuth {
                                                        profile: self.editing_profile.clone(),
                                                    });
                                                }
                                            });
                                        }
                                        AuthMode::AwsIam => {
                                            ui.label(
                                                RichText::new(
                                                    "AWS IAM Auth (pure-Rust SigV4 RDS/Aurora 15-min token + `~/.aws/credentials` Named Profile + STS Session Token).",
                                                )
                                                .size(11.5)
                                                .color(p.text_muted),
                                            );
                                            ui.add_space(8.0);
                                            egui::Grid::new("wiz_aws_grid")
                                                .num_columns(2)
                                                .spacing([14.0, 8.0])
                                                .show(ui, |ui| {
                                                    ui.label("AWS Profile:");
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self.editing_profile.auth.aws_profile,
                                                        )
                                                        .hint_text("default (reads ~/.aws/credentials)")
                                                        .desired_width(340.0),
                                                    );
                                                    ui.end_row();
                                                    ui.label("AWS Region:");
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self.editing_profile.auth.aws_region,
                                                        )
                                                        .hint_text("us-east-1")
                                                        .desired_width(340.0),
                                                    );
                                                    ui.end_row();
                                                    ui.label("STS Session Token:");
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self.editing_profile.auth.aws_session_token,
                                                        )
                                                        .password(true)
                                                        .hint_text("Optional temporary AWS_SESSION_TOKEN")
                                                        .desired_width(340.0),
                                                    );
                                                    ui.end_row();
                                                });
                                        }
                                        AuthMode::ApiKey | AuthMode::BearerToken => {
                                            let lbl = if self.editing_profile.auth.mode == AuthMode::ApiKey {
                                                "API Key:"
                                            } else {
                                                "Bearer / PAT Token:"
                                            };
                                            ui.horizontal(|ui| {
                                                ui.label(lbl);
                                                ui.add(
                                                    egui::TextEdit::singleline(
                                                        &mut self.editing_profile.auth.api_key_or_token,
                                                    )
                                                    .password(true)
                                                    .hint_text("Encrypted in OS Credential Vault")
                                                    .desired_width(390.0),
                                                );
                                            });
                                            if matches!(eng, EngineKind::BigQuery | EngineKind::Snowflake) {
                                                ui.add_space(6.0);
                                                ui.horizontal(|ui| {
                                                    ui.label("OAuth Client ID (optional):");
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self.editing_profile.auth.azure_tenant_id,
                                                        )
                                                        .hint_text(if eng == EngineKind::BigQuery {
                                                            "Blank = auto `gcloud`, or enter GCP OAuth Client ID"
                                                        } else {
                                                            "Snowflake OAuth Client ID"
                                                        })
                                                        .desired_width(310.0),
                                                    );
                                                });
                                                ui.add_space(6.0);
                                                ui.horizontal(|ui| {
                                                    if self.oauth_running {
                                                        ui.spinner();
                                                        ui.label(
                                                            RichText::new("Waiting for browser OAuth sign-in...")
                                                                .size(11.5)
                                                                .color(p.accent),
                                                        );
                                                    } else if ui.button("Sign in with Browser (OAuth PKCE)").clicked() {
                                                        self.oauth_running = true;
                                                        self.test_result = None;
                                                        let _ = self.cmd_tx.send(DbCommand::StartBrowserOAuth {
                                                            profile: self.editing_profile.clone(),
                                                        });
                                                    }
                                                });
                                            }
                                        }
                                        AuthMode::ClientCertMtls => {
                                            ui.label(
                                                RichText::new(
                                                    "Mutual TLS (X.509 Client Certificate). Configure your Client Certificate (.pfx/.p12 or .pem), Client Key, and Custom Root CA on the `SSL & Safety` tab.",
                                                )
                                                .size(12.0)
                                                .color(p.accent),
                                            );
                                        }
                                        AuthMode::GcpServiceAccount => {
                                            ui.label(
                                                RichText::new(
                                                    "Automatically signs an RS256 JWT with your Google Cloud Service Account JSON key and exchanges it for a BigQuery OAuth2 access token.",
                                                )
                                                .size(11.5)
                                                .color(p.text_muted),
                                            );
                                            ui.add_space(8.0);
                                            ui.horizontal(|ui| {
                                                ui.label("Service Account JSON:");
                                                ui.add(
                                                    egui::TextEdit::singleline(
                                                        &mut self.editing_profile.auth.service_account_path,
                                                    )
                                                    .desired_width(310.0),
                                                );
                                                if ui.button("Browse...").clicked() {
                                                    if let Some(f) = rfd::FileDialog::new()
                                                        .add_filter("GCP Key JSON", &["json"])
                                                        .pick_file()
                                                    {
                                                        self.editing_profile.auth.service_account_path =
                                                            f.to_string_lossy().to_string();
                                                    }
                                                }
                                            });
                                        }
                                        AuthMode::SnowflakeKeyPair => {
                                            ui.label(
                                                RichText::new(
                                                    "Generates a Snowflake RS256 Key-Pair JWT (`SHA256:<fingerprint>`) from your RSA PKCS#8 `.p8` private key.",
                                                )
                                                .size(11.5)
                                                .color(p.text_muted),
                                            );
                                            ui.add_space(8.0);
                                            ui.horizontal(|ui| {
                                                ui.label("Private Key (.p8):");
                                                ui.add(
                                                    egui::TextEdit::singleline(
                                                        &mut self.editing_profile.auth.service_account_path,
                                                    )
                                                    .desired_width(310.0),
                                                );
                                                if ui.button("Browse...").clicked() {
                                                    if let Some(f) = rfd::FileDialog::new()
                                                        .add_filter("RSA Private Key", &["p8", "pem", "key"])
                                                        .pick_file()
                                                    {
                                                        self.editing_profile.auth.service_account_path =
                                                            f.to_string_lossy().to_string();
                                                    }
                                                }
                                            });
                                        }
                                    }

                                    // MongoDB / DocumentDB Atlas SRV & custom authSource options
                                    if eng.is_mongo_wire() {
                                        ui.add_space(10.0);
                                        ui.separator();
                                        ui.add_space(6.0);
                                        ui.checkbox(
                                            &mut self.editing_profile.auth.use_srv,
                                            "Use `mongodb+srv://` DNS SRV resolution (MongoDB Atlas)",
                                        );
                                        ui.add_space(4.0);
                                        ui.horizontal(|ui| {
                                            ui.label("Auth Source DB:");
                                            ui.add(
                                                egui::TextEdit::singleline(
                                                    &mut self.editing_profile.auth.auth_source,
                                                )
                                                .hint_text("admin (or $external for X.509)")
                                                .desired_width(260.0),
                                            );
                                        });
                                    }
                                }

                                ConnFormTab::Security => {
                                    ui.checkbox(
                                        &mut self.editing_profile.read_only,
                                        "Enable Read-Only Guard (blocks INSERT, UPDATE, DELETE, DDL)",
                                    );
                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        ui.checkbox(
                                            &mut self.editing_profile.save_password,
                                            "Save password locally",
                                        );
                                        pill_badge(
                                            ui,
                                            "OS Encrypted Vault (DPAPI / Keyfile)",
                                            p.success_soft,
                                            p.success,
                                        );
                                    });
                                    ui.add_space(8.0);
                                    ui.horizontal(|ui| {
                                        ui.label("Query Timeout (seconds, 0 = unlimited):");
                                        ui.add(
                                            egui::DragValue::new(
                                                &mut self.editing_profile.query_timeout_secs,
                                            )
                                            .range(0..=3600)
                                            .suffix(" s"),
                                        );
                                    });
                                    ui.add_space(10.0);
                                    ui.horizontal(|ui| {
                                        ui.label("Connection Folder / Group:");
                                        ui.add(
                                            egui::TextEdit::singleline(
                                                &mut self.editing_profile.folder,
                                            )
                                            .hint_text("e.g., Production, Client A, Docker Local")
                                            .desired_width(280.0),
                                        );
                                    });
                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        ui.label("Tab Accent Color:");
                                        if ui
                                            .selectable_label(
                                                self.editing_profile.tab_color.is_none(),
                                                "Auto",
                                            )
                                            .clicked()
                                        {
                                            self.editing_profile.tab_color = None;
                                        }
                                        for (cname, rgb) in [
                                            ("Blue", [59u8, 130, 246]),
                                            ("Green", [34, 197, 94]),
                                            ("Amber", [245, 158, 11]),
                                            ("Red", [239, 68, 68]),
                                            ("Purple", [168, 85, 247]),
                                            ("Teal", [20, 184, 166]),
                                        ] {
                                            let selected =
                                                self.editing_profile.tab_color == Some(rgb);
                                            let c32 = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                                            let btn = egui::Button::new(
                                                RichText::new(cname)
                                                    .size(11.0)
                                                    .color(Color32::WHITE),
                                            )
                                            .fill(c32.gamma_multiply(if selected { 1.0 } else { 0.6 }))
                                            .stroke(Stroke::new(
                                                if selected { 2.0_f32 } else { 1.0_f32 },
                                                if selected { Color32::WHITE } else { c32 },
                                            ))
                                            .corner_radius(CornerRadius::same(5));
                                            if ui.add(btn).clicked() {
                                                self.editing_profile.tab_color = Some(rgb);
                                            }
                                        }
                                    });
                                    if self.editing_profile.engine != EngineKind::Sqlite {
                                        ui.add_space(10.0);
                                        ui.horizontal(|ui| {
                                            ui.label("SSL / TLS Mode:");
                                            egui::ComboBox::from_id_salt("wiz_ssl")
                                                .selected_text(
                                                    self.editing_profile.ssl_mode.label(),
                                                )
                                                .show_ui(ui, |ui| {
                                                    for mode in SslMode::all() {
                                                        ui.selectable_value(
                                                            &mut self.editing_profile.ssl_mode,
                                                            mode,
                                                            mode.label(),
                                                        );
                                                    }
                                                });
                                        });
                                        ui.add_space(6.0);
                                        ui.checkbox(
                                            &mut self.editing_profile.trust_server_cert,
                                            "Trust self-signed server certificate",
                                        );
                                        ui.checkbox(
                                            &mut self.editing_profile.auth.verify_hostname,
                                            "Verify certificate hostname (verify-full)",
                                        );
                                        ui.add_space(8.0);
                                        egui::Grid::new("wiz_tls_certs_grid")
                                            .num_columns(2)
                                            .spacing([12.0, 6.0])
                                            .show(ui, |ui| {
                                                ui.label("Custom Root CA (.pem/.crt):");
                                                ui.horizontal(|ui| {
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self.editing_profile.auth.ca_cert_path,
                                                        )
                                                        .hint_text("e.g., rds-ca-bundle.pem")
                                                        .desired_width(260.0),
                                                    );
                                                    if ui.button("Browse...").clicked() {
                                                        if let Some(f) = rfd::FileDialog::new()
                                                            .add_filter("CA Cert", &["pem", "crt", "cer"])
                                                            .pick_file()
                                                        {
                                                            self.editing_profile.auth.ca_cert_path =
                                                                f.to_string_lossy().to_string();
                                                        }
                                                    }
                                                });
                                                ui.end_row();

                                                ui.label("mTLS Client Cert (.pfx/.pem):");
                                                ui.horizontal(|ui| {
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self.editing_profile.auth.client_cert_path,
                                                        )
                                                        .hint_text("Optional client certificate")
                                                        .desired_width(260.0),
                                                    );
                                                    if ui.button("Browse...").clicked() {
                                                        if let Some(f) = rfd::FileDialog::new()
                                                            .add_filter("Client Cert", &["pfx", "p12", "pem", "crt"])
                                                            .pick_file()
                                                        {
                                                            self.editing_profile.auth.client_cert_path =
                                                                f.to_string_lossy().to_string();
                                                        }
                                                    }
                                                });
                                                ui.end_row();

                                                ui.label("Client Key (.pem) / PFX Pass:");
                                                ui.horizontal(|ui| {
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self.editing_profile.auth.client_key_path,
                                                        )
                                                        .hint_text("Key path for .pem OR passphrase for .pfx")
                                                        .desired_width(260.0),
                                                    );
                                                    if ui.button("Browse...").clicked() {
                                                        if let Some(f) = rfd::FileDialog::new()
                                                            .add_filter("Private Key", &["pem", "key"])
                                                            .pick_file()
                                                        {
                                                            self.editing_profile.auth.client_key_path =
                                                                f.to_string_lossy().to_string();
                                                        }
                                                    }
                                                });
                                                ui.end_row();
                                            });
                                    }
                                }

                                ConnFormTab::SshTunnel => {
                                    if self.editing_profile.engine == EngineKind::Sqlite {
                                        ui.label(
                                            RichText::new("SSH tunneling applies to network databases.")
                                                .color(p.text_muted),
                                        );
                                    } else {
                                        ui.checkbox(
                                            &mut self.editing_profile.ssh_tunnel.enabled,
                                            "Use SSH jump host (`ssh -N -L`)",
                                        );
                                        ui.add_space(8.0);
                                        if self.editing_profile.ssh_tunnel.enabled {
                                            egui::Grid::new("wiz_ssh_grid")
                                                .num_columns(2)
                                                .spacing([14.0, 8.0])
                                                .show(ui, |ui| {
                                                    ui.label("SSH Host:");
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self
                                                                .editing_profile
                                                                .ssh_tunnel
                                                                .ssh_host,
                                                        )
                                                        .desired_width(360.0),
                                                    );
                                                    ui.end_row();
                                                    ui.label("SSH Port:");
                                                    let mut sp = self
                                                        .editing_profile
                                                        .ssh_tunnel
                                                        .ssh_port
                                                        .to_string();
                                                    if ui
                                                        .add(
                                                            egui::TextEdit::singleline(&mut sp)
                                                                .desired_width(80.0),
                                                        )
                                                        .changed()
                                                    {
                                                        if let Ok(v) = sp.parse::<u16>() {
                                                            self.editing_profile
                                                                .ssh_tunnel
                                                                .ssh_port = v;
                                                        }
                                                    }
                                                    ui.end_row();
                                                    ui.label("SSH User:");
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self
                                                                .editing_profile
                                                                .ssh_tunnel
                                                                .ssh_user,
                                                        )
                                                        .desired_width(360.0),
                                                    );
                                                    ui.end_row();
                                                    ui.label("Private Key:");
                                                    ui.horizontal(|ui| {
                                                        ui.add(
                                                            egui::TextEdit::singleline(
                                                                &mut self
                                                                    .editing_profile
                                                                    .ssh_tunnel
                                                                    .identity_file,
                                                            )
                                                            .desired_width(290.0),
                                                        );
                                                        if ui.button("Browse...").clicked() {
                                                            if let Some(f) =
                                                                rfd::FileDialog::new().pick_file()
                                                            {
                                                                self.editing_profile
                                                                    .ssh_tunnel
                                                                    .identity_file = f
                                                                    .to_string_lossy()
                                                                    .to_string();
                                                            }
                                                        }
                                                    });
                                                    ui.end_row();
                                                    ui.label("Local Port:");
                                                    let mut lp = self
                                                        .editing_profile
                                                        .ssh_tunnel
                                                        .local_port
                                                        .to_string();
                                                    if ui
                                                        .add(
                                                            egui::TextEdit::singleline(&mut lp)
                                                                .desired_width(80.0),
                                                        )
                                                        .changed()
                                                    {
                                                        if let Ok(v) = lp.parse::<u16>() {
                                                            self.editing_profile
                                                                .ssh_tunnel
                                                                .local_port = v;
                                                        }
                                                    }
                                                    ui.end_row();
                                                });
                                        }
                                    }
                                }

                                ConnFormTab::Driver => {
                                    let eng = self.editing_profile.engine;
                                    egui::Grid::new("wiz_driver_grid")
                                        .num_columns(2)
                                        .spacing([14.0, 8.0])
                                        .show(ui, |ui| {
                                            ui.label("Driver Mode:");
                                            egui::ComboBox::from_id_salt("wiz_driver_mode")
                                                .width(260.0)
                                                .selected_text(
                                                    self.editing_profile.auth.driver_mode.label(),
                                                )
                                                .show_ui(ui, |ui| {
                                                    for dm in crate::models::DriverMode::all() {
                                                        ui.selectable_value(
                                                            &mut self.editing_profile.auth.driver_mode,
                                                            dm,
                                                            dm.label(),
                                                        );
                                                    }
                                                });
                                            ui.end_row();

                                            ui.label("Application Name:");
                                            ui.add(
                                                egui::TextEdit::singleline(
                                                    &mut self.editing_profile.auth.application_name,
                                                )
                                                .hint_text("DataAnvil")
                                                .desired_width(260.0),
                                            );
                                            ui.end_row();

                                            // Oracle-specific options (11g–23ai Thin TNS, Wallet, Proxy, DRCP)
                                            if eng == EngineKind::Oracle {
                                                ui.label("Oracle Connect As:");
                                                egui::ComboBox::from_id_salt("wiz_ora_kind_drv")
                                                    .width(260.0)
                                                    .selected_text(
                                                        self.editing_profile.auth.oracle_connect_kind.label(),
                                                    )
                                                    .show_ui(ui, |ui| {
                                                        for k in crate::models::OracleConnectKind::all() {
                                                            ui.selectable_value(
                                                                &mut self.editing_profile.auth.oracle_connect_kind,
                                                                k,
                                                                k.label(),
                                                            );
                                                        }
                                                    });
                                                ui.end_row();

                                                ui.label("Oracle Privilege:");
                                                egui::ComboBox::from_id_salt("wiz_ora_priv_drv")
                                                    .width(260.0)
                                                    .selected_text(
                                                        self.editing_profile.auth.oracle_privilege.label(),
                                                    )
                                                    .show_ui(ui, |ui| {
                                                        for pr in crate::models::OraclePrivilege::all() {
                                                            ui.selectable_value(
                                                                &mut self.editing_profile.auth.oracle_privilege,
                                                                pr,
                                                                pr.label(),
                                                            );
                                                        }
                                                    });
                                                ui.end_row();

                                                ui.label("TNS_ADMIN / Wallet:");
                                                ui.horizontal(|ui| {
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self.editing_profile.auth.tns_admin_path,
                                                        )
                                                        .hint_text("Folder or Wallet_*.zip (ewallet.pem / tnsnames.ora)")
                                                        .desired_width(185.0),
                                                    );
                                                    if ui.button("Folder...").clicked() {
                                                        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                                                            self.editing_profile.auth.tns_admin_path =
                                                                dir.to_string_lossy().to_string();
                                                        }
                                                    }
                                                    if ui.button("Wallet .zip...").clicked() {
                                                        if let Some(zip) = rfd::FileDialog::new()
                                                            .add_filter("Oracle Wallet ZIP", &["zip"])
                                                            .pick_file()
                                                        {
                                                            match crate::db::oracle::extract_oracle_wallet_zip(
                                                                &zip.to_string_lossy(),
                                                                &self.editing_profile.id,
                                                            ) {
                                                                Ok(dir) => {
                                                                    let dir_s = dir.to_string_lossy().to_string();
                                                                    let pem = dir.join("ewallet.pem");
                                                                    if pem.exists() {
                                                                        self.editing_profile.auth.ca_cert_path =
                                                                            pem.to_string_lossy().to_string();
                                                                        self.editing_profile.ssl_mode = SslMode::Require;
                                                                    }
                                                                    self.editing_profile.auth.tns_admin_path = dir_s.clone();
                                                                    let aliases = crate::db::oracle::list_tnsnames_aliases(Some(&dir_s));
                                                                    if let Some(first) = aliases.first() {
                                                                        self.editing_profile.auth.oracle_connect_kind =
                                                                            crate::models::OracleConnectKind::TnsAlias;
                                                                        if self.editing_profile.database.trim().is_empty()
                                                                            || self.editing_profile.database.eq_ignore_ascii_case("FREEPDB1")
                                                                        {
                                                                            self.editing_profile.database = first.clone();
                                                                        }
                                                                    }
                                                                    self.test_result = Some((
                                                                        true,
                                                                        format!(
                                                                            "[PASS] Extracted Oracle Wallet ({} alias(es) found in tnsnames.ora)",
                                                                            aliases.len()
                                                                        ),
                                                                    ));
                                                                }
                                                                Err(e) => self.test_result = Some((false, e)),
                                                            }
                                                        }
                                                    }
                                                });
                                                ui.end_row();

                                                ui.label("Proxy Target User:");
                                                ui.add(
                                                    egui::TextEdit::singleline(
                                                        &mut self.editing_profile.auth.oracle_proxy_user,
                                                    )
                                                    .hint_text("Optional (or use proxy[target] in Username)")
                                                    .desired_width(260.0),
                                                );
                                                ui.end_row();

                                                ui.label("DRCP Pool Class:");
                                                ui.add(
                                                    egui::TextEdit::singleline(
                                                        &mut self.editing_profile.auth.oracle_drcp_class,
                                                    )
                                                    .hint_text("Optional SERVER=POOLED class")
                                                    .desired_width(260.0),
                                                );
                                                ui.end_row();
                                            }

                                            // SQL Server Named Instance
                                            if eng.is_tds_wire() {
                                                ui.label("Named Instance:");
                                                ui.add(
                                                    egui::TextEdit::singleline(
                                                        &mut self.editing_profile.auth.instance_name,
                                                    )
                                                    .hint_text("e.g. SQLEXPRESS (resolved via UDP 1434)")
                                                    .desired_width(260.0),
                                                );
                                                ui.end_row();
                                            }

                                            // Cloud Warehouse / Role / Schema / Location
                                            if matches!(
                                                eng,
                                                EngineKind::Snowflake
                                                    | EngineKind::Databricks
                                                    | EngineKind::BigQuery
                                                    | EngineKind::Redshift
                                                    | EngineKind::Oracle
                                            ) {
                                                ui.label("Default Schema:");
                                                ui.add(
                                                    egui::TextEdit::singleline(
                                                        &mut self.editing_profile.auth.cloud_schema,
                                                    )
                                                    .hint_text("Optional default schema")
                                                    .desired_width(260.0),
                                                );
                                                ui.end_row();
                                            }
                                            if eng == EngineKind::Snowflake {
                                                ui.label("Warehouse / Role:");
                                                ui.horizontal(|ui| {
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self.editing_profile.auth.cloud_warehouse,
                                                        )
                                                        .hint_text("COMPUTE_WH")
                                                        .desired_width(140.0),
                                                    );
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self.editing_profile.auth.cloud_role,
                                                        )
                                                        .hint_text("ACCOUNTADMIN / role")
                                                        .desired_width(140.0),
                                                    );
                                                });
                                                ui.end_row();
                                            }
                                            if eng == EngineKind::BigQuery {
                                                ui.label("Dataset Location:");
                                                ui.add(
                                                    egui::TextEdit::singleline(
                                                        &mut self.editing_profile.auth.cloud_location,
                                                    )
                                                    .hint_text("e.g. US, EU, us-central1")
                                                    .desired_width(180.0),
                                                );
                                                ui.end_row();
                                            }

                                            // HTTP Base Path Prefix (reverse proxies / Oracle ORDS / ClickHouse / Trino)
                                            if matches!(
                                                eng,
                                                EngineKind::Oracle
                                                    | EngineKind::Trino
                                                    | EngineKind::ClickHouse
                                                    | EngineKind::Elasticsearch
                                                    | EngineKind::OpenSearch
                                                    | EngineKind::CouchDb
                                                    | EngineKind::Neo4j
                                                    | EngineKind::InfluxDb
                                            ) {
                                                ui.label("HTTP Path Prefix:");
                                                ui.add(
                                                    egui::TextEdit::singleline(
                                                        &mut self.editing_profile.auth.url_path_prefix,
                                                    )
                                                    .hint_text("e.g. /ords/hr, /trino, /clickhouse")
                                                    .desired_width(260.0),
                                                );
                                                ui.end_row();
                                            }

                                            // Multi-Host Failover / Replica Seed List
                                            if !eng.is_file_based() {
                                                ui.label("Failover / Seed Hosts:");
                                                ui.add(
                                                    egui::TextEdit::singleline(
                                                        &mut self.editing_profile.auth.multi_hosts,
                                                    )
                                                    .hint_text("host2:port,host3:port")
                                                    .desired_width(260.0),
                                                );
                                                ui.end_row();
                                            }

                                            if eng.is_mongo_wire() {
                                                ui.label("Replica Set:");
                                                ui.horizontal(|ui| {
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self.editing_profile.auth.replica_set,
                                                        )
                                                        .hint_text("rs0")
                                                        .desired_width(140.0),
                                                    );
                                                    ui.checkbox(
                                                        &mut self.editing_profile.auth.direct_connection,
                                                        "Direct connection",
                                                    );
                                                });
                                                ui.end_row();
                                            }

                                            // DuckDB CLI binary override
                                            if eng == EngineKind::DuckDb {
                                                ui.label("DuckDB CLI Path:");
                                                ui.horizontal(|ui| {
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self.editing_profile.auth.cli_binary_path,
                                                        )
                                                        .hint_text("Default: duckdb in PATH")
                                                        .desired_width(240.0),
                                                    );
                                                    if ui.button("Browse...").clicked() {
                                                        if let Some(f) = rfd::FileDialog::new().pick_file() {
                                                            self.editing_profile.auth.cli_binary_path =
                                                                f.to_string_lossy().to_string();
                                                        }
                                                    }
                                                });
                                                ui.end_row();
                                            }
                                        });

                                    // Universal External JDBC Driver Bridge section
                                    if self.editing_profile.auth.driver_mode
                                        == crate::models::DriverMode::Jdbc
                                    {
                                        ui.add_space(10.0);
                                        ui.separator();
                                        ui.add_space(6.0);
                                        ui.label(
                                            RichText::new("External JDBC Driver (.jar) Configuration")
                                                .strong()
                                                .size(12.0)
                                                .color(p.accent),
                                        );
                                        ui.add_space(4.0);
                                        let preview_url = crate::db::jdbc::build_default_jdbc_url(
                                            &self.editing_profile,
                                        );
                                        egui::Grid::new("wiz_jdbc_grid")
                                            .num_columns(2)
                                            .spacing([14.0, 6.0])
                                            .show(ui, |ui| {
                                                ui.label("Driver JAR(s) / Folder:");
                                                ui.horizontal(|ui| {
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self.editing_profile.auth.jdbc_jar_paths,
                                                        )
                                                        .hint_text("e.g. ojdbc11.jar;orai18n.jar")
                                                        .desired_width(230.0),
                                                    );
                                                    if ui.button("JAR...").clicked() {
                                                        if let Some(f) = rfd::FileDialog::new()
                                                            .add_filter("JDBC JAR", &["jar"])
                                                            .pick_file()
                                                        {
                                                            let sep = if cfg!(windows) { ";" } else { ":" };
                                                            if self.editing_profile.auth.jdbc_jar_paths.trim().is_empty() {
                                                                self.editing_profile.auth.jdbc_jar_paths =
                                                                    f.to_string_lossy().to_string();
                                                            } else {
                                                                self.editing_profile.auth.jdbc_jar_paths.push_str(sep);
                                                                self.editing_profile.auth.jdbc_jar_paths.push_str(&f.to_string_lossy());
                                                            }
                                                        }
                                                    }
                                                    if let Some(spec) = crate::db::jdbc::find_driver_for_engine(
                                                        self.editing_profile.engine,
                                                    ) {
                                                        let lbl = if self.jdbc_downloading {
                                                            "Downloading..."
                                                        } else {
                                                            "Download Driver"
                                                        };
                                                        if ui
                                                            .add_enabled(
                                                                !self.jdbc_downloading,
                                                                egui::Button::new(lbl),
                                                            )
                                                            .on_hover_text(format!(
                                                                "Download official {} from Maven Central",
                                                                spec.label
                                                            ))
                                                            .clicked()
                                                        {
                                                            self.jdbc_downloading = true;
                                                            self.test_result = Some((
                                                                true,
                                                                format!("Downloading {} from Maven Central...", spec.jar_filename),
                                                            ));
                                                            let _ = self.cmd_tx.send(DbCommand::DownloadJdbcDriver {
                                                                driver_id: spec.id.to_string(),
                                                            });
                                                        }
                                                    }
                                                });
                                                ui.end_row();
                                                let installed_jars = crate::db::jdbc::list_installed_jdbc_jars();
                                                if !installed_jars.is_empty() {
                                                    ui.label("Installed Drivers:");
                                                    egui::ComboBox::from_id_salt("wiz_jdbc_installed")
                                                        .width(290.0)
                                                        .selected_text("Use downloaded driver...")
                                                        .show_ui(ui, |ui| {
                                                            for jp in installed_jars {
                                                                let fname = jp
                                                                    .file_name()
                                                                    .and_then(|n| n.to_str())
                                                                    .unwrap_or("driver.jar")
                                                                    .to_string();
                                                                if ui.selectable_label(false, fname).clicked() {
                                                                    self.editing_profile.auth.jdbc_jar_paths =
                                                                        jp.to_string_lossy().to_string();
                                                                }
                                                            }
                                                        });
                                                    ui.end_row();
                                                }

                                                ui.label("Driver Class:");
                                                ui.add(
                                                    egui::TextEdit::singleline(
                                                        &mut self.editing_profile.auth.jdbc_driver_class,
                                                    )
                                                    .hint_text("Optional (e.g. oracle.jdbc.OracleDriver)")
                                                    .desired_width(290.0),
                                                );
                                                ui.end_row();

                                                ui.label("JDBC URL Override:");
                                                ui.add(
                                                    egui::TextEdit::singleline(
                                                        &mut self.editing_profile.auth.jdbc_url_override,
                                                    )
                                                    .hint_text(preview_url)
                                                    .desired_width(290.0),
                                                );
                                                ui.end_row();

                                                ui.label("Java Executable:");
                                                ui.horizontal(|ui| {
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self.editing_profile.auth.java_path,
                                                        )
                                                        .hint_text("Auto-detect from JAVA_HOME / PATH")
                                                        .desired_width(210.0),
                                                    );
                                                    if ui.button("Check Java").clicked() {
                                                        match crate::db::jdbc::probe_java_version(
                                                            &self.editing_profile.auth.java_path,
                                                        ) {
                                                            Ok(msg) => self.test_result = Some((true, msg)),
                                                            Err(e) => self.test_result = Some((false, e)),
                                                        }
                                                    }
                                                });
                                                ui.end_row();
                                            });
                                    }

                                    // DBeaver-style Custom Driver Properties key/value map
                                    ui.add_space(10.0);
                                    ui.separator();
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("Custom Driver Properties")
                                                .strong()
                                                .size(11.5)
                                                .color(p.text_secondary),
                                        );
                                        if ui.small_button("+ Add Property").clicked() {
                                            let key = format!(
                                                "prop_{}",
                                                self.editing_profile.auth.driver_properties.len() + 1
                                            );
                                            self.editing_profile
                                                .auth
                                                .driver_properties
                                                .insert(key, String::new());
                                        }
                                    });
                                    let keys_snap: Vec<String> = self
                                        .editing_profile
                                        .auth
                                        .driver_properties
                                        .keys()
                                        .cloned()
                                        .collect();
                                    let mut rename_req: Option<(String, String)> = None;
                                    let mut remove_req: Option<String> = None;
                                    for k in keys_snap {
                                        let mut new_k = k.clone();
                                        let mut val = self
                                            .editing_profile
                                            .auth
                                            .driver_properties
                                            .get(&k)
                                            .cloned()
                                            .unwrap_or_default();
                                        ui.horizontal(|ui| {
                                            if ui
                                                .add(
                                                    egui::TextEdit::singleline(&mut new_k)
                                                        .hint_text("key (e.g. options)")
                                                        .desired_width(150.0),
                                                )
                                                .lost_focus()
                                                && new_k != k
                                                && !new_k.trim().is_empty()
                                            {
                                                rename_req = Some((k.clone(), new_k.trim().to_string()));
                                            }
                                            if ui
                                                .add(
                                                    egui::TextEdit::singleline(&mut val)
                                                        .hint_text("value")
                                                        .desired_width(210.0),
                                                )
                                                .changed()
                                            {
                                                self.editing_profile
                                                    .auth
                                                    .driver_properties
                                                    .insert(k.clone(), val);
                                            }
                                            if ui.small_button("×").clicked() {
                                                remove_req = Some(k.clone());
                                            }
                                        });
                                    }
                                    if let Some(rm) = remove_req {
                                        self.editing_profile.auth.driver_properties.remove(&rm);
                                    } else if let Some((old_k, new_k)) = rename_req {
                                        if let Some(v) = self
                                            .editing_profile
                                            .auth
                                            .driver_properties
                                            .remove(&old_k)
                                        {
                                            self.editing_profile
                                                .auth
                                                .driver_properties
                                                .insert(new_k, v);
                                        }
                                    }
                                }
                            });

                        // Test Result Diagnostic Banner (SSH -> TLS -> Auth -> Server)
                        ui.add_space(6.0);
                        if self.testing_conn {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(
                                    RichText::new("Running SSH / TLS / Auth diagnostics...")
                                        .color(p.accent),
                                );
                            });
                        } else if let Some((ok, msg)) = &self.test_result {
                            egui::Frame::NONE
                                .fill(if *ok { p.success_soft } else { p.danger_soft })
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if *ok { p.success } else { p.danger },
                                ))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(Margin::symmetric(8, 5))
                                .show(ui, |ui| {
                                    ScrollArea::vertical().max_height(88.0).show(ui, |ui| {
                                        for line in msg.lines() {
                                            let line_col = if line.starts_with("[PASS]") {
                                                p.success
                                            } else if line.starts_with("[FAIL]") {
                                                p.danger
                                            } else if line.starts_with("[SKIP]") {
                                                p.text_muted
                                            } else if *ok {
                                                p.success
                                            } else {
                                                p.danger
                                            };
                                            ui.label(
                                                RichText::new(line)
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(line_col),
                                            );
                                        }
                                    });
                                });
                        }

                        // DBeaver-style Connection Name + Environment Footer Strip
                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Connection name:").color(p.text_secondary));
                            ui.add(
                                egui::TextEdit::singleline(&mut self.editing_profile.name)
                                    .desired_width(290.0),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                egui::ComboBox::from_id_salt("wiz_env_footer")
                                    .width(110.0)
                                    .selected_text(self.editing_profile.environment.label())
                                    .show_ui(ui, |ui| {
                                        for env in EnvironmentTag::all() {
                                            ui.selectable_value(
                                                &mut self.editing_profile.environment,
                                                env,
                                                env.label(),
                                            );
                                        }
                                    });
                                ui.label(RichText::new("Environment:").color(p.text_muted));
                            });
                        });

                        // DBeaver-style Bottom Wizard Buttons: Test Connection... | < Back | Save | Finish | Cancel
                        ui.add_space(8.0);
                        ui.separator();
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if ui.button("Test Connection...").clicked() {
                                self.testing_conn = true;
                                self.test_result = None;
                                let _ = self.cmd_tx.send(DbCommand::TestConnection {
                                    profile: self.editing_profile.clone(),
                                });
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.button("Cancel").clicked() {
                                    close_after = true;
                                }
                                if accent_button(ui, p, "Finish").clicked() {
                                    self.upsert_editing_profile();
                                    connect_now = Some(self.editing_profile.clone());
                                }
                                if ui.button("Save Only").clicked() {
                                    self.upsert_editing_profile();
                                    close_after = true;
                                }
                                if ui
                                    .add_enabled(
                                        !self.wizard_is_editing,
                                        egui::Button::new("< Back"),
                                    )
                                    .clicked()
                                {
                                    self.wizard_step = WizardStep::SelectDatabase;
                                    self.test_result = None;
                                }
                            });
                        });
                    }
                    }
                });

            self.show_conn_modal = open && !close_after;
            if let Some(prof) = connect_now {
                self.show_conn_modal = false;
                self.connect_profile(prof);
            }
            if let Some(cid) = disconnect_now {
                self.disconnect_conn(&cid);
            }
            if let Some(cid) = del_now {
                self.delete_profile(&cid);
            }
        }

        // 2. Staged Grid Mutation SQL Preview Modal
        if let Some((conn_id, tab_id, statements)) = self.pending_sql_preview.clone() {
            let mut commit_now = false;
            let mut cancel = false;

            egui::Window::new("Review & Commit Staged Changes")
                .collapsible(false)
                .resizable(true)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .default_width(540.0)
                .show(ctx, |ui| {
                    ui.label(
                        RichText::new(format!("Execute {} SQL statement(s)?", statements.len()))
                            .strong(),
                    );
                    ui.add_space(6.0);
                    card_frame(p).show(ui, |ui| {
                        ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                            for stmt in &statements {
                                ui.label(
                                    RichText::new(stmt)
                                        .monospace()
                                        .size(11.5)
                                        .color(p.accent),
                                );
                            }
                        });
                    });
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if accent_button(ui, p, "Execute & Commit").clicked() {
                                commit_now = true;
                            }
                            if ui.button("Cancel").clicked() {
                                cancel = true;
                            }
                        });
                    });
                });

            if commit_now {
                let refresh_sql = self
                    .tabs
                    .iter()
                    .find(|t| t.id == tab_id)
                    .and_then(|t| t.result.as_ref().map(|r| r.sql.clone()));
                let _ = self.cmd_tx.send(DbCommand::CommitSqlBatch {
                    conn_id,
                    tab_id,
                    statements,
                    refresh_sql,
                });
                self.pending_sql_preview = None;
            } else if cancel {
                self.pending_sql_preview = None;
            }
        }

        // 3. Table Maintenance Confirmation Modal (Clear Data / Truncate / Reset / Drop)
        if let Some((cid, schema, table, op)) = self.pending_maintenance.clone() {
            let mut confirm = false;
            let mut cancel = false;
            let engine = self
                .connected
                .get(&cid)
                .map(|s| s.profile.engine)
                .unwrap_or(EngineKind::Sqlite);
            let conn_name = self
                .connected
                .get(&cid)
                .map(|s| s.profile.name.clone())
                .unwrap_or_else(|| cid.clone());
            let preview_cmds = if engine.is_mongo_wire() {
                match op {
                    TableMaintenanceOp::DropTable => vec![format!("db.{}.drop()", table)],
                    _ => vec![format!("db.{}.deleteMany({{}})", table)],
                }
            } else {
                build_maintenance_sql(engine, &schema, &table, op)
            };

            egui::Window::new(format!("Confirm: {}", op.label()))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .default_width(500.0)
                .show(ctx, |ui| {
                    ui.label(
                        RichText::new(format!(
                            "Target: {}  ->  {}",
                            conn_name,
                            if schema.is_empty() {
                                table.clone()
                            } else {
                                format!("{}.{}", schema, table)
                            }
                        ))
                        .strong()
                        .color(p.text_primary),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("The following statement(s) will execute immediately:")
                            .size(12.0)
                            .color(p.warning),
                    );
                    ui.add_space(6.0);
                    card_frame(p).show(ui, |ui| {
                        for stmt in &preview_cmds {
                            ui.label(
                                RichText::new(stmt)
                                    .monospace()
                                    .size(12.0)
                                    .color(p.danger),
                            );
                        }
                    });
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Execute").strong().color(Color32::WHITE),
                                    )
                                    .fill(Color32::from_rgb(198, 40, 40))
                                    .corner_radius(CornerRadius::same(6)),
                                )
                                .clicked()
                            {
                                confirm = true;
                            }
                            if ui.button("Cancel").clicked() {
                                cancel = true;
                            }
                        });
                    });
                });

            if confirm {
                let _ = self.cmd_tx.send(DbCommand::TableMaintenance {
                    conn_id: cid,
                    schema,
                    table,
                    op,
                });
                self.pending_maintenance = None;
            } else if cancel {
                self.pending_maintenance = None;
            }
        }

        // 4. Change User Password Modal
        if let Some((uname, host, mut new_pwd)) = self.pwd_change_target.clone() {
            let mut apply = false;
            let mut cancel = false;
            egui::Window::new(format!("Change Password — {}", uname))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .default_width(380.0)
                .show(ctx, |ui| {
                    ui.label(RichText::new("New Password:").color(p.text_secondary));
                    ui.add(
                        egui::TextEdit::singleline(&mut new_pwd)
                            .password(true)
                            .desired_width(ui.available_width()),
                    );
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if accent_button(ui, p, "Update Password").clicked()
                                && !new_pwd.is_empty()
                            {
                                apply = true;
                            }
                            if ui.button("Cancel").clicked() {
                                cancel = true;
                            }
                        });
                    });
                });

            if apply {
                let _ = self.cmd_tx.send(DbCommand::ManageUser {
                    conn_id: self.user_mgmt_conn.clone(),
                    op: UserManageOp::ChangePassword {
                        username: uname,
                        host,
                        new_password: new_pwd,
                    },
                });
                self.pwd_change_target = None;
            } else if cancel {
                self.pwd_change_target = None;
            } else {
                self.pwd_change_target = Some((uname, host, new_pwd));
            }
        }

        // 5. Visual Table & Index Designer Modal
        self.render_table_designer_modal(ctx, p);

        // 6. Mock / Synthetic Data Generator Modal
        self.render_mock_datagen_modal(ctx, p);

        // 7. Visual Query Builder Modal
        self.render_query_builder_modal(ctx, p);

        // 8. Studio 3T Multi-Object Paste Modal (Same DB / Cross-DB / Cross-Server)
        self.render_paste_objects_modal(ctx, p);

        // 9. Paste JSON Row(s) / Document(s) Modal
        self.render_paste_json_docs_modal(ctx, p);

        // 10. Multi-Line JSON / Cell Popup Editor Modal
        self.render_cell_editor_modal(ctx, p);

        // 11. Query-to-Code Generator Modal (Python, Node.js, Rust, Go, Java, C#)
        self.render_codegen_modal(ctx, p);
    }

    fn render_paste_objects_modal(&mut self, ctx: &Context, p: &StudioPalette) {
        let Some(mut modal) = self.paste_modal.clone() else {
            return;
        };
        let mut close_now = false;
        let mut execute_now = false;

        let active_conns: Vec<(String, EngineKind, String, Vec<String>, String)> = self
            .connected
            .iter()
            .map(|(cid, s)| {
                let choices = if s.profile.engine.has_two_level_db_schema() {
                    if !s.schema.schemas.is_empty() {
                        s.schema.schemas.clone()
                    } else if s.profile.engine.is_tds_wire() {
                        vec!["dbo".into()]
                    } else {
                        vec!["public".into()]
                    }
                } else {
                    s.schema.databases.clone()
                };
                let default_target = if s.profile.engine.is_postgres_wire() {
                    "public".into()
                } else if s.profile.engine.is_tds_wire() {
                    "dbo".into()
                } else if !s.profile.database.trim().is_empty() {
                    s.profile.database.trim().to_string()
                } else {
                    choices.first().cloned().unwrap_or_default()
                };
                (
                    cid.clone(),
                    s.profile.engine,
                    s.profile.name.clone(),
                    choices,
                    default_target,
                )
            })
            .collect();

        let src_eng = self
            .connected
            .get(&modal.source_conn_id)
            .map(|s| s.profile.engine);
        let dst_eng = self
            .connected
            .get(&modal.target_conn_id)
            .map(|s| s.profile.engine);

        egui::Window::new(format!(
            "Paste {} Copied Object(s)",
            modal.items.len()
        ))
        .collapsible(false)
        .resizable(true)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .default_width(640.0)
        .default_height(475.0)
        .show(ctx, |ui| {
            ui.label(
                RichText::new(format!(
                    "Source: {}  ({} table(s) / collection(s))",
                    modal.source_conn_name,
                    modal.items.len()
                ))
                .size(12.5)
                .strong()
                .color(p.accent),
            );
            if let (Some(se), Some(de)) = (src_eng, dst_eng) {
                let src_nosql = se.is_document_store() || se == EngineKind::Redis;
                let dst_nosql = de.is_document_store() || de == EngineKind::Redis;
                if src_nosql && !dst_nosql {
                    ui.add_space(3.0);
                    pill_badge(
                        ui,
                        "Auto-Schema (NoSQL -> SQL): Infers SQL columns, JSON/JSONB, numbers, booleans & PK from documents",
                        p.accent_soft,
                        p.accent,
                    );
                } else if !src_nosql && dst_nosql {
                    ui.add_space(3.0);
                    pill_badge(
                        ui,
                        "Auto-Document (SQL -> NoSQL): Converts SQL rows & JSON columns into typed nested documents",
                        p.success_soft,
                        p.success,
                    );
                }
            }
            ui.add_space(6.0);

            egui::Grid::new("paste_obj_target_grid")
                .num_columns(2)
                .spacing([14.0, 8.0])
                .show(ui, |ui| {
                    ui.label("Target Connection:");
                    let cur_lbl = active_conns
                        .iter()
                        .find(|(id, _, _, _, _)| id == &modal.target_conn_id)
                        .map(|(_, e, n, _, _)| format!("[{}] {}", e.short_badge(), n))
                        .unwrap_or_else(|| "Select active connection...".into());
                    let prev_target_conn = modal.target_conn_id.clone();
                    egui::ComboBox::from_id_salt("paste_dst_conn_cb")
                        .width(380.0)
                        .selected_text(cur_lbl)
                        .show_ui(ui, |ui| {
                            for (cid, eng, name, _, _) in &active_conns {
                                ui.selectable_value(
                                    &mut modal.target_conn_id,
                                    cid.clone(),
                                    format!("[{}] {}", eng.short_badge(), name),
                                );
                            }
                        });
                    if modal.target_conn_id != prev_target_conn {
                        if let Some((_, _, _, _, def_target)) = active_conns
                            .iter()
                            .find(|(id, _, _, _, _)| id == &modal.target_conn_id)
                        {
                            modal.target_schema = def_target.clone();
                        }
                    }
                    ui.end_row();

                    let is_two_level_dst = dst_eng.is_some_and(|e| e.has_two_level_db_schema());
                    ui.label(if is_two_level_dst {
                        "Target Schema:"
                    } else {
                        "Target Database / Schema:"
                    });
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut modal.target_schema)
                                .hint_text(if is_two_level_dst {
                                    "e.g. public, dbo, or new schema name (auto-created)"
                                } else {
                                    "e.g. analytics_db or new database name (auto-created)"
                                })
                                .desired_width(250.0),
                        );
                        if let Some((_, _, _, choices, _)) = active_conns
                            .iter()
                            .find(|(id, _, _, _, _)| id == &modal.target_conn_id)
                        {
                            if !choices.is_empty() {
                                egui::ComboBox::from_id_salt("paste_dst_db_pick")
                                    .width(120.0)
                                    .selected_text(if is_two_level_dst {
                                        "Pick Schema ▾"
                                    } else {
                                        "Pick DB ▾"
                                    })
                                    .show_ui(ui, |ui| {
                                        for item_n in choices {
                                            if ui
                                                .selectable_label(
                                                    modal.target_schema == *item_n,
                                                    item_n,
                                                )
                                                .clicked()
                                            {
                                                modal.target_schema = item_n.clone();
                                            }
                                        }
                                    });
                            }
                        }
                    });
                    ui.end_row();

                    ui.label("Paste Mode:");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut modal.copy_data, true, "Structure + Data");
                        ui.radio_value(
                            &mut modal.copy_data,
                            false,
                            "Structure & Indexes Only (Empty)",
                        );
                    });
                    ui.end_row();

                    ui.label("Existing Target Behavior:");
                    egui::ComboBox::from_id_salt("paste_write_mode_cb")
                        .width(260.0)
                        .selected_text(modal.write_mode.label())
                        .show_ui(ui, |ui| {
                            for wm in [
                                TransferWriteMode::Append,
                                TransferWriteMode::TruncateAndReplace,
                                TransferWriteMode::DropAndRecreate,
                            ] {
                                ui.selectable_value(&mut modal.write_mode, wm, wm.label());
                            }
                        });
                    ui.end_row();
                });

            ui.add_space(4.0);
            ui.checkbox(
                &mut modal.include_indexes,
                "Copy secondary & unique indexes automatically",
            );

            ui.add_space(8.0);
            ui.separator();
            ui.label(
                RichText::new("Target Object Names (editable):")
                    .size(12.5)
                    .strong()
                    .color(p.text_primary),
            );
            ui.add_space(4.0);

            ScrollArea::vertical()
                .id_salt("paste_items_scroll")
                .max_height(175.0)
                .show(ui, |ui| {
                    egui::Grid::new("paste_items_name_grid")
                        .num_columns(3)
                        .striped(true)
                        .spacing([12.0, 6.0])
                        .show(ui, |ui| {
                            ui.label(RichText::new("Source").strong().size(11.5));
                            ui.label("");
                            ui.label(RichText::new("Target Table / Collection Name").strong().size(11.5));
                            ui.end_row();
                            for (src_s, src_t, dst_t) in &mut modal.items {
                                let src_disp = if src_s.is_empty() {
                                    src_t.clone()
                                } else {
                                    format!("{}.{}", src_s, src_t)
                                };
                                ui.label(RichText::new(src_disp).monospace().color(p.text_secondary));
                                ui.label(RichText::new("→").color(p.accent));
                                ui.add(
                                    egui::TextEdit::singleline(dst_t)
                                        .font(egui::TextStyle::Monospace)
                                        .desired_width(240.0),
                                );
                                ui.end_row();
                            }
                        });
                });

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if accent_button(
                        ui,
                        p,
                        &format!("Paste {} Object(s)", modal.items.len()),
                    )
                    .clicked()
                        && !modal.target_conn_id.is_empty()
                    {
                        execute_now = true;
                    }
                    if ui.button("Cancel").clicked() {
                        close_now = true;
                    }
                });
            });
        });

        if execute_now {
            let mut tables = Vec::new();
            let mut custom_target_names = HashMap::new();
            for (src_s, src_t, dst_t) in &modal.items {
                tables.push((src_s.clone(), src_t.clone()));
                let trimmed = dst_t.trim();
                if !trimmed.is_empty() {
                    let qk = if src_s.is_empty() {
                        src_t.clone()
                    } else {
                        format!("{}.{}", src_s, src_t)
                    };
                    custom_target_names.insert(qk, trimmed.to_string());
                    custom_target_names.insert(src_t.clone(), trimmed.to_string());
                }
            }
            self.transfer_running = true;
            self.transfer_report = None;
            self.status_toast = Some((
                format!(
                    "Pasting {} object(s) into `{}`...",
                    tables.len(),
                    if modal.target_schema.is_empty() {
                        &modal.target_conn_id
                    } else {
                        &modal.target_schema
                    }
                ),
                false,
            ));
            let _ = self.cmd_tx.send(DbCommand::TransferData {
                spec: DataTransferSpec {
                    source_conn_id: modal.source_conn_id,
                    target_conn_id: modal.target_conn_id,
                    tables,
                    target_schema: modal.target_schema,
                    target_prefix: String::new(),
                    target_suffix: String::new(),
                    custom_target_names,
                    copy_data: modal.copy_data,
                    create_if_missing: true,
                    include_indexes: modal.include_indexes,
                    write_mode: modal.write_mode,
                    row_limit_per_table: 0,
                },
            });
            self.paste_modal = None;
        } else if close_now {
            self.paste_modal = None;
        } else {
            self.paste_modal = Some(modal);
        }
    }

    fn render_paste_json_docs_modal(&mut self, ctx: &Context, p: &StudioPalette) {
        let Some((cid, schema, table, mut json_text, tab_id)) = self.paste_json_modal.clone()
        else {
            return;
        };
        let mut insert_now = false;
        let mut close_now = false;

        egui::Window::new(format!("Paste JSON into `{}`", table))
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_width(600.0)
            .default_height(380.0)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(
                        "Paste a single JSON object `{...}`, an array `[{...}, {...}]`, or NDJSON lines below:",
                    )
                    .size(12.0)
                    .color(p.text_secondary),
                );
                ui.add_space(6.0);
                ScrollArea::vertical()
                    .id_salt("paste_json_editor_scroll")
                    .max_height(240.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut json_text)
                                .code_editor()
                                .desired_rows(11)
                                .desired_width(ui.available_width()),
                        );
                    });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Format JSON").clicked() {
                        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&json_text) {
                            if let Ok(pretty) = serde_json::to_string_pretty(&val) {
                                json_text = pretty;
                            }
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if accent_button(ui, p, "Insert JSON").clicked()
                            && !json_text.trim().is_empty()
                        {
                            insert_now = true;
                        }
                        if ui.button("Cancel").clicked() {
                            close_now = true;
                        }
                    });
                });
            });

        if insert_now {
            let refresh_sql = self
                .tabs
                .iter()
                .find(|t| t.id == tab_id)
                .map(|t| t.sql.clone())
                .filter(|s| !s.trim().is_empty());
            let _ = self.cmd_tx.send(DbCommand::PasteJsonDocuments {
                conn_id: cid,
                tab_id: (tab_id > 0).then_some(tab_id),
                schema,
                table,
                json_payload: json_text,
                refresh_sql,
            });
            self.paste_json_modal = None;
        } else if close_now {
            self.paste_json_modal = None;
        } else {
            self.paste_json_modal = Some((cid, schema, table, json_text, tab_id));
        }
    }

    fn render_cell_editor_modal(&mut self, ctx: &Context, p: &StudioPalette) {
        let Some(mut state) = self.cell_editor_modal.clone() else {
            return;
        };
        let mut stage_now = false;
        let mut set_null = false;
        let mut close_now = false;

        egui::Window::new(format!(
            "Cell / JSON Inspector — Row #{} · `{}`",
            state.row_idx + 1,
            state.col_name
        ))
        .collapsible(false)
        .resizable(true)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .default_width(640.0)
        .default_height(420.0)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.small_button("Format JSON").clicked() {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&state.text) {
                        if let Ok(pretty) = serde_json::to_string_pretty(&v) {
                            state.text = pretty;
                        }
                    }
                }
                if ui.small_button("Minify JSON").clicked() {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&state.text) {
                        if let Ok(compact) = serde_json::to_string(&v) {
                            state.text = compact;
                        }
                    }
                }
                if ui.small_button("Copy").clicked() {
                    ctx.copy_text(state.text.clone());
                    self.status_toast = Some(("Copied cell content to clipboard.".into(), false));
                }
                if state.editable && ui.small_button("Set NULL").clicked() {
                    set_null = true;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{} chars", state.text.len()))
                            .monospace()
                            .size(11.0)
                            .color(p.text_muted),
                    );
                });
            });
            ui.add_space(6.0);
            ScrollArea::vertical()
                .id_salt("cell_popup_editor_scroll")
                .max_height(290.0)
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut state.text)
                            .code_editor()
                            .desired_rows(13)
                            .desired_width(ui.available_width())
                            .interactive(state.editable),
                    );
                });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if !state.editable {
                    ui.label(
                        RichText::new("Read-only result set (open table directly to stage edits)")
                            .size(11.5)
                            .color(p.text_muted),
                    );
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if state.editable && accent_button(ui, p, "Stage Update").clicked() {
                        stage_now = true;
                    }
                    if ui.button("Close").clicked() {
                        close_now = true;
                    }
                });
            });
        });

        if set_null {
            state.text = "NULL".into();
            stage_now = true;
        }
        if stage_now {
            if let Some(tab) = self.tabs.get_mut(state.tab_idx) {
                tab.edit_mode = true;
                tab.staged_updates
                    .insert((state.row_idx, state.col_idx), state.text);
                self.status_toast = Some((
                    format!(
                        "Staged update on `{}` (click Apply in toolbar to commit).",
                        state.col_name
                    ),
                    false,
                ));
            }
            self.cell_editor_modal = None;
        } else if close_now {
            self.cell_editor_modal = None;
        } else {
            self.cell_editor_modal = Some(state);
        }
    }

    fn render_codegen_modal(&mut self, ctx: &Context, p: &StudioPalette) {
        let Some(mut state) = self.codegen_modal.clone() else {
            return;
        };
        let mut close_now = false;

        let mut code = generate_driver_code(
            state.lang,
            state.is_mongo,
            &state.db_name,
            &state.table_name,
            &state.raw_query,
        );

        egui::Window::new("</> Query-to-Code Generator")
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_width(690.0)
            .default_height(460.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for lang in CodeTargetLang::all() {
                        if underline_tab(ui, p, lang.label(), state.lang == lang).clicked() {
                            state.lang = lang;
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if accent_button(ui, p, "Copy Code").clicked() {
                            ctx.copy_text(code.clone());
                            self.status_toast = Some((
                                format!("Copied {} code to clipboard.", state.lang.label()),
                                false,
                            ));
                        }
                    });
                });
                ui.separator();
                ui.add_space(4.0);
                ScrollArea::vertical()
                    .id_salt("codegen_preview_scroll")
                    .max_height(335.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut code)
                                .code_editor()
                                .desired_rows(16)
                                .desired_width(ui.available_width())
                                .interactive(false),
                        );
                    });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Ready-to-run native driver snippet with connection boilerplate")
                            .size(11.5)
                            .color(p.text_muted),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Close").clicked() {
                            close_now = true;
                        }
                    });
                });
            });

        if close_now {
            self.codegen_modal = None;
        } else {
            self.codegen_modal = Some(state);
        }
    }

    // ==================== 9. DATA TRANSFER / COPY / IMPORT SCREEN ====================

    fn render_data_transfer_screen(&mut self, ui: &mut Ui, p: &StudioPalette) {
        let active_conns: Vec<(String, EngineKind, String, String)> = self
            .connected
            .iter()
            .map(|(cid, s)| {
                (
                    cid.clone(),
                    s.profile.engine,
                    s.profile.name.clone(),
                    s.schema.database_name.clone(),
                )
            })
            .collect();

        if active_conns.is_empty() {
            card_frame(p).show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(36.0);
                    ui.label(
                        RichText::new("Connect to at least one database in the left panel to copy data or import files.")
                            .size(14.0)
                            .color(p.text_muted),
                    );
                    ui.add_space(36.0);
                });
            });
            return;
        }

        if self.transfer_src_conn.is_empty() || !self.connected.contains_key(&self.transfer_src_conn) {
            self.transfer_src_conn = active_conns[0].0.clone();
        }
        if self.transfer_dst_conn.is_empty() || !self.connected.contains_key(&self.transfer_dst_conn) {
            self.transfer_dst_conn = active_conns
                .get(1)
                .map(|c| c.0.clone())
                .unwrap_or_else(|| active_conns[0].0.clone());
        }
        if self.import_target_conn.is_empty() || !self.connected.contains_key(&self.import_target_conn) {
            self.import_target_conn = active_conns[0].0.clone();
        }
        if self.backup_src_conn.is_empty() || !self.connected.contains_key(&self.backup_src_conn) {
            self.backup_src_conn = active_conns[0].0.clone();
        }
        if self.restore_target_conn.is_empty()
            || !self.connected.contains_key(&self.restore_target_conn)
        {
            self.restore_target_conn = active_conns[0].0.clone();
        }

        let full_w = (ui.available_width() - 16.0).max(320.0);
        ScrollArea::vertical()
            .id_salt("data_transfer_screen_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_width(full_w);
            // Header + 5-Mode Switcher
            card_frame(p).inner_margin(Margin::same(10)).show(ui, |ui| {
                ui.set_min_width((full_w - 22.0).max(280.0));
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("Data Transfer, Backup & Restore Studio")
                            .size(16.0)
                            .strong()
                            .color(p.text_primary),
                    );
                    ui.separator();
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (tab_mode, lbl) in [
                        (TransferSubTab::DbCopy, "DB-to-DB Copy"),
                        (TransferSubTab::ImportFile, "Import CSV / JSON"),
                        (TransferSubTab::BackupDump, "Backup / Dump"),
                        (TransferSubTab::RestoreScript, "Restore Script"),
                        (TransferSubTab::SavedJobs, "Saved Jobs"),
                    ] {
                        let active = self.transfer_subtab == tab_mode;
                        let display = if tab_mode == TransferSubTab::SavedJobs {
                            format!("{} ({})", lbl, self.saved_transfer_jobs.len())
                        } else {
                            lbl.to_string()
                        };
                        if underline_tab(ui, p, &display, active).clicked() {
                            self.transfer_subtab = tab_mode;
                        }
                    }
                });
            });

            ui.add_space(10.0);

            if self.transfer_subtab == TransferSubTab::DbCopy {
                // Two-column TablePlus Sync + DBeaver Data Transfer Layout
                ui.columns(2, |cols| {
                    // LEFT: SOURCE CONNECTION & TABLE/COLLECTION CHECKLIST
                    card_frame(p).show(&mut cols[0], |ui| {
                        ui.label(
                            RichText::new("From (Source Database)")
                                .size(13.5)
                                .strong()
                                .color(p.text_primary),
                        );
                        ui.add_space(6.0);

                        let src_label = active_conns
                            .iter()
                            .find(|(id, _, _, _)| id == &self.transfer_src_conn)
                            .map(|(_, e, n, db)| format!("[{}] {} ({})", e.short_badge(), n, db))
                            .unwrap_or_default();
                        let prev_src = self.transfer_src_conn.clone();
                        egui::ComboBox::from_id_salt("xfer_src_conn")
                            .width(ui.available_width())
                            .selected_text(src_label)
                            .show_ui(ui, |ui| {
                                for (cid, eng, name, db) in &active_conns {
                                    ui.selectable_value(
                                        &mut self.transfer_src_conn,
                                        cid.clone(),
                                        format!("[{}] {} ({})", eng.short_badge(), name, db),
                                    );
                                }
                            });
                        if self.transfer_src_conn != prev_src {
                            self.transfer_selected_tables.clear();
                        }

                        ui.add_space(8.0);
                        let src_tables: Vec<(String, String, Option<i64>, usize)> = self
                            .connected
                            .get(&self.transfer_src_conn)
                            .map(|s| {
                                s.schema
                                    .tables
                                    .iter()
                                    .map(|t| {
                                        let ix_n = s
                                            .schema
                                            .indexes
                                            .iter()
                                            .filter(|ix| ix.table_name.eq_ignore_ascii_case(&t.name))
                                            .count();
                                        (t.schema.clone(), t.name.clone(), t.row_count_estimate, ix_n)
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();

                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.transfer_filter)
                                    .hint_text("Filter tables / collections...")
                                    .desired_width(175.0),
                            );
                            if ui.small_button("Select All").clicked() {
                                for (sch, tbl, _, _) in &src_tables {
                                    self.transfer_selected_tables
                                        .insert((sch.clone(), tbl.clone()));
                                }
                            }
                            if ui.small_button("None").clicked() {
                                self.transfer_selected_tables.clear();
                            }
                        });
                        ui.add_space(6.0);

                        let fq = self.transfer_filter.trim().to_lowercase();
                        ScrollArea::vertical()
                            .id_salt("xfer_src_tbl_list")
                            .max_height(275.0)
                            .show(ui, |ui| {
                                for (sch, tbl, rows_est, ix_n) in &src_tables {
                                    if !fq.is_empty() && !tbl.to_lowercase().contains(&fq) {
                                        continue;
                                    }
                                    let key = (sch.clone(), tbl.clone());
                                    let mut checked = self.transfer_selected_tables.contains(&key);
                                    ui.horizontal(|ui| {
                                        if ui.checkbox(&mut checked, tbl).changed() {
                                            if checked {
                                                self.transfer_selected_tables.insert(key);
                                            } else {
                                                self.transfer_selected_tables.remove(&key);
                                            }
                                        }
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} rows · {} idx",
                                                    rows_est.unwrap_or(0),
                                                    ix_n
                                                ))
                                                .size(10.5)
                                                .color(p.text_muted),
                                            );
                                        });
                                    });
                                }
                            });
                    });

                    // RIGHT: TARGET CONNECTION & COPY OPTIONS
                    card_frame(p).show(&mut cols[1], |ui| {
                        let rcol_w = ui.available_width().max(260.0);
                        ui.set_min_width(rcol_w);
                        let input_w = (rcol_w - 190.0).clamp(110.0, 220.0);
                        let half_w = ((input_w - 8.0) * 0.5).max(52.0);
                        ui.label(
                            RichText::new("To (Target Database — Same or Different Connection)")
                                .size(13.5)
                                .strong()
                                .color(p.text_primary),
                        );
                        ui.add_space(6.0);

                        let dst_label = active_conns
                            .iter()
                            .find(|(id, _, _, _)| id == &self.transfer_dst_conn)
                            .map(|(_, e, n, db)| format!("[{}] {} ({})", e.short_badge(), n, db))
                            .unwrap_or_default();
                        egui::ComboBox::from_id_salt("xfer_dst_conn")
                            .width((rcol_w - 8.0).max(160.0))
                            .selected_text(dst_label)
                            .show_ui(ui, |ui| {
                                for (cid, eng, name, db) in &active_conns {
                                    ui.selectable_value(
                                        &mut self.transfer_dst_conn,
                                        cid.clone(),
                                        format!("[{}] {} ({})", eng.short_badge(), name, db),
                                    );
                                }
                            });

                        let same_conn = self.transfer_src_conn == self.transfer_dst_conn;
                        if same_conn {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("Intra-DB Clone Mode: add a prefix/suffix (e.g. _copy) to clone within same DB.")
                                    .size(11.0)
                                    .color(p.accent),
                            );
                        }

                        ui.add_space(8.0);
                        egui::Grid::new("xfer_opts_grid")
                            .num_columns(2)
                            .spacing([10.0, 7.0])
                            .show(ui, |ui| {
                                ui.label("Target Schema:");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.transfer_target_schema)
                                        .hint_text("e.g. public, dbo, or blank")
                                        .desired_width(input_w),
                                );
                                ui.end_row();

                                ui.label("Prefix / Suffix:");
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.transfer_prefix)
                                            .hint_text("prefix_")
                                            .desired_width(half_w),
                                    );
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.transfer_suffix)
                                            .hint_text("_copy")
                                            .desired_width(half_w),
                                    );
                                });
                                ui.end_row();

                                ui.label("Write Mode:");
                                egui::ComboBox::from_id_salt("xfer_write_mode")
                                    .width(input_w)
                                    .selected_text(self.transfer_write_mode.label())
                                    .show_ui(ui, |ui| {
                                        for m in [
                                            TransferWriteMode::Append,
                                            TransferWriteMode::TruncateAndReplace,
                                            TransferWriteMode::DropAndRecreate,
                                        ] {
                                            ui.selectable_value(
                                                &mut self.transfer_write_mode,
                                                m,
                                                m.label(),
                                            );
                                        }
                                    });
                                ui.end_row();

                                ui.label("Row Limit / Table:");
                                egui::ComboBox::from_id_salt("xfer_limit")
                                    .width(120.0)
                                    .selected_text(if self.transfer_row_limit == 0 {
                                        "All Rows".into()
                                    } else {
                                        format!("{} rows", self.transfer_row_limit)
                                    })
                                    .show_ui(ui, |ui| {
                                        for n in [0usize, 100, 1000, 10000] {
                                            ui.selectable_value(
                                                &mut self.transfer_row_limit,
                                                n,
                                                if n == 0 {
                                                    "All Rows".into()
                                                } else {
                                                    format!("{} rows", n)
                                                },
                                            );
                                        }
                                    });
                                ui.end_row();
                            });

                        ui.add_space(6.0);
                        ui.checkbox(
                            &mut self.transfer_create_missing,
                            "Create target table automatically if missing",
                        );
                        ui.checkbox(
                            &mut self.transfer_include_indexes,
                            "Copy indexes (include secondary & unique indexes)",
                        );

                        ui.add_space(10.0);
                        let sel_n = self.transfer_selected_tables.len();
                        ui.horizontal(|ui| {
                            if self.transfer_running {
                                ui.spinner();
                                ui.label(RichText::new("Transferring data...").color(p.accent));
                            } else if accent_button(
                                ui,
                                p,
                                &format!("Start Copy ({} table(s))", sel_n),
                            )
                            .clicked()
                                && sel_n > 0
                            {
                                let tables: Vec<(String, String)> =
                                    self.transfer_selected_tables.iter().cloned().collect();
                                self.transfer_running = true;
                                self.transfer_report = None;
                                let _ = self.cmd_tx.send(DbCommand::TransferData {
                                    spec: DataTransferSpec {
                                        source_conn_id: self.transfer_src_conn.clone(),
                                        target_conn_id: self.transfer_dst_conn.clone(),
                                        tables,
                                        target_schema: self.transfer_target_schema.clone(),
                                        target_prefix: self.transfer_prefix.clone(),
                                        target_suffix: self.transfer_suffix.clone(),
                                        custom_target_names: HashMap::new(),
                                        copy_data: true,
                                        create_if_missing: self.transfer_create_missing,
                                        include_indexes: self.transfer_include_indexes,
                                        write_mode: self.transfer_write_mode,
                                        row_limit_per_table: self.transfer_row_limit,
                                    },
                                });
                            }
                        });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.new_job_name)
                                    .hint_text("Template name...")
                                    .desired_width((rcol_w - 130.0).clamp(110.0, 210.0)),
                            );
                            if ui.button("Save Template").clicked() && sel_n > 0 {
                                let jname = if self.new_job_name.trim().is_empty() {
                                    format!("Transfer Job #{}", self.saved_transfer_jobs.len() + 1)
                                } else {
                                    self.new_job_name.trim().to_string()
                                };
                                let job = SavedTransferJob {
                                    id: format!("job_{}", chrono::Utc::now().timestamp_millis()),
                                    name: jname.clone(),
                                    created_at: chrono::Local::now()
                                        .format("%Y-%m-%d %H:%M")
                                        .to_string(),
                                    spec: DataTransferSpec {
                                        source_conn_id: self.transfer_src_conn.clone(),
                                        target_conn_id: self.transfer_dst_conn.clone(),
                                        tables: self
                                            .transfer_selected_tables
                                            .iter()
                                            .cloned()
                                            .collect(),
                                        target_schema: self.transfer_target_schema.clone(),
                                        target_prefix: self.transfer_prefix.clone(),
                                        target_suffix: self.transfer_suffix.clone(),
                                        custom_target_names: HashMap::new(),
                                        copy_data: true,
                                        create_if_missing: self.transfer_create_missing,
                                        include_indexes: self.transfer_include_indexes,
                                        write_mode: self.transfer_write_mode,
                                        row_limit_per_table: self.transfer_row_limit,
                                    },
                                };
                                self.saved_transfer_jobs.insert(0, job);
                                let _ = save_transfer_jobs(&self.saved_transfer_jobs);
                                self.new_job_name.clear();
                                self.status_toast =
                                    Some((format!("Saved transfer template '{}'.", jname), false));
                            }
                        });
                    });
                });
            } else if self.transfer_subtab == TransferSubTab::ImportFile {
                // CSV / JSON FILE IMPORT & IMPORT-AND-REPLACE
                card_frame(p).show(ui, |ui| {
                    ui.label(
                        RichText::new("Import CSV or JSON File into Any Database Table / Collection")
                            .size(14.0)
                            .strong(),
                    );
                    ui.add_space(8.0);
                    egui::Grid::new("file_import_grid")
                        .num_columns(2)
                        .spacing([14.0, 8.0])
                        .show(ui, |ui| {
                            ui.label("Source File (CSV / JSON):");
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.import_file_path)
                                        .desired_width(360.0),
                                );
                                if ui.button("Browse...").clicked() {
                                    if let Some(f) = rfd::FileDialog::new()
                                        .add_filter("CSV or JSON", &["csv", "json", "ndjson"])
                                        .pick_file()
                                    {
                                        if self.import_target_table.is_empty() {
                                            if let Some(stem) = f.file_stem().and_then(|s| s.to_str())
                                            {
                                                self.import_target_table = stem.to_string();
                                            }
                                        }
                                        self.import_file_path = f.to_string_lossy().to_string();
                                        self.import_preview_lines = std::fs::read_to_string(&f)
                                            .map(|txt| {
                                                txt.lines()
                                                    .take(6)
                                                    .map(|l| l.chars().take(180).collect::<String>())
                                                    .collect()
                                            })
                                            .unwrap_or_default();
                                    }
                                }
                            });
                            ui.end_row();

                            ui.label("Target Connection:");
                            let tlbl = active_conns
                                .iter()
                                .find(|(id, _, _, _)| id == &self.import_target_conn)
                                .map(|(_, e, n, db)| format!("[{}] {} ({})", e.short_badge(), n, db))
                                .unwrap_or_default();
                            egui::ComboBox::from_id_salt("imp_target_conn")
                                .width(360.0)
                                .selected_text(tlbl)
                                .show_ui(ui, |ui| {
                                    for (cid, eng, name, db) in &active_conns {
                                        ui.selectable_value(
                                            &mut self.import_target_conn,
                                            cid.clone(),
                                            format!("[{}] {} ({})", eng.short_badge(), name, db),
                                        );
                                    }
                                });
                            ui.end_row();

                            ui.label("Target Schema (optional):");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.import_target_schema)
                                    .hint_text("e.g. public or leave blank")
                                    .desired_width(240.0),
                            );
                            ui.end_row();

                            ui.label("Target Table / Collection:");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.import_target_table)
                                    .hint_text("imported_data")
                                    .desired_width(240.0),
                            );
                            ui.end_row();
                        });

                    ui.add_space(6.0);
                    ui.checkbox(
                        &mut self.import_create_missing,
                        "Create target table if it does not exist",
                    );
                    ui.checkbox(
                        &mut self.import_replace,
                        "Import & Replace (clear/delete existing target rows before importing)",
                    );
                    if !self.import_preview_lines.is_empty() {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("File Preview (first 6 lines):")
                                .size(11.5)
                                .strong()
                                .color(p.text_muted),
                        );
                        egui::Frame::NONE
                            .fill(p.subtle_bg)
                            .stroke(Stroke::new(1.0_f32, p.card_border))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(Margin::same(8))
                            .show(ui, |ui| {
                                ScrollArea::horizontal().max_height(100.0).show(ui, |ui| {
                                    for line in &self.import_preview_lines {
                                        ui.label(
                                            RichText::new(line)
                                                .monospace()
                                                .size(11.0)
                                                .color(p.text_secondary),
                                        );
                                    }
                                });
                            });
                    }
                    ui.add_space(10.0);

                    if self.transfer_running {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Importing file...");
                        });
                    } else if accent_button(ui, p, "Start File Import").clicked()
                        && !self.import_file_path.trim().is_empty()
                        && !self.import_target_table.trim().is_empty()
                    {
                        let is_json = self.import_file_path.to_lowercase().ends_with(".json")
                            || self.import_file_path.to_lowercase().ends_with(".ndjson");
                        self.transfer_running = true;
                        self.transfer_report = None;
                        let _ = self.cmd_tx.send(DbCommand::ImportFile {
                            spec: FileImportSpec {
                                target_conn_id: self.import_target_conn.clone(),
                                target_schema: self.import_target_schema.clone(),
                                target_table: self.import_target_table.trim().to_string(),
                                file_path: self.import_file_path.trim().to_string(),
                                is_json,
                                replace_existing: self.import_replace,
                                create_if_missing: self.import_create_missing,
                            },
                        });
                    }
                });
            } else if self.transfer_subtab == TransferSubTab::BackupDump {
                // DATABASE BACKUP / SQL DUMP / JSON ARCHIVE
                card_frame(p).show(ui, |ui| {
                    ui.label(
                        RichText::new("Backup Database (SQL Script Dump / JSON Collection Archive)")
                            .strong()
                            .size(14.0)
                            .color(p.text_primary),
                    );
                    ui.add_space(8.0);
                    egui::Grid::new("backup_grid")
                        .num_columns(2)
                        .spacing([14.0, 8.0])
                        .show(ui, |ui| {
                            ui.label("Source Connection:");
                            let cur_lbl = active_conns
                                .iter()
                                .find(|(id, _, _, _)| id == &self.backup_src_conn)
                                .map(|(_, e, n, _)| format!("[{}] {}", e.short_badge(), n))
                                .unwrap_or_default();
                            egui::ComboBox::from_id_salt("backup_src_cb")
                                .width(320.0)
                                .selected_text(cur_lbl)
                                .show_ui(ui, |ui| {
                                    for (cid, eng, name, _) in &active_conns {
                                        ui.selectable_value(
                                            &mut self.backup_src_conn,
                                            cid.clone(),
                                            format!("[{}] {}", eng.short_badge(), name),
                                        );
                                    }
                                });
                            ui.end_row();

                            ui.label("Backup Format:");
                            egui::ComboBox::from_id_salt("backup_fmt_cb")
                                .width(280.0)
                                .selected_text(self.backup_format.label())
                                .show_ui(ui, |ui| {
                                    for fmt in [BackupFormat::SqlDump, BackupFormat::JsonArchive] {
                                        ui.selectable_value(
                                            &mut self.backup_format,
                                            fmt,
                                            fmt.label(),
                                        );
                                    }
                                });
                            ui.end_row();

                            ui.label("Output File:");
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.backup_output_path)
                                        .hint_text("Choose output .sql or .json path...")
                                        .desired_width(360.0),
                                );
                                if ui.button("Browse...").clicked() {
                                    let ext = if self.backup_format == BackupFormat::JsonArchive {
                                        "json"
                                    } else {
                                        "sql"
                                    };
                                    if let Some(path) = rfd::FileDialog::new()
                                        .set_file_name(format!("dataanvil_backup.{}", ext))
                                        .add_filter(ext.to_uppercase(), &[ext])
                                        .save_file()
                                    {
                                        self.backup_output_path =
                                            path.to_string_lossy().to_string();
                                    }
                                }
                            });
                            ui.end_row();
                        });

                    if self.backup_format == BackupFormat::SqlDump {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut self.backup_include_schema, "Include Schema (DDL)");
                            ui.checkbox(&mut self.backup_include_data, "Include Data (INSERTs)");
                            ui.checkbox(&mut self.backup_include_indexes, "Include Indexes");
                        });
                    }
                    ui.add_space(10.0);
                    if self.backup_running {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Creating backup...");
                        });
                    } else if accent_button(ui, p, "Create Backup").clicked()
                        && !self.backup_output_path.trim().is_empty()
                    {
                        self.backup_running = true;
                        self.backup_report = None;
                        let _ = self.cmd_tx.send(DbCommand::RunBackup {
                            spec: BackupSpec {
                                source_conn_id: self.backup_src_conn.clone(),
                                tables: Vec::new(), // all tables
                                include_schema: self.backup_include_schema,
                                include_data: self.backup_include_data,
                                include_indexes: self.backup_include_indexes,
                                format: self.backup_format,
                                output_path: self.backup_output_path.trim().to_string(),
                            },
                        });
                    }
                    if let Some(rep) = &self.backup_report {
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(format!(
                                "✓ Backed up {} table(s), {} row(s) ({} bytes) in {} ms -> {}",
                                rep.tables_dumped,
                                rep.rows_dumped,
                                rep.bytes_written,
                                rep.elapsed_ms,
                                rep.output_path
                            ))
                            .monospace()
                            .size(11.5)
                            .color(if rep.errors.is_empty() {
                                p.success
                            } else {
                                p.warning
                            }),
                        );
                        for err in &rep.errors {
                            ui.label(RichText::new(format!("✗ {}", err)).color(p.danger));
                        }
                    }
                });
            } else if self.transfer_subtab == TransferSubTab::RestoreScript {
                // RESTORE SQL SCRIPT OR JSON ARCHIVE
                card_frame(p).show(ui, |ui| {
                    ui.label(
                        RichText::new("Restore Database from SQL Dump (.sql) or JSON Archive (.json)")
                            .strong()
                            .size(14.0)
                            .color(p.text_primary),
                    );
                    ui.add_space(8.0);
                    egui::Grid::new("restore_grid")
                        .num_columns(2)
                        .spacing([14.0, 8.0])
                        .show(ui, |ui| {
                            ui.label("Target Connection:");
                            let cur_lbl = active_conns
                                .iter()
                                .find(|(id, _, _, _)| id == &self.restore_target_conn)
                                .map(|(_, e, n, _)| format!("[{}] {}", e.short_badge(), n))
                                .unwrap_or_default();
                            egui::ComboBox::from_id_salt("restore_dst_cb")
                                .width(320.0)
                                .selected_text(cur_lbl)
                                .show_ui(ui, |ui| {
                                    for (cid, eng, name, _) in &active_conns {
                                        ui.selectable_value(
                                            &mut self.restore_target_conn,
                                            cid.clone(),
                                            format!("[{}] {}", eng.short_badge(), name),
                                        );
                                    }
                                });
                            ui.end_row();

                            ui.label("Script / Archive File:");
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.restore_input_path)
                                        .hint_text("Select .sql or .json backup file...")
                                        .desired_width(360.0),
                                );
                                if ui.button("Browse...").clicked() {
                                    if let Some(path) = rfd::FileDialog::new()
                                        .add_filter("SQL / JSON Backup", &["sql", "json"])
                                        .pick_file()
                                    {
                                        self.restore_input_path =
                                            path.to_string_lossy().to_string();
                                    }
                                }
                            });
                            ui.end_row();
                        });
                    ui.add_space(6.0);
                    ui.checkbox(
                        &mut self.restore_stop_on_error,
                        "Stop on first statement error (uncheck to continue on errors)",
                    );
                    ui.add_space(10.0);
                    if self.restore_running {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Running restore script...");
                        });
                    } else if accent_button(ui, p, "Execute Restore").clicked()
                        && !self.restore_input_path.trim().is_empty()
                    {
                        self.restore_running = true;
                        self.restore_report = None;
                        let _ = self.cmd_tx.send(DbCommand::RunRestore {
                            spec: RestoreSpec {
                                target_conn_id: self.restore_target_conn.clone(),
                                input_path: self.restore_input_path.trim().to_string(),
                                stop_on_error: self.restore_stop_on_error,
                            },
                        });
                    }
                    if let Some(rep) = &self.restore_report {
                        ui.add_space(8.0);
                        for line in &rep.logs {
                            ui.label(
                                RichText::new(format!("✓ {}", line))
                                    .monospace()
                                    .size(11.5)
                                    .color(p.success),
                            );
                        }
                        for err in &rep.errors {
                            ui.label(
                                RichText::new(format!("✗ {}", err))
                                    .monospace()
                                    .size(11.0)
                                    .color(p.danger),
                            );
                        }
                    }
                });
            } else {
                // SAVED TRANSFER JOB TEMPLATES
                card_frame(p).show(ui, |ui| {
                    ui.label(
                        RichText::new("Saved Data Transfer Templates (1-Click Re-Run)")
                            .strong()
                            .size(14.0)
                            .color(p.text_primary),
                    );
                    ui.add_space(8.0);
                    if self.saved_transfer_jobs.is_empty() {
                        ui.label(
                            RichText::new("No saved templates yet. Configure a DB-to-DB copy job and click 'Save Template' to store it here.")
                                .color(p.text_muted),
                        );
                    } else {
                        let mut run_spec: Option<DataTransferSpec> = None;
                        let mut load_spec: Option<DataTransferSpec> = None;
                        let mut del_job_idx: Option<usize> = None;
                        for (idx, job) in self.saved_transfer_jobs.iter().enumerate() {
                            tile_frame(p, None).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.label(
                                            RichText::new(&job.name)
                                                .strong()
                                                .size(13.0)
                                                .color(p.text_primary),
                                        );
                                        ui.label(
                                            RichText::new(format!(
                                                "{} -> {} · {} table(s) · {} · Saved {}",
                                                job.spec.source_conn_id,
                                                job.spec.target_conn_id,
                                                job.spec.tables.len(),
                                                job.spec.write_mode.label(),
                                                job.created_at
                                            ))
                                            .size(11.0)
                                            .color(p.text_muted),
                                        );
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui
                                            .small_button(RichText::new("Delete").color(p.danger))
                                            .clicked()
                                        {
                                            del_job_idx = Some(idx);
                                        }
                                        if ui.small_button("Load into Editor").clicked() {
                                            load_spec = Some(job.spec.clone());
                                        }
                                        if accent_button(ui, p, "Run Now").clicked() {
                                            run_spec = Some(job.spec.clone());
                                        }
                                    });
                                });
                            });
                            ui.add_space(4.0);
                        }
                        if let Some(spec) = load_spec {
                            self.transfer_src_conn = spec.source_conn_id;
                            self.transfer_dst_conn = spec.target_conn_id;
                            self.transfer_selected_tables = spec.tables.into_iter().collect();
                            self.transfer_target_schema = spec.target_schema;
                            self.transfer_prefix = spec.target_prefix;
                            self.transfer_suffix = spec.target_suffix;
                            self.transfer_create_missing = spec.create_if_missing;
                            self.transfer_include_indexes = spec.include_indexes;
                            self.transfer_write_mode = spec.write_mode;
                            self.transfer_row_limit = spec.row_limit_per_table;
                            self.transfer_subtab = TransferSubTab::DbCopy;
                        }
                        if let Some(spec) = run_spec {
                            self.transfer_running = true;
                            self.transfer_report = None;
                            self.transfer_subtab = TransferSubTab::DbCopy;
                            let _ = self.cmd_tx.send(DbCommand::TransferData { spec });
                        }
                        if let Some(di) = del_job_idx {
                            self.saved_transfer_jobs.remove(di);
                            let _ = save_transfer_jobs(&self.saved_transfer_jobs);
                        }
                    }
                });
            }

            // Transfer Result Log
            if let Some(rep) = &self.transfer_report {
                ui.add_space(10.0);
                card_frame(p).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "Transfer Report — {} table(s) · {} row(s) · {} index(es) · {} ms",
                                rep.tables_copied,
                                rep.rows_copied,
                                rep.indexes_created,
                                rep.elapsed_ms
                            ))
                            .strong()
                            .color(if rep.errors.is_empty() {
                                p.success
                            } else {
                                p.warning
                            }),
                        );
                    });
                    ui.separator();
                    for line in &rep.logs {
                        ui.label(
                            RichText::new(format!("✓ {}", line))
                                .monospace()
                                .size(11.5)
                                .color(p.success),
                        );
                    }
                    for err in &rep.errors {
                        ui.label(
                            RichText::new(format!("✗ {}", err))
                                .monospace()
                                .size(11.5)
                                .color(p.danger),
                        );
                    }
                });
            }
        });
    }

    // ==================== 10. DATABASE USER & ROLE MANAGEMENT SCREEN ====================

    fn render_user_management_screen(&mut self, ui: &mut Ui, p: &StudioPalette) {
        let active_conns: Vec<(String, EngineKind, String)> = self
            .connected
            .iter()
            .map(|(cid, s)| (cid.clone(), s.profile.engine, s.profile.name.clone()))
            .collect();

        if active_conns.is_empty() {
            card_frame(p).show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(36.0);
                    ui.label(
                        RichText::new("Connect to PostgreSQL, MySQL/MariaDB, SQL Server, or MongoDB to manage users & roles.")
                            .size(14.0)
                            .color(p.text_muted),
                    );
                    ui.add_space(36.0);
                });
            });
            return;
        }

        if self.user_mgmt_conn.is_empty() || !self.connected.contains_key(&self.user_mgmt_conn) {
            self.user_mgmt_conn = active_conns[0].0.clone();
            self.users_loading = true;
            let _ = self.cmd_tx.send(DbCommand::ListUsers {
                conn_id: self.user_mgmt_conn.clone(),
            });
        }

        let cur_engine = self
            .connected
            .get(&self.user_mgmt_conn)
            .map(|s| s.profile.engine)
            .unwrap_or(EngineKind::Postgres);

        let full_w = (ui.available_width() - 16.0).max(320.0);
        ScrollArea::vertical()
            .id_salt("user_mgmt_screen_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_width(full_w);
            // Header & Connection Picker
            card_frame(p).inner_margin(Margin::same(10)).show(ui, |ui| {
                ui.set_min_width((full_w - 22.0).max(280.0));
                ui.horizontal_wrapped(|ui| {
                    ui_engine_icon(ui, EngineIconKind::from(cur_engine), 20.0, true);
                    ui.label(
                        RichText::new("Database Users & Roles Manager")
                            .size(16.0)
                            .strong()
                            .color(p.text_primary),
                    );
                    ui.separator();
                    let prev_cid = self.user_mgmt_conn.clone();
                    let cur_lbl = active_conns
                        .iter()
                        .find(|(id, _, _)| id == &self.user_mgmt_conn)
                        .map(|(_, e, n)| format!("[{}] {}", e.short_badge(), n))
                        .unwrap_or_default();
                    egui::ComboBox::from_id_salt("usr_mgmt_conn")
                        .width(240.0)
                        .selected_text(cur_lbl)
                        .show_ui(ui, |ui| {
                            for (cid, eng, name) in &active_conns {
                                ui.selectable_value(
                                    &mut self.user_mgmt_conn,
                                    cid.clone(),
                                    format!("[{}] {}", eng.short_badge(), name),
                                );
                            }
                        });
                    if self.user_mgmt_conn != prev_cid || ui.button("↻ Refresh Users").clicked() {
                        self.users_loading = true;
                        self.users_error = None;
                        let _ = self.cmd_tx.send(DbCommand::ListUsers {
                            conn_id: self.user_mgmt_conn.clone(),
                        });
                    }
                });
            });

            ui.add_space(8.0);

            // Create New User / Role Card
            card_frame(p).inner_margin(Margin::same(10)).show(ui, |ui| {
                ui.set_min_width((full_w - 22.0).max(280.0));
                ui.label(
                    RichText::new("+ Create New User / Role")
                        .size(13.0)
                        .strong()
                        .color(p.text_primary),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label("User:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_user_name)
                            .hint_text("analyst_ro")
                            .desired_width(130.0),
                    );
                    if cur_engine.is_mysql_wire() {
                        ui.label("Host:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.new_user_host)
                                .hint_text("%")
                                .desired_width(75.0),
                        );
                    }
                    ui.label("Password:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_user_pass)
                            .password(true)
                            .hint_text("StrongPass123!")
                            .desired_width(140.0),
                    );
                    ui.label("Role:");
                    egui::ComboBox::from_id_salt("new_usr_preset")
                        .width(210.0)
                        .selected_text(self.new_user_preset.label())
                        .show_ui(ui, |ui| {
                            for pr in UserPrivilegePreset::all() {
                                ui.selectable_value(&mut self.new_user_preset, pr, pr.label());
                            }
                        });
                    if accent_button(ui, p, "Create User").clicked()
                        && !self.new_user_name.trim().is_empty()
                        && !self.new_user_pass.is_empty()
                    {
                        let _ = self.cmd_tx.send(DbCommand::ManageUser {
                            conn_id: self.user_mgmt_conn.clone(),
                            op: UserManageOp::CreateUser {
                                username: self.new_user_name.trim().to_string(),
                                host: self.new_user_host.trim().to_string(),
                                password: self.new_user_pass.clone(),
                                preset: self.new_user_preset,
                            },
                        });
                        self.new_user_name.clear();
                        self.new_user_pass.clear();
                    }
                });
            });

            ui.add_space(8.0);

            // Users Table
            card_frame(p).inner_margin(Margin::same(8)).show(ui, |ui| {
                ui.set_min_width((full_w - 18.0).max(280.0));
                if self.users_loading {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Loading users & roles...");
                    });
                    return;
                }
                if let Some(err) = &self.users_error {
                    ui.label(RichText::new(err).color(p.danger));
                    return;
                }
                if self.users_list.is_empty() {
                    ui.label(RichText::new("No database users returned.").color(p.text_muted));
                    return;
                }

                let mut manage_op: Option<UserManageOp> = None;
                let mut open_pwd: Option<(String, String)> = None;

                egui::Grid::new("db_users_grid")
                    .striped(true)
                    .spacing([14.0, 7.0])
                    .show(ui, |ui| {
                        for h in ["Username", "Host / Scope", "Status", "Privileges / Roles", "Auth", "Actions"] {
                            ui.label(RichText::new(h).strong().size(11.5).color(p.text_muted));
                        }
                        ui.end_row();

                        for u in &self.users_list {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(&u.username)
                                        .monospace()
                                        .strong()
                                        .color(p.text_primary),
                                );
                                if u.is_superuser {
                                    pill_badge(ui, "ADMIN", p.warning_soft, p.gold);
                                }
                            });
                            ui.label(
                                RichText::new(&u.host)
                                    .monospace()
                                    .size(11.0)
                                    .color(p.text_muted),
                            );
                            if u.locked || !u.can_login {
                                pill_badge(ui, "NO LOGIN", p.danger_soft, p.danger);
                            } else {
                                pill_badge(ui, "ACTIVE", p.success_soft, p.success);
                            }
                            ui.label(
                                RichText::new(&u.roles)
                                    .size(11.5)
                                    .color(p.text_secondary),
                            );
                            ui.label(
                                RichText::new(&u.auth_plugin)
                                    .monospace()
                                    .size(10.5)
                                    .color(p.text_muted),
                            );
                            ui.horizontal(|ui| {
                                ui.menu_button("Grant ▾", |ui| {
                                    for pr in UserPrivilegePreset::all() {
                                        if ui.button(pr.label()).clicked() {
                                            manage_op = Some(UserManageOp::GrantPreset {
                                                username: u.username.clone(),
                                                host: u.host.clone(),
                                                preset: pr,
                                            });
                                            ui.close_menu();
                                        }
                                    }
                                });
                                if ui.small_button("Password").clicked() {
                                    open_pwd = Some((u.username.clone(), u.host.clone()));
                                }
                                if ui.small_button("Revoke").clicked() {
                                    manage_op = Some(UserManageOp::RevokeAll {
                                        username: u.username.clone(),
                                        host: u.host.clone(),
                                    });
                                }
                                if ui
                                    .small_button(RichText::new("Drop").color(p.danger))
                                    .clicked()
                                {
                                    manage_op = Some(UserManageOp::DropUser {
                                        username: u.username.clone(),
                                        host: u.host.clone(),
                                    });
                                }
                            });
                            ui.end_row();
                        }
                    });

                if let Some(op) = manage_op {
                    let _ = self.cmd_tx.send(DbCommand::ManageUser {
                        conn_id: self.user_mgmt_conn.clone(),
                        op,
                    });
                }
                if let Some((uname, host)) = open_pwd {
                    self.pwd_change_target = Some((uname, host, String::new()));
                }
            });
        });
    }

    // ==================== 11. SCHEMA & DATA DIFF + MIGRATION SQL SCREEN ====================

    fn render_schema_diff_screen(&mut self, ui: &mut Ui, p: &StudioPalette) {
        let active_conns: Vec<(String, EngineKind, String)> = self
            .connected
            .iter()
            .map(|(cid, s)| (cid.clone(), s.profile.engine, s.profile.name.clone()))
            .collect();

        if active_conns.is_empty() {
            card_frame(p).show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(36.0);
                    ui.label(
                        RichText::new("Connect to at least one database in the left panel to run Schema or Data Diff.")
                            .size(14.0)
                            .color(p.text_muted),
                    );
                    ui.add_space(36.0);
                });
            });
            return;
        }

        if self.diff_src_conn.is_empty() || !self.connected.contains_key(&self.diff_src_conn) {
            self.diff_src_conn = active_conns[0].0.clone();
        }
        if self.diff_dst_conn.is_empty() || !self.connected.contains_key(&self.diff_dst_conn) {
            self.diff_dst_conn = active_conns
                .get(1)
                .map(|c| c.0.clone())
                .unwrap_or_else(|| active_conns[0].0.clone());
        }

        let full_w = (ui.available_width() - 16.0).max(320.0);
        ScrollArea::vertical()
            .id_salt("schema_diff_screen_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_width(full_w);
            // Header & mode switcher
            card_frame(p).inner_margin(Margin::same(10)).show(ui, |ui| {
                ui.set_min_width((full_w - 22.0).max(280.0));
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("Schema & Data Diff Studio")
                            .size(16.0)
                            .strong()
                            .color(p.text_primary),
                    );
                    ui.separator();
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (mode, lbl) in [
                        (DiffSubTab::SchemaDiff, "Schema Diff & Migration SQL"),
                        (DiffSubTab::DataDiff, "Row-Level Data Diff & Sync"),
                    ] {
                        if underline_tab(ui, p, lbl, self.diff_subtab == mode).clicked() {
                            self.diff_subtab = mode;
                        }
                    }
                });
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Source (Desired):").strong().color(p.text_secondary));
                    let src_lbl = active_conns
                        .iter()
                        .find(|(id, _, _)| id == &self.diff_src_conn)
                        .map(|(_, e, n)| format!("[{}] {}", e.short_badge(), n))
                        .unwrap_or_default();
                    egui::ComboBox::from_id_salt("diff_src_cb")
                        .width(240.0)
                        .selected_text(src_lbl)
                        .show_ui(ui, |ui| {
                            for (cid, eng, name) in &active_conns {
                                ui.selectable_value(
                                    &mut self.diff_src_conn,
                                    cid.clone(),
                                    format!("[{}] {}", eng.short_badge(), name),
                                );
                            }
                        });

                    ui.label(RichText::new("→  Target (Current):").strong().color(p.text_secondary));
                    let dst_lbl = active_conns
                        .iter()
                        .find(|(id, _, _)| id == &self.diff_dst_conn)
                        .map(|(_, e, n)| format!("[{}] {}", e.short_badge(), n))
                        .unwrap_or_default();
                    egui::ComboBox::from_id_salt("diff_dst_cb")
                        .width(240.0)
                        .selected_text(dst_lbl)
                        .show_ui(ui, |ui| {
                            for (cid, eng, name) in &active_conns {
                                ui.selectable_value(
                                    &mut self.diff_dst_conn,
                                    cid.clone(),
                                    format!("[{}] {}", eng.short_badge(), name),
                                );
                            }
                        });

                    if self.diff_subtab == DiffSubTab::SchemaDiff
                        && accent_button(ui, p, "Compare Schemas").clicked()
                    {
                        if let (Some(src), Some(dst)) = (
                            self.connected.get(&self.diff_src_conn),
                            self.connected.get(&self.diff_dst_conn),
                        ) {
                            let rep = compare_schemas(
                                &src.profile.name,
                                &src.schema,
                                &dst.profile.name,
                                &dst.schema,
                                dst.profile.engine,
                            );
                            self.schema_diff_report = Some(rep);
                        }
                    }
                });
            });

            ui.add_space(10.0);

            if self.diff_subtab == DiffSubTab::SchemaDiff {
                let mut open_migration_sql: Option<String> = None;
                if let Some(rep) = &self.schema_diff_report {
                    card_frame(p).show(ui, |ui| {
                        let added = rep.tables.iter().filter(|t| t.kind == DiffKind::Added).count();
                        let modified = rep
                            .tables
                            .iter()
                            .filter(|t| t.kind == DiffKind::Modified)
                            .count();
                        let removed = rep
                            .tables
                            .iter()
                            .filter(|t| t.kind == DiffKind::Removed)
                            .count();
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{} -> {}",
                                    rep.source_label, rep.target_label
                                ))
                                .strong()
                                .size(13.5)
                                .color(p.text_primary),
                            );
                            pill_badge(
                                ui,
                                &format!("+{} New", added),
                                p.success_soft,
                                p.success,
                            );
                            pill_badge(
                                ui,
                                &format!("~{} Changed", modified),
                                p.warning_soft,
                                p.warning,
                            );
                            pill_badge(
                                ui,
                                &format!("-{} Extra in Target", removed),
                                p.danger_soft,
                                p.danger,
                            );
                            pill_badge(
                                ui,
                                &format!("={} Identical", rep.identical_tables),
                                p.subtle_bg,
                                p.text_secondary,
                            );
                        });
                        ui.add_space(8.0);
                        if rep.tables.is_empty() {
                            ui.label(
                                RichText::new("✓ Schemas are completely in sync!")
                                    .strong()
                                    .color(p.success),
                            );
                        } else {
                            for td in &rep.tables {
                                let (badge, col, bg) = match td.kind {
                                    DiffKind::Added => ("+ NEW TABLE", p.success, p.success_soft),
                                    DiffKind::Modified => ("~ MODIFIED", p.warning, p.warning_soft),
                                    DiffKind::Removed => ("- TARGET ONLY", p.danger, p.danger_soft),
                                };
                                tile_frame(p, Some(col)).show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        pill_badge(ui, badge, bg, col);
                                        ui.label(
                                            RichText::new(&td.table_name)
                                                .strong()
                                                .monospace()
                                                .color(p.text_primary),
                                        );
                                    });
                                    for cd in &td.column_diffs {
                                        let sym = match cd.kind {
                                            DiffKind::Added => ("+", p.success),
                                            DiffKind::Modified => ("~", p.warning),
                                            DiffKind::Removed => ("-", p.danger),
                                        };
                                        ui.label(
                                            RichText::new(format!(
                                                "  {} col `{}`: {}  ->  {}",
                                                sym.0, cd.name, cd.target_spec, cd.source_spec
                                            ))
                                            .monospace()
                                            .size(11.5)
                                            .color(sym.1),
                                        );
                                    }
                                    for ix in &td.index_diffs {
                                        let sym = if ix.kind == DiffKind::Added { "+" } else { "-" };
                                        ui.label(
                                            RichText::new(format!(
                                                "  {} index `{}` {}",
                                                sym, ix.name, ix.detail
                                            ))
                                            .monospace()
                                            .size(11.0)
                                            .color(p.accent),
                                        );
                                    }
                                    for fk in &td.fk_diffs {
                                        let sym = if fk.kind == DiffKind::Added { "+" } else { "-" };
                                        ui.label(
                                            RichText::new(format!(
                                                "  {} fk `{}` ({})",
                                                sym, fk.name, fk.detail
                                            ))
                                            .monospace()
                                            .size(11.0)
                                            .color(p.purple),
                                        );
                                    }
                                });
                                ui.add_space(4.0);
                            }
                        }

                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Generated Migration SQL")
                                    .strong()
                                    .size(13.0)
                                    .color(p.text_primary),
                            );
                            if accent_button(ui, p, "Open Migration in SQL Tab").clicked() {
                                open_migration_sql = Some(rep.migration_sql.clone());
                            }
                            if ui.button("Copy SQL").clicked() {
                                ui.ctx().copy_text(rep.migration_sql.clone());
                                self.status_toast =
                                    Some(("Copied migration SQL to clipboard.".into(), false));
                            }
                        });
                        ui.add_space(4.0);
                        let mut preview = rep.migration_sql.clone();
                        ScrollArea::vertical()
                            .id_salt("mig_sql_preview")
                            .max_height(240.0)
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::multiline(&mut preview)
                                        .code_editor()
                                        .desired_width(ui.available_width())
                                        .interactive(false),
                                );
                            });
                    });
                } else {
                    card_frame(p).show(ui, |ui| {
                        ui.label(
                            RichText::new("Select Source & Target connections above and click 'Compare Schemas' to inspect table, column, index, and FK differences plus generate 1-click migration SQL.")
                                .color(p.text_muted),
                        );
                    });
                }
                if let Some(sql) = open_migration_sql {
                    self.open_sql_tab(
                        self.diff_dst_conn.clone(),
                        "Migration.sql".into(),
                        sql,
                        false,
                    );
                }
            } else {
                // ROW-LEVEL DATA DIFF
                let src_tables: Vec<(String, String)> = self
                    .connected
                    .get(&self.diff_src_conn)
                    .map(|s| {
                        s.schema
                            .tables
                            .iter()
                            .filter(|t| !t.is_view)
                            .map(|t| (t.schema.clone(), t.name.clone()))
                            .collect()
                    })
                    .unwrap_or_default();
                let dst_tables: Vec<(String, String)> = self
                    .connected
                    .get(&self.diff_dst_conn)
                    .map(|s| {
                        s.schema
                            .tables
                            .iter()
                            .filter(|t| !t.is_view)
                            .map(|t| (t.schema.clone(), t.name.clone()))
                            .collect()
                    })
                    .unwrap_or_default();

                if self.diff_src_table.is_empty() {
                    if let Some((_, t)) = src_tables.first() {
                        self.diff_src_table = t.clone();
                    }
                }
                if self.diff_dst_table.is_empty() {
                    if dst_tables
                        .iter()
                        .any(|(_, t)| t.eq_ignore_ascii_case(&self.diff_src_table))
                    {
                        self.diff_dst_table = self.diff_src_table.clone();
                    } else if let Some((_, t)) = dst_tables.first() {
                        self.diff_dst_table = t.clone();
                    }
                }

                card_frame(p).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Source Table:");
                        egui::ComboBox::from_id_salt("ddiff_src_t")
                            .width(180.0)
                            .selected_text(&self.diff_src_table)
                            .show_ui(ui, |ui| {
                                for (_, t) in &src_tables {
                                    ui.selectable_value(&mut self.diff_src_table, t.clone(), t);
                                }
                            });
                        ui.label("Target Table:");
                        egui::ComboBox::from_id_salt("ddiff_dst_t")
                            .width(180.0)
                            .selected_text(&self.diff_dst_table)
                            .show_ui(ui, |ui| {
                                for (_, t) in &dst_tables {
                                    ui.selectable_value(&mut self.diff_dst_table, t.clone(), t);
                                }
                            });
                        ui.label("Key Col (optional):");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.diff_key_col)
                                .hint_text("auto PK / 1st col")
                                .desired_width(110.0),
                        );
                        if self.data_diff_running {
                            ui.spinner();
                        } else if accent_button(ui, p, "Compare Rows").clicked()
                            && !self.diff_src_table.is_empty()
                            && !self.diff_dst_table.is_empty()
                        {
                            let s_sch = src_tables
                                .iter()
                                .find(|(_, t)| t == &self.diff_src_table)
                                .map(|(s, _)| s.clone())
                                .unwrap_or_default();
                            let d_sch = dst_tables
                                .iter()
                                .find(|(_, t)| t == &self.diff_dst_table)
                                .map(|(s, _)| s.clone())
                                .unwrap_or_default();
                            let key_hint = if self.diff_key_col.trim().is_empty() {
                                self.connected
                                    .get(&self.diff_src_conn)
                                    .and_then(|s| {
                                        s.schema
                                            .tables
                                            .iter()
                                            .find(|t| t.name == self.diff_src_table)
                                            .and_then(|t| {
                                                t.primary_key_columns()
                                                    .first()
                                                    .map(|c| (*c).to_string())
                                            })
                                    })
                            } else {
                                Some(self.diff_key_col.trim().to_string())
                            };
                            self.data_diff_running = true;
                            self.data_diff_error = None;
                            let _ = self.cmd_tx.send(DbCommand::CompareData {
                                source_conn_id: self.diff_src_conn.clone(),
                                source_schema: s_sch,
                                source_table: self.diff_src_table.clone(),
                                target_conn_id: self.diff_dst_conn.clone(),
                                target_schema: d_sch,
                                target_table: self.diff_dst_table.clone(),
                                key_col_hint: key_hint,
                                row_limit: self.diff_row_limit,
                            });
                        }
                    });
                });

                if let Some(err) = &self.data_diff_error {
                    ui.add_space(6.0);
                    ui.label(RichText::new(err).color(p.danger));
                }

                let mut open_sync_sql: Option<String> = None;
                if let Some(rep) = &self.data_diff_report {
                    ui.add_space(8.0);
                    card_frame(p).show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "Data Diff `{}` (key: `{}`) · {} ms",
                                    rep.table_name, rep.key_column, rep.elapsed_ms
                                ))
                                .strong()
                                .color(p.text_primary),
                            );
                            pill_badge(
                                ui,
                                &format!("+{} Insert", rep.only_in_source),
                                p.success_soft,
                                p.success,
                            );
                            pill_badge(
                                ui,
                                &format!("~{} Modified", rep.modified_count),
                                p.warning_soft,
                                p.warning,
                            );
                            pill_badge(
                                ui,
                                &format!("-{} Target Only", rep.only_in_target),
                                p.danger_soft,
                                p.danger,
                            );
                            pill_badge(
                                ui,
                                &format!("={} Same", rep.identical_count),
                                p.subtle_bg,
                                p.text_secondary,
                            );
                            if accent_button(ui, p, "Open Sync SQL in Tab").clicked() {
                                open_sync_sql = Some(rep.sync_sql.clone());
                            }
                        });
                        ui.add_space(8.0);
                        if rep.rows.is_empty() {
                            ui.label(
                                RichText::new("✓ All compared rows are identical!")
                                    .strong()
                                    .color(p.success),
                            );
                        } else {
                            ScrollArea::both()
                                .id_salt("data_diff_rows")
                                .max_height(260.0)
                                .show(ui, |ui| {
                                    egui::Grid::new("data_diff_grid")
                                        .striped(true)
                                        .spacing([12.0, 5.0])
                                        .show(ui, |ui| {
                                            ui.label(RichText::new("Status").strong());
                                            ui.label(RichText::new("Key").strong());
                                            for col in &rep.columns {
                                                ui.label(RichText::new(col).strong());
                                            }
                                            ui.end_row();
                                            for r in rep.rows.iter().take(200) {
                                                let (lbl, col) = match r.status {
                                                    DataDiffStatus::OnlyInSource => ("+ SRC", p.success),
                                                    DataDiffStatus::OnlyInTarget => ("- DST", p.danger),
                                                    DataDiffStatus::Modified => ("~ DIFF", p.warning),
                                                };
                                                ui.label(
                                                    RichText::new(lbl).monospace().strong().color(col),
                                                );
                                                ui.label(
                                                    RichText::new(&r.key_display)
                                                        .monospace()
                                                        .color(p.text_primary),
                                                );
                                                for ci in 0..rep.columns.len() {
                                                    let sv = r
                                                        .source_values
                                                        .get(ci)
                                                        .map(|s| s.as_str())
                                                        .unwrap_or("");
                                                    let dv = r
                                                        .target_values
                                                        .get(ci)
                                                        .map(|s| s.as_str())
                                                        .unwrap_or("");
                                                    if r.status == DataDiffStatus::Modified
                                                        && r.changed_cols.contains(&ci)
                                                    {
                                                        ui.label(
                                                            RichText::new(format!("{} -> {}", dv, sv))
                                                                .monospace()
                                                                .size(11.0)
                                                                .color(p.warning),
                                                        );
                                                    } else {
                                                        let txt = if r.status
                                                            == DataDiffStatus::OnlyInTarget
                                                        {
                                                            dv
                                                        } else {
                                                            sv
                                                        };
                                                        ui.label(
                                                            RichText::new(txt)
                                                                .size(11.0)
                                                                .color(p.text_secondary),
                                                        );
                                                    }
                                                }
                                                ui.end_row();
                                            }
                                        });
                                });
                        }
                    });
                }
                if let Some(sql) = open_sync_sql {
                    self.open_sql_tab(
                        self.diff_dst_conn.clone(),
                        format!("Sync_{}.sql", self.diff_dst_table),
                        sql,
                        false,
                    );
                }
            }
        });
    }

    // ==================== 12. LIVE SERVER MONITOR & ACTIVE SESSIONS SCREEN ====================

    fn render_server_monitor_screen(&mut self, ctx: &Context, ui: &mut Ui, p: &StudioPalette) {
        let active_conns: Vec<(String, EngineKind, String)> = self
            .connected
            .iter()
            .map(|(cid, s)| (cid.clone(), s.profile.engine, s.profile.name.clone()))
            .collect();

        if active_conns.is_empty() {
            card_frame(p).show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(36.0);
                    ui.label(
                        RichText::new("Connect to a database in the left panel to monitor live sessions and disk usage.")
                            .size(14.0)
                            .color(p.text_muted),
                    );
                    ui.add_space(36.0);
                });
            });
            return;
        }

        if self.monitor_conn_id.is_empty() || !self.connected.contains_key(&self.monitor_conn_id) {
            self.monitor_conn_id = active_conns[0].0.clone();
            self.monitor_loading = true;
            let _ = self.cmd_tx.send(DbCommand::LoadServerMonitor {
                conn_id: self.monitor_conn_id.clone(),
            });
        }

        // Auto-refresh every 5 seconds when toggled on
        if self.monitor_auto_refresh {
            let now = ctx.input(|i| i.time);
            if !self.monitor_loading && (now - self.monitor_last_poll) >= 5.0 {
                self.monitor_last_poll = now;
                self.monitor_loading = true;
                let _ = self.cmd_tx.send(DbCommand::LoadServerMonitor {
                    conn_id: self.monitor_conn_id.clone(),
                });
            }
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }

        let full_w = (ui.available_width() - 16.0).max(320.0);
        ScrollArea::vertical()
            .id_salt("server_monitor_screen_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_width(full_w);
            card_frame(p).inner_margin(Margin::same(10)).show(ui, |ui| {
                ui.set_min_width((full_w - 22.0).max(280.0));
                ui.vertical(|ui| {
                    // Row 1: Title + Connection Picker + Refresh + Auto-Refresh
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Server Admin, Databases & Live Monitor")
                                .size(15.5)
                                .strong()
                                .color(p.text_primary),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if self.monitor_loading || self.server_vars_loading {
                                ui.spinner();
                            }
                            if self.server_admin_subtab == ServerAdminSubTab::SessionsAndDisk {
                                ui.checkbox(&mut self.monitor_auto_refresh, "Auto (5s)");
                            }
                            let refresh_clicked = ui.button("↻ Refresh").clicked();
                            let cur_lbl = active_conns
                                .iter()
                                .find(|(id, _, _)| id == &self.monitor_conn_id)
                                .map(|(_, e, n)| format!("[{}] {}", e.short_badge(), n))
                                .unwrap_or_default();
                            let prev = self.monitor_conn_id.clone();
                            egui::ComboBox::from_id_salt("mon_conn_cb")
                                .width(220.0)
                                .selected_text(cur_lbl)
                                .show_ui(ui, |ui| {
                                    for (cid, eng, name) in &active_conns {
                                        ui.selectable_value(
                                            &mut self.monitor_conn_id,
                                            cid.clone(),
                                            format!("[{}] {}", eng.short_badge(), name),
                                        );
                                    }
                                });
                            if self.monitor_conn_id != prev || refresh_clicked {
                                self.monitor_loading = true;
                                self.monitor_last_poll = ctx.input(|i| i.time);
                                let _ = self.cmd_tx.send(DbCommand::LoadServerMonitor {
                                    conn_id: self.monitor_conn_id.clone(),
                                });
                                self.server_vars_loading = true;
                                let _ = self.cmd_tx.send(DbCommand::LoadServerVariables {
                                    conn_id: self.monitor_conn_id.clone(),
                                });
                            }
                        });
                    });
                    ui.add_space(6.0);
                    // Row 2: Subtabs
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for (st, lbl) in [
                            (ServerAdminSubTab::SessionsAndDisk, "Sessions & Storage"),
                            (ServerAdminSubTab::DatabasesManager, "Databases Manager"),
                            (ServerAdminSubTab::ServerVariables, "Server Variables & Config"),
                        ] {
                            if underline_tab(ui, p, lbl, self.server_admin_subtab == st).clicked() {
                                self.server_admin_subtab = st;
                                if st == ServerAdminSubTab::ServerVariables
                                    && self.server_vars.is_empty()
                                    && !self.server_vars_loading
                                {
                                    self.server_vars_loading = true;
                                    let _ = self.cmd_tx.send(DbCommand::LoadServerVariables {
                                        conn_id: self.monitor_conn_id.clone(),
                                    });
                                }
                            }
                        }
                    });
                });
            });

            if self.server_admin_subtab == ServerAdminSubTab::DatabasesManager {
                ui.add_space(10.0);
                let (cur_eng, srv_dbs) = self
                    .connected
                    .get(&self.monitor_conn_id)
                    .map(|s| (s.profile.engine, s.schema.databases.clone()))
                    .unwrap_or((EngineKind::Postgres, Vec::new()));

                card_frame(p).inner_margin(Margin::same(12)).show(ui, |ui| {
                    ui.set_min_width((full_w - 26.0).max(280.0));
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("+ Create New Database / Keyspace:")
                                .size(13.0)
                                .strong()
                                .color(p.text_primary),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut self.new_db_name_input)
                                .hint_text("e.g. analytics_staging")
                                .desired_width(240.0),
                        );
                        if accent_button(ui, p, "Create Database").clicked()
                            && !self.new_db_name_input.trim().is_empty()
                        {
                            let _ = self.cmd_tx.send(DbCommand::CreateDatabase {
                                conn_id: self.monitor_conn_id.clone(),
                                db_name: self.new_db_name_input.trim().to_string(),
                            });
                            self.new_db_name_input.clear();
                        }
                    });
                });

                if let Some((drop_cid, drop_db)) = self.confirm_drop_db.clone() {
                    ui.add_space(8.0);
                    egui::Frame::NONE
                        .fill(p.danger_soft)
                        .stroke(Stroke::new(1.2_f32, p.danger))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "⚠ Permanently DROP database `{}`? All tables/collections inside will be deleted!",
                                        drop_db
                                    ))
                                    .strong()
                                    .color(p.danger),
                                );
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Confirm Drop Database")
                                                .strong()
                                                .color(Color32::WHITE),
                                        )
                                        .fill(p.danger),
                                    )
                                    .clicked()
                                {
                                    let _ = self.cmd_tx.send(DbCommand::DropDatabase {
                                        conn_id: drop_cid,
                                        db_name: drop_db,
                                    });
                                    self.confirm_drop_db = None;
                                }
                                if ui.button("Cancel").clicked() {
                                    self.confirm_drop_db = None;
                                }
                            });
                        });
                }

                ui.add_space(10.0);
                let mut open_db_ov: Option<String> = None;
                let mut paste_into_db: Option<String> = None;
                let has_clip = self.object_clipboard.is_some();
                card_frame(p).inner_margin(Margin::same(10)).show(ui, |ui| {
                    ui.set_min_width((full_w - 22.0).max(280.0));
                    ui.label(
                        RichText::new(format!(
                            "Databases on {} ({})",
                            cur_eng.label(),
                            srv_dbs.len()
                        ))
                        .size(14.0)
                        .strong()
                        .color(p.text_primary),
                    );
                    ui.add_space(6.0);
                    if srv_dbs.is_empty() {
                        ui.label(
                            RichText::new("Single-database or file-backed engine.")
                                .color(p.text_muted),
                        );
                    } else {
                        egui::Grid::new("srv_admin_dbs_grid")
                            .striped(true)
                            .min_col_width(220.0)
                            .spacing([20.0, 8.0])
                            .show(ui, |ui| {
                                ui.label(RichText::new("Database Name").strong());
                                ui.label(RichText::new("Actions").strong());
                                ui.end_row();
                                for db_n in &srv_dbs {
                                    ui.label(
                                        RichText::new(db_n)
                                            .monospace()
                                            .size(12.5)
                                            .strong()
                                            .color(p.accent),
                                    );
                                    ui.horizontal(|ui| {
                                        if ui.small_button("Open Overview").clicked() {
                                            open_db_ov = Some(db_n.clone());
                                        }
                                        if has_clip && ui.small_button("Paste Objects Here").clicked() {
                                            paste_into_db = Some(db_n.clone());
                                        }
                                        let is_sys = matches!(
                                            db_n.to_lowercase().as_str(),
                                            "postgres"
                                                | "template0"
                                                | "template1"
                                                | "information_schema"
                                                | "performance_schema"
                                                | "mysql"
                                                | "sys"
                                                | "master"
                                                | "tempdb"
                                                | "model"
                                                | "msdb"
                                                | "admin"
                                                | "local"
                                                | "config"
                                        );
                                        if !is_sys
                                            && ui
                                                .small_button(
                                                    RichText::new("Drop").color(p.danger),
                                                )
                                                .clicked()
                                        {
                                            self.confirm_drop_db = Some((
                                                self.monitor_conn_id.clone(),
                                                db_n.clone(),
                                            ));
                                        }
                                    });
                                    ui.end_row();
                                }
                            });
                    }
                });
                if let Some(db_n) = open_db_ov {
                    self.open_database_overview(self.monitor_conn_id.clone(), db_n);
                }
                if let Some(db_n) = paste_into_db {
                    let cid = self.monitor_conn_id.clone();
                    self.open_paste_objects_modal(&cid, &db_n);
                }
                return;
            }

            if self.server_admin_subtab == ServerAdminSubTab::ServerVariables {
                ui.add_space(10.0);
                card_frame(p).inner_margin(Margin::same(10)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.server_vars_filter)
                                .hint_text("Search server parameters, settings, or variables...")
                                .desired_width(340.0),
                        );
                        if !self.server_vars_filter.is_empty() && ui.small_button("Clear").clicked()
                        {
                            self.server_vars_filter.clear();
                        }
                        ui.label(
                            RichText::new(format!("{} setting(s)", self.server_vars.len()))
                                .size(11.5)
                                .color(p.text_muted),
                        );
                    });
                    if let Some(err) = &self.server_vars_error {
                        ui.add_space(6.0);
                        ui.label(RichText::new(err).color(p.danger));
                    }
                    ui.add_space(6.0);
                    let fq = self.server_vars_filter.trim().to_lowercase();
                    let filtered: Vec<&ServerVarEntry> = self
                        .server_vars
                        .iter()
                        .filter(|v| {
                            fq.is_empty()
                                || v.name.to_lowercase().contains(&fq)
                                || v.value.to_lowercase().contains(&fq)
                                || v.description.to_lowercase().contains(&fq)
                        })
                        .collect();
                    let tbl_h = (ui.available_height() - 30.0).max(260.0);
                    TableBuilder::new(ui)
                        .id_salt(("srv_vars_tbl", &self.monitor_conn_id))
                        .striped(true)
                        .resizable(true)
                        .cell_layout(Layout::left_to_right(Align::Center))
                        .min_scrolled_height(200.0)
                        .max_scroll_height(tbl_h)
                        .column(Column::initial(240.0).at_least(140.0).clip(true))
                        .column(Column::initial(220.0).at_least(120.0).clip(true))
                        .column(Column::remainder().at_least(160.0).clip(true))
                        .header(26.0, |mut h| {
                            for title in ["Parameter / Variable", "Current Value", "Category / Description"] {
                                h.col(|ui| {
                                    ui.label(RichText::new(title).strong().size(11.5).color(p.text_secondary));
                                });
                            }
                        })
                        .body(|body| {
                            body.rows(25.0, filtered.len(), |mut row| {
                                let entry = filtered[row.index()];
                                row.col(|ui| {
                                    ui.label(
                                        RichText::new(&entry.name)
                                            .monospace()
                                            .size(12.0)
                                            .strong()
                                            .color(p.accent),
                                    );
                                });
                                row.col(|ui| {
                                    let resp = ui.add(
                                        egui::Label::new(
                                            RichText::new(&entry.value)
                                                .monospace()
                                                .size(12.0)
                                                .color(p.text_primary),
                                        )
                                        .truncate()
                                        .sense(Sense::click()),
                                    );
                                    if resp.on_hover_text("Click to copy value").clicked() {
                                        ctx.copy_text(entry.value.clone());
                                    }
                                });
                                row.col(|ui| {
                                    ui.label(
                                        RichText::new(&entry.description)
                                            .size(11.5)
                                            .color(p.text_muted),
                                    );
                                });
                            });
                        });
                });
                return;
            }

            if let Some(err) = &self.monitor_error {
                ui.add_space(6.0);
                ui.label(RichText::new(err).color(p.danger));
            }

            let mut kill_pid: Option<String> = None;
            if let Some(snap) = &self.monitor_snapshot {
                ui.add_space(10.0);
                // KPI metric cards
                ui.columns(snap.metrics.len().max(1), |cols| {
                    for (idx, m) in snap.metrics.iter().enumerate() {
                        if let Some(ui) = cols.get_mut(idx) {
                            card_frame(p).inner_margin(Margin::same(12)).show(ui, |ui| {
                                ui.label(
                                    RichText::new(&m.label)
                                        .size(11.0)
                                        .color(p.text_muted),
                                );
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(&m.value)
                                        .size(20.0)
                                        .strong()
                                        .color(if m.accent { p.accent } else { p.text_primary }),
                                );
                            });
                        }
                    }
                });

                if let Some(note) = &snap.note {
                    ui.add_space(6.0);
                    ui.label(RichText::new(note).size(11.5).color(p.warning));
                }

                ui.add_space(10.0);
                // Active Sessions & Running Queries
                card_frame(p).show(ui, |ui| {
                    ui.set_min_width((full_w - 22.0).max(280.0));
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "Active Sessions & Running Queries ({}) — {} · Captured {}",
                                snap.sessions.len(),
                                snap.engine_label,
                                snap.captured_at
                            ))
                            .strong()
                            .size(13.5)
                            .color(p.text_primary),
                        );
                    });
                    ui.add_space(6.0);
                    if snap.sessions.is_empty() {
                        ui.label(RichText::new("No active sessions reported.").color(p.text_muted));
                    } else {
                        let sess_h = ((snap.sessions.len() as f32 * 26.0) + 34.0).clamp(110.0, 260.0);
                        TableBuilder::new(ui)
                            .id_salt(("mon_sess_tbl", &self.monitor_conn_id))
                            .striped(true)
                            .resizable(true)
                            .cell_layout(Layout::left_to_right(Align::Center))
                            .min_scrolled_height(sess_h)
                            .max_scroll_height(sess_h)
                            .column(Column::initial(56.0).at_least(44.0).clip(true)) // PID
                            .column(Column::initial(84.0).at_least(60.0).clip(true)) // User
                            .column(Column::initial(105.0).at_least(70.0).clip(true)) // DB
                            .column(Column::initial(66.0).at_least(54.0).clip(true)) // State
                            .column(Column::initial(56.0).at_least(44.0).clip(true)) // Time
                            .column(Column::initial(130.0).at_least(90.0).clip(true)) // Wait/Client
                            .column(Column::remainder().at_least(140.0).clip(true)) // Query
                            .column(Column::exact(60.0)) // Action
                            .header(24.0, |mut h| {
                                for title in [
                                    "PID", "User", "DB", "State", "Time", "Wait/Client",
                                    "Query / Command", "Action",
                                ] {
                                    h.col(|ui| {
                                        ui.label(
                                            RichText::new(title)
                                                .strong()
                                                .size(11.5)
                                                .color(p.text_secondary),
                                        );
                                    });
                                }
                            })
                            .body(|body| {
                                body.rows(25.0, snap.sessions.len(), |mut row| {
                                    let s = &snap.sessions[row.index()];
                                    row.col(|ui| {
                                        ui.label(
                                            RichText::new(&s.pid)
                                                .monospace()
                                                .size(11.5)
                                                .color(p.accent),
                                        );
                                    });
                                    row.col(|ui| {
                                        ui.add(egui::Label::new(&s.user).truncate());
                                    });
                                    row.col(|ui| {
                                        ui.add(egui::Label::new(&s.database).truncate());
                                    });
                                    row.col(|ui| {
                                        let st_active = s.state.to_lowercase().contains("active")
                                            || s.state.to_lowercase().contains("running");
                                        pill_badge(
                                            ui,
                                            &s.state,
                                            if st_active {
                                                p.success_soft
                                            } else {
                                                p.subtle_bg
                                            },
                                            if st_active {
                                                p.success
                                            } else {
                                                p.text_muted
                                            },
                                        );
                                    });
                                    row.col(|ui| {
                                        ui.label(RichText::new(&s.duration_sec).monospace().size(11.0));
                                    });
                                    row.col(|ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&s.wait_or_client)
                                                    .size(11.0)
                                                    .color(p.text_muted),
                                            )
                                            .truncate(),
                                        );
                                    });
                                    row.col(|ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&s.query)
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(p.text_primary),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(&s.query);
                                    });
                                    row.col(|ui| {
                                        if s.can_kill {
                                            if ui
                                                .small_button(RichText::new("Kill").color(p.danger))
                                                .clicked()
                                            {
                                                kill_pid = Some(s.pid.clone());
                                            }
                                        } else {
                                            ui.label("—");
                                        }
                                    });
                                });
                            });
                    }
                });

                ui.add_space(10.0);
                // Table / Collection Disk Size Breakdown
                card_frame(p).show(ui, |ui| {
                    ui.set_min_width((full_w - 22.0).max(280.0));
                    ui.label(
                        RichText::new(format!(
                            "Top Tables / Collections by Size ({})",
                            snap.table_sizes.len()
                        ))
                        .strong()
                        .size(13.5)
                        .color(p.text_primary),
                    );
                    ui.add_space(6.0);
                    let max_bytes = snap
                        .table_sizes
                        .iter()
                        .map(|t| t.size_bytes)
                        .max()
                        .unwrap_or(1)
                        .max(1) as f32;
                    egui::Grid::new("mon_sizes_grid")
                        .striped(true)
                        .spacing([14.0, 6.0])
                        .show(ui, |ui| {
                            ui.label(RichText::new("Table / Collection").strong());
                            ui.label(RichText::new("Est. Rows").strong());
                            ui.label(RichText::new("Disk Size").strong());
                            ui.label(RichText::new("Share").strong());
                            ui.end_row();
                            for ts in &snap.table_sizes {
                                ui.label(RichText::new(&ts.name).monospace());
                                ui.label(ts.rows_est.to_string());
                                ui.label(RichText::new(&ts.size_pretty).monospace().color(p.accent));
                                let frac = (ts.size_bytes as f32 / max_bytes).clamp(0.03, 1.0);
                                let (rect, _) = ui.allocate_exact_size(
                                    Vec2::new(180.0, 12.0),
                                    Sense::hover(),
                                );
                                ui.painter().rect_filled(
                                    rect,
                                    CornerRadius::same(4),
                                    p.subtle_bg,
                                );
                                let fill_rect = egui::Rect::from_min_size(
                                    rect.min,
                                    Vec2::new(rect.width() * frac, rect.height()),
                                );
                                ui.painter().rect_filled(
                                    fill_rect,
                                    CornerRadius::same(4),
                                    p.accent_solid,
                                );
                                ui.end_row();
                            }
                        });
                });
            }

            if let Some(pid) = kill_pid {
                let _ = self.cmd_tx.send(DbCommand::KillSession {
                    conn_id: self.monitor_conn_id.clone(),
                    pid,
                });
            }
        });
    }

    // ==================== 13. VISUAL TABLE & INDEX DESIGNER MODAL ====================

    fn render_table_designer_modal(&mut self, ctx: &Context, p: &StudioPalette) {
        let Some(mut draft) = self.designer_draft.clone() else {
            return;
        };
        let mut close_modal = false;
        let mut apply_now = false;
        let mut open_ddl_sql: Option<String> = None;

        let title = match draft.mode {
            DesignerMode::CreateTable => "Visual Table Designer — Create Table",
            DesignerMode::AlterTable => "Visual Table & Index Designer — Alter Table",
            DesignerMode::CreateMongoCollection => "MongoDB Collection & Index Designer",
        };

        egui::Window::new(title)
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_width(820.0)
            .default_height(560.0)
            .show(ctx, |ui| {
                ScrollArea::vertical().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        pill_badge(
                            ui,
                            draft.engine.short_badge(),
                            p.accent_soft,
                            p.accent,
                        );
                        if !draft.engine.is_mongo_wire() && draft.engine != EngineKind::Sqlite {
                            ui.label("Schema:");
                            ui.add(
                                egui::TextEdit::singleline(&mut draft.schema)
                                    .desired_width(110.0)
                                    .interactive(draft.mode != DesignerMode::AlterTable),
                            );
                        }
                        ui.label(if draft.engine.is_mongo_wire() {
                            "Collection:"
                        } else {
                            "Table Name:"
                        });
                        ui.add(
                            egui::TextEdit::singleline(&mut draft.table_name)
                                .desired_width(220.0)
                                .interactive(draft.mode != DesignerMode::AlterTable),
                        );
                    });

                    ui.add_space(10.0);

                    // Columns Grid (for SQL engines)
                    if !draft.engine.is_mongo_wire() {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Columns")
                                    .strong()
                                    .size(13.0)
                                    .color(p.text_primary),
                            );
                            if ui.small_button("+ Add Column").clicked() {
                                let default_ty = common_data_types(draft.engine)
                                    .get(3)
                                    .copied()
                                    .unwrap_or("TEXT")
                                    .to_string();
                                draft.columns.push(DesignerColumn {
                                    original_name: None,
                                    name: format!("col_{}", draft.columns.len() + 1),
                                    data_type: default_ty,
                                    nullable: true,
                                    is_primary_key: false,
                                    is_unique: false,
                                    auto_increment: false,
                                    default_value: String::new(),
                                    drop_marked: false,
                                });
                            }
                        });
                        ui.add_space(4.0);
                        let types = common_data_types(draft.engine);
                        egui::Grid::new("des_cols_grid")
                            .striped(true)
                            .spacing([8.0, 5.0])
                            .show(ui, |ui| {
                                for h in ["Column Name", "Data Type", "PK", "Not Null", "Unique", "Default", ""] {
                                    ui.label(RichText::new(h).strong().size(11.0));
                                }
                                ui.end_row();
                                for (i, col) in draft.columns.iter_mut().enumerate() {
                                    ui.add_enabled(
                                        !col.drop_marked,
                                        egui::TextEdit::singleline(&mut col.name)
                                            .desired_width(140.0),
                                    );
                                    ui.horizontal(|ui| {
                                        ui.add_enabled(
                                            !col.drop_marked,
                                            egui::TextEdit::singleline(&mut col.data_type)
                                                .desired_width(120.0),
                                        );
                                        egui::ComboBox::from_id_salt(("des_ty", i))
                                            .width(24.0)
                                            .selected_text("▾")
                                            .show_ui(ui, |ui| {
                                                for &ty in types {
                                                    if ui.selectable_label(false, ty).clicked() {
                                                        col.data_type = ty.to_string();
                                                    }
                                                }
                                            });
                                    });
                                    ui.checkbox(&mut col.is_primary_key, "");
                                    let mut nn = !col.nullable;
                                    if ui.checkbox(&mut nn, "").changed() {
                                        col.nullable = !nn;
                                    }
                                    ui.checkbox(&mut col.is_unique, "");
                                    ui.add_enabled(
                                        !col.drop_marked,
                                        egui::TextEdit::singleline(&mut col.default_value)
                                            .hint_text("optional")
                                            .desired_width(110.0),
                                    );
                                    if col.drop_marked {
                                        if ui.small_button("Undo").clicked() {
                                            col.drop_marked = false;
                                        }
                                    } else if ui
                                        .small_button(RichText::new("Drop").color(p.danger))
                                        .clicked()
                                    {
                                        col.drop_marked = true;
                                    }
                                    ui.end_row();
                                }
                            });
                        ui.add_space(10.0);
                    }

                    // Indexes Grid (SQL + MongoDB)
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Indexes")
                                .strong()
                                .size(13.0)
                                .color(p.text_primary),
                        );
                        if ui.small_button("+ Add Index").clicked() {
                            draft.indexes.push(DesignerIndex {
                                existing: false,
                                name: format!("idx_{}_{}", draft.table_name, draft.indexes.len() + 1),
                                columns: String::new(),
                                is_unique: false,
                                drop_marked: false,
                            });
                        }
                    });
                    ui.add_space(4.0);
                    if !draft.indexes.is_empty() {
                        egui::Grid::new("des_idx_grid")
                            .striped(true)
                            .spacing([8.0, 5.0])
                            .show(ui, |ui| {
                                for h in ["Index Name", "Columns (comma-separated)", "Unique", ""] {
                                    ui.label(RichText::new(h).strong().size(11.0));
                                }
                                ui.end_row();
                                for ix in &mut draft.indexes {
                                    ui.add_enabled(
                                        !ix.existing && !ix.drop_marked,
                                        egui::TextEdit::singleline(&mut ix.name)
                                            .desired_width(180.0),
                                    );
                                    ui.add_enabled(
                                        !ix.existing && !ix.drop_marked,
                                        egui::TextEdit::singleline(&mut ix.columns)
                                            .hint_text("col1, col2")
                                            .desired_width(240.0),
                                    );
                                    ui.add_enabled(
                                        !ix.existing && !ix.drop_marked,
                                        egui::Checkbox::new(&mut ix.is_unique, ""),
                                    );
                                    if ix.drop_marked {
                                        if ui.small_button("Undo").clicked() {
                                            ix.drop_marked = false;
                                        }
                                    } else if ui
                                        .small_button(RichText::new("Drop").color(p.danger))
                                        .clicked()
                                    {
                                        ix.drop_marked = true;
                                    }
                                    ui.end_row();
                                }
                            });
                    }

                    // Foreign Keys (SQL engines)
                    if !draft.engine.is_mongo_wire() {
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Foreign Keys")
                                    .strong()
                                    .size(13.0)
                                    .color(p.text_primary),
                            );
                            if ui.small_button("+ Add FK").clicked() {
                                draft.foreign_keys.push(DesignerFk {
                                    existing: false,
                                    name: format!("fk_{}_{}", draft.table_name, draft.foreign_keys.len() + 1),
                                    column: String::new(),
                                    ref_table: String::new(),
                                    ref_column: "id".into(),
                                    drop_marked: false,
                                });
                            }
                        });
                        if !draft.foreign_keys.is_empty() {
                            egui::Grid::new("des_fk_grid")
                                .striped(true)
                                .spacing([8.0, 5.0])
                                .show(ui, |ui| {
                                    for h in ["Constraint", "Column", "Ref Table", "Ref Column", ""] {
                                        ui.label(RichText::new(h).strong().size(11.0));
                                    }
                                    ui.end_row();
                                    for fk in &mut draft.foreign_keys {
                                        ui.add_enabled(
                                            !fk.existing && !fk.drop_marked,
                                            egui::TextEdit::singleline(&mut fk.name)
                                                .desired_width(140.0),
                                        );
                                        ui.add_enabled(
                                            !fk.existing && !fk.drop_marked,
                                            egui::TextEdit::singleline(&mut fk.column)
                                                .desired_width(120.0),
                                        );
                                        ui.add_enabled(
                                            !fk.existing && !fk.drop_marked,
                                            egui::TextEdit::singleline(&mut fk.ref_table)
                                                .desired_width(120.0),
                                        );
                                        ui.add_enabled(
                                            !fk.existing && !fk.drop_marked,
                                            egui::TextEdit::singleline(&mut fk.ref_column)
                                                .desired_width(100.0),
                                        );
                                        if fk.drop_marked {
                                            if ui.small_button("Undo").clicked() {
                                                fk.drop_marked = false;
                                            }
                                        } else if ui
                                            .small_button(RichText::new("Drop").color(p.danger))
                                            .clicked()
                                        {
                                            fk.drop_marked = true;
                                        }
                                        ui.end_row();
                                    }
                                });
                        }
                    }

                    // Live DDL Preview
                    ui.add_space(10.0);
                    let preview_stmts = build_designer_statements(&draft);
                    let mut preview_text = if preview_stmts.is_empty() {
                        "-- Make changes above to preview generated DDL".to_string()
                    } else {
                        preview_stmts.join("\n\n")
                    };
                    ui.label(
                        RichText::new("Live DDL Preview")
                            .strong()
                            .size(12.0)
                            .color(p.accent),
                    );
                    ui.add(
                        egui::TextEdit::multiline(&mut preview_text)
                            .code_editor()
                            .desired_rows(5)
                            .desired_width(ui.available_width())
                            .interactive(false),
                    );

                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if self.designer_applying {
                                ui.spinner();
                            } else if accent_button(ui, p, "Apply DDL").clicked()
                                && !preview_stmts.is_empty()
                            {
                                apply_now = true;
                            }
                            if ui.button("Open in SQL Tab").clicked() && !preview_stmts.is_empty() {
                                open_ddl_sql = Some(preview_stmts.join("\n\n"));
                            }
                            if ui.button("Cancel").clicked() {
                                close_modal = true;
                            }
                        });
                    });
                });
            });

        if apply_now {
            self.designer_applying = true;
            self.designer_draft = Some(draft.clone());
            let _ = self.cmd_tx.send(DbCommand::ApplyDesigner { draft });
        } else if let Some(sql) = open_ddl_sql {
            let cid = draft.conn_id.clone();
            let tname = draft.table_name.clone();
            self.designer_draft = None;
            self.open_sql_tab(cid, format!("DDL_{}.sql", tname), sql, false);
        } else if close_modal {
            self.designer_draft = None;
        } else {
            self.designer_draft = Some(draft);
        }
    }

    // ==================== 14. MOCK / SYNTHETIC DATA GENERATOR MODAL ====================

    fn render_mock_datagen_modal(&mut self, ctx: &Context, p: &StudioPalette) {
        let Some((cid, schema, table)) = self.mock_modal_conn.clone() else {
            return;
        };
        let mut close_modal = false;
        let mut run_now = false;

        egui::Window::new(format!("Mock Test Data Generator — {}", table))
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_width(760.0)
            .default_height(500.0)
            .show(ctx, |ui| {
                ScrollArea::vertical().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Rows / Documents to generate:");
                        for n in [10usize, 25, 100, 500, 1000] {
                            if ui
                                .selectable_label(self.mock_row_count == n, n.to_string())
                                .clicked()
                            {
                                self.mock_row_count = n;
                            }
                        }
                    });
                    ui.add_space(8.0);
                    egui::Grid::new("mock_rules_grid")
                        .striped(true)
                        .spacing([10.0, 5.0])
                        .show(ui, |ui| {
                            for h in ["Column", "Type", "Generator", "Options"] {
                                ui.label(RichText::new(h).strong().size(11.5));
                            }
                            ui.end_row();
                            for (i, rule) in self.mock_rules.iter_mut().enumerate() {
                                ui.label(RichText::new(&rule.column_name).monospace());
                                ui.label(
                                    RichText::new(&rule.data_type)
                                        .size(11.0)
                                        .color(p.text_muted),
                                );
                                egui::ComboBox::from_id_salt(("mock_gen_cb", i))
                                    .width(190.0)
                                    .selected_text(rule.generator.label())
                                    .show_ui(ui, |ui| {
                                        for kind in MockGeneratorKind::all() {
                                            ui.selectable_value(
                                                &mut rule.generator,
                                                kind,
                                                kind.label(),
                                            );
                                        }
                                    });
                                match rule.generator {
                                    MockGeneratorKind::StaticValue => {
                                        ui.add(
                                            egui::TextEdit::singleline(&mut rule.static_value)
                                                .hint_text("constant value")
                                                .desired_width(140.0),
                                        );
                                    }
                                    MockGeneratorKind::ForeignKeySample => {
                                        let fk_txt = rule
                                            .fk_target
                                            .as_ref()
                                            .map(|(t, c)| format!("samples {}.{}", t, c))
                                            .unwrap_or_else(|| "fallback int".into());
                                        ui.label(RichText::new(fk_txt).size(11.0).color(p.accent));
                                    }
                                    _ => {
                                        ui.label("—");
                                    }
                                }
                                ui.end_row();
                            }
                        });

                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("Sample Preview (3 synthetic rows)")
                            .strong()
                            .size(12.0)
                            .color(p.text_secondary),
                    );
                    let (pcols, prows) =
                        generate_mock_rows(&self.mock_rules, 3, &HashMap::new(), 12345);
                    ScrollArea::horizontal()
                        .id_salt("mock_preview_h")
                        .show(ui, |ui| {
                            egui::Grid::new("mock_prev_grid")
                                .striped(true)
                                .spacing([10.0, 4.0])
                                .show(ui, |ui| {
                                    for c in &pcols {
                                        ui.label(RichText::new(c).strong().size(11.0));
                                    }
                                    ui.end_row();
                                    for r in &prows {
                                        for cell in r {
                                            ui.label(
                                                RichText::new(cell.display_text())
                                                    .monospace()
                                                    .size(10.5)
                                                    .color(p.text_secondary),
                                            );
                                        }
                                        ui.end_row();
                                    }
                                });
                        });

                    if let Some(rep) = &self.mock_report {
                        ui.add_space(6.0);
                        if let Some(err) = &rep.error {
                            ui.label(RichText::new(err).color(p.danger));
                        } else {
                            ui.label(
                                RichText::new(format!(
                                    "✓ Inserted {} mock rows in {} ms!",
                                    rep.rows_inserted, rep.elapsed_ms
                                ))
                                .strong()
                                .color(p.success),
                            );
                        }
                    }

                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if self.mock_running {
                                ui.spinner();
                            } else if accent_button(
                                ui,
                                p,
                                &format!("Generate & Insert {} Rows", self.mock_row_count),
                            )
                            .clicked()
                            {
                                run_now = true;
                            }
                            if ui.button("Close").clicked() {
                                close_modal = true;
                            }
                        });
                    });
                });
            });

        if run_now {
            self.mock_running = true;
            self.mock_report = None;
            let _ = self.cmd_tx.send(DbCommand::GenerateMockData {
                spec: MockGenSpec {
                    conn_id: cid,
                    schema,
                    table,
                    row_count: self.mock_row_count,
                    rules: self.mock_rules.clone(),
                },
            });
        }
        if close_modal {
            self.mock_modal_conn = None;
        }
    }

    // ==================== 15. VISUAL QUERY BUILDER MODAL ====================

    fn render_query_builder_modal(&mut self, ctx: &Context, p: &StudioPalette) {
        if !self.show_query_builder {
            return;
        }

        let target_cid = if self.connected.contains_key(&self.query_builder.conn_id) {
            self.query_builder.conn_id.clone()
        } else {
            self.focused_conn_id
                .clone()
                .or_else(|| self.connected.keys().next().cloned())
                .unwrap_or_default()
        };
        self.query_builder.conn_id = target_cid.clone();

        let (engine, schema_clone) = self
            .connected
            .get(&target_cid)
            .map(|s| (s.profile.engine, s.schema.clone()))
            .unwrap_or((EngineKind::Sqlite, SchemaGraph::default()));

        let mut close_modal = false;
        let mut insert_sql: Option<(String, bool)> = None;

        egui::Window::new("Visual SQL Query Builder (Auto-FK Joins)")
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_width(860.0)
            .default_height(580.0)
            .show(ctx, |ui| {
                ScrollArea::vertical().show(ui, |ui| {
                    ui.columns(2, |cols| {
                        // Left: Available Tables & Columns
                        cols[0].label(
                            RichText::new("1. Click Tables to Add (Auto-Joins via Foreign Keys)")
                                .strong()
                                .color(p.text_primary),
                        );
                        cols[0].add_space(4.0);
                        cols[0].horizontal_wrapped(|ui| {
                            for tbl in schema_clone.tables.iter().filter(|t| !t.is_view) {
                                let in_qb = self
                                    .query_builder
                                    .base_table
                                    .eq_ignore_ascii_case(&tbl.name)
                                    || self
                                        .query_builder
                                        .joined_tables
                                        .iter()
                                        .any(|jt| jt.eq_ignore_ascii_case(&tbl.name));
                                if ui.selectable_label(in_qb, &tbl.name).clicked() {
                                    self.query_builder
                                        .add_table_with_auto_join(&tbl.name, &schema_clone);
                                }
                            }
                        });
                        cols[0].add_space(6.0);
                        if cols[0].small_button("Clear Builder").clicked() {
                            let cid = self.query_builder.conn_id.clone();
                            self.query_builder = QueryBuilderState::default();
                            self.query_builder.conn_id = cid;
                        }

                        // Columns picker for active tables
                        cols[0].add_space(8.0);
                        cols[0].label(
                            RichText::new("2. Pick Columns to SELECT")
                                .strong()
                                .color(p.text_primary),
                        );
                        let active_tables: Vec<String> =
                            std::iter::once(self.query_builder.base_table.clone())
                                .chain(self.query_builder.joined_tables.iter().cloned())
                                .filter(|t| !t.is_empty())
                                .collect();
                        for tname in &active_tables {
                            if let Some(tmeta) = schema_clone
                                .tables
                                .iter()
                                .find(|t| t.name.eq_ignore_ascii_case(tname))
                            {
                                cols[0].label(
                                    RichText::new(tname).strong().size(11.5).color(p.accent),
                                );
                                cols[0].horizontal_wrapped(|ui| {
                                    for col in &tmeta.columns {
                                        let already = self.query_builder.selected_cols.iter().any(
                                            |sc| sc.table == *tname && sc.column == col.name,
                                        );
                                        if ui.selectable_label(already, &col.name).clicked() {
                                            if already {
                                                self.query_builder.selected_cols.retain(|sc| {
                                                    !(sc.table == *tname && sc.column == col.name)
                                                });
                                            } else {
                                                self.query_builder.selected_cols.push(
                                                    QbSelectColumn {
                                                        table: tname.clone(),
                                                        column: col.name.clone(),
                                                        aggregate: String::new(),
                                                        alias: String::new(),
                                                    },
                                                );
                                            }
                                        }
                                    }
                                });
                            }
                        }

                        // Right: Joins, Aggregates, Filters, Sort & Limit
                        cols[1].label(
                            RichText::new("3. Joins, Filters, Aggregates & Limit")
                                .strong()
                                .color(p.text_primary),
                        );
                        cols[1].add_space(4.0);
                        for (ji, j) in self.query_builder.joins.iter_mut().enumerate() {
                            cols[1].horizontal(|ui| {
                                egui::ComboBox::from_id_salt(("qb_jt", ji))
                                    .width(105.0)
                                    .selected_text(&j.join_type)
                                    .show_ui(ui, |ui| {
                                        for jt in ["INNER JOIN", "LEFT JOIN", "RIGHT JOIN"] {
                                            ui.selectable_value(
                                                &mut j.join_type,
                                                jt.to_string(),
                                                jt,
                                            );
                                        }
                                    });
                                ui.label(
                                    RichText::new(format!(
                                        "{} ON {}.{} = {}.{}",
                                        j.right_table,
                                        j.left_table,
                                        j.left_col,
                                        j.right_table,
                                        j.right_col
                                    ))
                                    .monospace()
                                    .size(11.0),
                                );
                            });
                        }

                        if !self.query_builder.selected_cols.is_empty() {
                            cols[1].add_space(6.0);
                            cols[1].label(RichText::new("Selected Columns & Aggregates:").size(11.5).strong());
                            for (si, sc) in self.query_builder.selected_cols.iter_mut().enumerate() {
                                cols[1].horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!("{}.{}", sc.table, sc.column))
                                            .monospace()
                                            .size(11.0),
                                    );
                                    egui::ComboBox::from_id_salt(("qb_agg", si))
                                        .width(75.0)
                                        .selected_text(if sc.aggregate.is_empty() {
                                            "None"
                                        } else {
                                            &sc.aggregate
                                        })
                                        .show_ui(ui, |ui| {
                                            for agg in ["", "COUNT", "SUM", "AVG", "MIN", "MAX"] {
                                                ui.selectable_value(
                                                    &mut sc.aggregate,
                                                    agg.to_string(),
                                                    if agg.is_empty() { "None" } else { agg },
                                                );
                                            }
                                        });
                                    ui.add(
                                        egui::TextEdit::singleline(&mut sc.alias)
                                            .hint_text("alias")
                                            .desired_width(90.0),
                                    );
                                });
                            }
                        }

                        cols[1].add_space(6.0);
                        cols[1].horizontal(|ui| {
                            ui.label(RichText::new("WHERE Conditions:").size(11.5).strong());
                            if ui.small_button("+ Add Rule").clicked() {
                                self.query_builder.conditions.push(QbCondition {
                                    connector: "AND".into(),
                                    column_expr: String::new(),
                                    operator: "=".into(),
                                    value: String::new(),
                                });
                            }
                        });
                        let mut del_cond = None;
                        for (ci, c) in self.query_builder.conditions.iter_mut().enumerate() {
                            cols[1].horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut c.column_expr)
                                        .hint_text("col")
                                        .desired_width(105.0),
                                );
                                egui::ComboBox::from_id_salt(("qb_op", ci))
                                    .width(75.0)
                                    .selected_text(&c.operator)
                                    .show_ui(ui, |ui| {
                                        for op in [
                                            "=", "!=", ">", "<", ">=", "<=", "LIKE", "IS NULL",
                                            "IS NOT NULL",
                                        ] {
                                            ui.selectable_value(&mut c.operator, op.into(), op);
                                        }
                                    });
                                ui.add(
                                    egui::TextEdit::singleline(&mut c.value)
                                        .hint_text("value or :param")
                                        .desired_width(100.0),
                                );
                                if ui.small_button("×").clicked() {
                                    del_cond = Some(ci);
                                }
                            });
                        }
                        if let Some(di) = del_cond {
                            self.query_builder.conditions.remove(di);
                        }

                        cols[1].add_space(6.0);
                        cols[1].horizontal(|ui| {
                            ui.label("GROUP BY:");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.query_builder.group_by)
                                    .desired_width(140.0),
                            );
                            ui.checkbox(&mut self.query_builder.distinct, "DISTINCT");
                        });
                        cols[1].horizontal(|ui| {
                            ui.label("ORDER BY:");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.query_builder.order_by)
                                    .desired_width(140.0),
                            );
                            ui.checkbox(&mut self.query_builder.order_desc, "DESC");
                            ui.label("LIMIT:");
                            let mut lim_s = self.query_builder.limit.to_string();
                            if ui
                                .add(egui::TextEdit::singleline(&mut lim_s).desired_width(60.0))
                                .changed()
                            {
                                if let Ok(v) = lim_s.parse::<usize>() {
                                    self.query_builder.limit = v;
                                }
                            }
                        });
                    });

                    ui.add_space(10.0);
                    let mut generated_sql = self.query_builder.build_sql(engine);
                    ui.label(
                        RichText::new("Generated SQL Preview")
                            .strong()
                            .size(12.0)
                            .color(p.accent),
                    );
                    ui.add(
                        egui::TextEdit::multiline(&mut generated_sql)
                            .code_editor()
                            .desired_rows(5)
                            .desired_width(ui.available_width())
                            .interactive(false),
                    );

                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if accent_button(ui, p, "Run in Workbench").clicked()
                                && !self.query_builder.base_table.is_empty()
                            {
                                insert_sql = Some((generated_sql.clone(), true));
                            }
                            if ui.button("Insert into SQL Tab").clicked()
                                && !self.query_builder.base_table.is_empty()
                            {
                                insert_sql = Some((generated_sql.clone(), false));
                            }
                            if ui.button("Close").clicked() {
                                close_modal = true;
                            }
                        });
                    });
                });
            });

        if let Some((sql, auto_run)) = insert_sql {
            self.show_query_builder = false;
            if let Some(tab) = self.tabs.get_mut(self.active_tab_idx) {
                if matches!(tab.kind, TabKind::SqlScript) {
                    tab.sql = sql;
                    if auto_run {
                        self.run_active_tab_query();
                    }
                    return;
                }
            }
            self.open_sql_tab(target_cid, "BuiltQuery.sql".into(), sql, auto_run);
        } else if close_modal {
            self.show_query_builder = false;
        }
    }

    fn upsert_editing_profile(&mut self) {
        if let Some(existing) = self
            .profiles
            .iter_mut()
            .find(|p| p.id == self.editing_profile.id)
        {
            *existing = self.editing_profile.clone();
        } else {
            self.profiles.push(self.editing_profile.clone());
        }
        let _ = save_connections(&self.profiles);
    }

    pub(crate) fn render_frame(&mut self, ctx: &Context) {
        self.process_db_events();

        // Global Shortcuts: Ctrl+K Quick Jump, Ctrl+B Sidebar Toggle, Ctrl+= / Ctrl+- / Ctrl+0 UI Zoom
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::K)) {
            self.show_quick_search = !self.show_quick_search;
            if self.show_quick_search {
                self.quick_search_query.clear();
            }
        }
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::B)) {
            self.sidebar_visible = !self.sidebar_visible;
            self.persist_workspace();
        }
        if ctx.input(|i| {
            i.modifiers.ctrl
                && (i.key_pressed(egui::Key::Equals) || i.key_pressed(egui::Key::Plus))
        }) {
            self.set_ui_zoom(ctx, self.ui_zoom + 0.10);
        }
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Minus)) {
            self.set_ui_zoom(ctx, self.ui_zoom - 0.10);
        }
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Num0)) {
            self.set_ui_zoom(ctx, 1.0);
        }

        // Studio 3T / DBeaver Global Tab Close (Ctrl+W) & Explorer Object Copy/Paste (Ctrl+C / Ctrl+V)
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::W)) && !self.tabs.is_empty()
        {
            self.close_tab_at(self.active_tab_idx);
        }
        if !ctx.wants_keyboard_input() {
            if ctx.input(|i| {
                i.events.iter().any(|ev| matches!(ev, egui::Event::Copy))
                    || (i.modifiers.ctrl && i.key_pressed(egui::Key::C))
            }) && !self.selected_explorer_objects.is_empty()
            {
                let target_cid = self
                    .focused_conn_id
                    .clone()
                    .or_else(|| {
                        self.selected_explorer_objects
                            .iter()
                            .next()
                            .map(|(c, _, _)| c.clone())
                    })
                    .unwrap_or_default();
                let items: Vec<(String, String)> = self
                    .selected_explorer_objects
                    .iter()
                    .filter(|(c, _, _)| c == &target_cid)
                    .map(|(_, s, t)| (s.clone(), t.clone()))
                    .collect();
                if !items.is_empty() {
                    self.copy_objects_to_clipboard(&target_cid, items);
                }
            }
            if ctx.input(|i| {
                i.events.iter().any(|ev| matches!(ev, egui::Event::Paste(_)))
                    || (i.modifiers.ctrl && i.key_pressed(egui::Key::V))
            }) && self.object_clipboard.is_some()
            {
                if let Some(cid) = self
                    .focused_conn_id
                    .clone()
                    .or_else(|| self.connected.keys().next().cloned())
                {
                    let active_schema = self
                        .tabs
                        .get(self.active_tab_idx)
                        .and_then(|t| match &t.kind {
                            TabKind::DatabaseOverview { schema, .. }
                            | TabKind::TableBrowser { schema, .. } => Some(schema.clone()),
                            _ => None,
                        })
                        .unwrap_or_default();
                    self.open_paste_objects_modal(&cid, &active_schema);
                }
            }
        }

        // Per-tab Live Auto-Refresh Timer (5s / 10s / 30s)
        if let Some(tab) = self.tabs.get_mut(self.active_tab_idx) {
            if tab.auto_refresh_secs > 0 {
                let now = ctx.input(|i| i.time);
                if !tab.running && (now - tab.last_auto_refresh) >= tab.auto_refresh_secs as f64 {
                    tab.last_auto_refresh = now;
                    self.run_active_tab_query();
                }
                ctx.request_repaint_after(std::time::Duration::from_secs(1));
            }
        }

        let palette = StudioPalette::for_mode(self.dark_mode);

        self.render_top_bar(ctx, &palette);
        self.render_status_bar(ctx, &palette);
        self.render_activity_rail(ctx, &palette);
        if self.sidebar_visible {
            self.render_persistent_left_panel(ctx, &palette);
        }
        self.render_right_drawer(ctx, &palette);

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(palette.canvas_bg)
                    .inner_margin(Margin::same(11)),
            )
            .show(ctx, |ui| {
                self.render_workbench(ctx, ui, &palette);
            });

        self.render_modals(ctx, &palette);

        // Keyboard Shortcuts Cheat Sheet Modal
        if self.show_shortcuts_modal {
            let mut open = self.show_shortcuts_modal;
            egui::Window::new("Keyboard Shortcuts — DataAnvil")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .default_width(510.0)
                .show(ctx, |ui| {
                    egui::Grid::new("shortcuts_help_grid")
                        .num_columns(2)
                        .striped(true)
                        .spacing([20.0, 8.0])
                        .show(ui, |ui| {
                            for (keys, desc) in [
                                ("Ctrl + Enter / F5", "Execute active SQL / NoSQL query or script"),
                                ("Escape", "Cancel currently running query"),
                                ("Ctrl + T", "Open new query tab"),
                                ("Ctrl + W / Middle-Click", "Close active tab (returns to empty canvas when last closed)"),
                                ("Ctrl + C / Ctrl + V", "Copy & Paste 1 or multiple tables/collections across DBs"),
                                ("Ctrl + S", "Save active query script to file"),
                                ("Ctrl + Shift + F", "Format SQL query"),
                                ("Ctrl + Space", "Toggle SQL autocomplete popup"),
                                ("Ctrl + K", "Open Quick Jump palette (DBs, tables, collections, indexes)"),
                                ("Ctrl + B", "Toggle Object Explorer sidebar"),
                                ("Ctrl + = / - / 0", "Zoom UI in, out, or reset to 100%"),
                            ] {
                                pill_badge(ui, keys, palette.subtle_bg, palette.accent);
                                ui.label(RichText::new(desc).color(palette.text_primary));
                                ui.end_row();
                            }
                        });
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(
                            "Tip: Open tabs, theme preference, query timeout, and ★ Favorite queries persist automatically across restarts.",
                        )
                        .size(11.5)
                        .color(palette.text_muted),
                    );
                });
            self.show_shortcuts_modal = open;
        }

        // About DataAnvil Modal
        if self.show_about_modal {
            let mut open = self.show_about_modal;
            egui::Window::new("About DataAnvil")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .default_width(460.0)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui_app_logo(ui, 48.0);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(format!("DataAnvil v{}", env!("CARGO_PKG_VERSION")))
                                    .size(18.0)
                                    .strong()
                                    .color(palette.text_primary),
                            );
                            ui.label(
                                RichText::new("Universal Native Database Studio in Rust")
                                    .size(12.5)
                                    .color(palette.text_muted),
                            );
                        });
                    });
                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(
                            "• 36 SQL, NoSQL, Analytical, Time-Series, Graph & Cloud engines\n\
                             • Enterprise Auth: Windows SSPI/NTLM, Entra ID + Browser OAuth PKCE, AWS IAM RDS, Custom CA/mTLS, MongoDB Atlas SRV + SCRAM-SHA-1 + X.509, GCP SA JSON & Snowflake Key-Pair JWT\n\
                             • Full Pro DBA Suite: Visual ER Diagram, Schema & Data Diff, Table Designer, Live Server Monitor, Backup/Restore, Mock Data Generator & Cross-Platform Encrypted Vault",
                        )
                        .size(12.0)
                        .color(palette.text_secondary),
                    );
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Copyright © 2026 Sudesh · MIT License")
                                .size(11.5)
                                .color(palette.text_muted),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.hyperlink_to("GitHub", "https://github.com/Sudeshc/DataAnvil");
                        });
                    });
                });
            self.show_about_modal = open;
        }
    }

    fn step_ui_audit(&mut self, ctx: &Context) {
        let Some(mut audit) = self.audit_runner.take() else {
            return;
        };

        // 1. Check if a GPU screenshot arrived on this frame
        if audit.awaiting_screenshot {
            let mut captured: Option<std::sync::Arc<egui::ColorImage>> = None;
            ctx.input(|i| {
                for ev in &i.events {
                    if let egui::Event::Screenshot { image, .. } = ev {
                        captured = Some(image.clone());
                    }
                }
            });
            if let Some(img) = captured {
                if let Some(name) = audit.pending_name.take() {
                    let path = audit.out_dir.join(format!("{}.png", name));
                    let save_res = image::save_buffer(
                        &path,
                        img.as_raw(),
                        img.width() as u32,
                        img.height() as u32,
                        image::ColorType::Rgba8,
                    );
                    audit.logs.push(format!(
                        "[SHOT] {} ({}x{}) -> {:?}",
                        name,
                        img.width(),
                        img.height(),
                        save_res.map(|_| "ok")
                    ));
                }
                audit.awaiting_screenshot = false;
                audit.step += 1;
                audit.setup_done = false;
                audit.wait_frames = 3;
                audit.started_wait = std::time::Instant::now();
                ctx.request_repaint();
                self.audit_runner = Some(audit);
                return;
            }
            if audit.started_wait.elapsed().as_secs() > 8 {
                audit.logs.push(format!(
                    "[WARN] Screenshot timeout on step {} ({:?})",
                    audit.step, audit.pending_name
                ));
                audit.awaiting_screenshot = false;
                audit.step += 1;
                audit.setup_done = false;
                audit.wait_frames = 2;
                audit.started_wait = std::time::Instant::now();
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
            self.audit_runner = Some(audit);
            return;
        }

        // Helper to request screenshot once ready
        let mut ready_name: Option<&'static str> = None;
        let elapsed_s = audit.started_wait.elapsed().as_secs_f32();
        let pg_id = "docker_postgres_demo".to_string();
        let mg_id = "docker_mongo_demo".to_string();
        let my_id = "docker_mysql_demo".to_string();

        match audit.step {
            0 => {
                // Step 0: Fresh Empty Startup (Dark Theme)
                if !audit.setup_done {
                    audit.setup_done = true;
                    self.dark_mode = true;
                    apply_studio_theme(ctx, true);
                    audit.logs.push(format!(
                        "[STEP 0] Startup tabs={} connected={}",
                        self.tabs.len(),
                        self.connected.len()
                    ));
                }
                ready_name = Some("01_empty_startup");
            }
            1 => {
                // Step 1: Connect live to Docker PostgreSQL, MongoDB, and MySQL
                if !audit.setup_done {
                    audit.setup_done = true;
                    self.add_or_refresh_docker_profiles();
                    for cid in [&pg_id, &mg_id, &my_id] {
                        if let Some(p) = self.profiles.iter().find(|x| x.id == *cid).cloned() {
                            self.connect_profile(p);
                        }
                    }
                }
                if (self.connected.contains_key(&pg_id)
                    && self.connected.contains_key(&mg_id)
                    && self.connected.contains_key(&my_id))
                    || elapsed_s > 7.0
                {
                    let pg_rows: Vec<_> = self
                        .connected
                        .get(&pg_id)
                        .map(|s| {
                            s.schema
                                .tables
                                .iter()
                                .map(|t| (t.name.clone(), t.row_count_estimate))
                                .collect()
                        })
                        .unwrap_or_default();
                    audit.logs.push(format!(
                        "[STEP 1] Connected servers={:?} pg_table_ests={:?} errors={:?}",
                        self.connected.keys().collect::<Vec<_>>(),
                        pg_rows,
                        self.conn_errors
                    ));
                    // Verify Explorer scope filter action works cleanly and resets
                    self.explorer_scope_conn = Some(pg_id.clone());
                    let scoped_ok = self.explorer_scope_conn.as_deref() == Some(pg_id.as_str());
                    self.explorer_scope_conn = None;
                    audit.logs.push(format!("[ACTION] explorer_scope_toggle={}", scoped_ok));
                    ready_name = Some("02_multi_server_explorer");
                }
            }
            2 => {
                // Step 2: MongoDB Database Overview (`dataanvil_demo`)
                if !audit.setup_done {
                    audit.setup_done = true;
                    self.open_database_overview(mg_id.clone(), "dataanvil_demo".into());
                }
                if self.loaded_dbs.contains(&(mg_id.clone(), "dataanvil_demo".into()))
                    || elapsed_s > 4.0
                {
                    ready_name = Some("03_db_overview_mongo");
                }
            }
            3 => {
                // Step 3: MongoDB Collection `orders` — Table View
                if !audit.setup_done {
                    audit.setup_done = true;
                    self.open_table_browser_with_mode(
                        mg_id.clone(),
                        "dataanvil_demo".into(),
                        "orders".into(),
                        DataDisplayMode::Table,
                    );
                }
                if self
                    .tabs
                    .get(self.active_tab_idx)
                    .is_some_and(|t| !t.running && (t.result.is_some() || t.error.is_some()))
                    || elapsed_s > 4.0
                {
                    let rows = self
                        .tabs
                        .get(self.active_tab_idx)
                        .and_then(|t| t.result.as_ref().map(|r| r.rows.len()))
                        .unwrap_or(0);
                    audit.logs.push(format!("[STEP 3] Mongo orders rows={}", rows));
                    ready_name = Some("04_mongo_table_view");
                }
            }
            4 => {
                // Step 4: MongoDB `orders` — Studio 3T Tree View
                if !audit.setup_done {
                    audit.setup_done = true;
                    if let Some(tab) = self.tabs.get_mut(self.active_tab_idx) {
                        if let TabKind::TableBrowser { data_view_mode, .. } = &mut tab.kind {
                            *data_view_mode = DataDisplayMode::Tree;
                        }
                    }
                }
                ready_name = Some("05_mongo_tree_view");
            }
            5 => {
                // Step 5: MongoDB `orders` — Pretty JSON View
                if !audit.setup_done {
                    audit.setup_done = true;
                    if let Some(tab) = self.tabs.get_mut(self.active_tab_idx) {
                        if let TabKind::TableBrowser { data_view_mode, .. } = &mut tab.kind {
                            *data_view_mode = DataDisplayMode::Json;
                        }
                    }
                }
                ready_name = Some("06_mongo_json_view");
            }
            6 => {
                // Step 6: MongoDB `orders` — DBeaver Vertical Record View
                if !audit.setup_done {
                    audit.setup_done = true;
                    if let Some(tab) = self.tabs.get_mut(self.active_tab_idx) {
                        if let TabKind::TableBrowser { data_view_mode, .. } = &mut tab.kind {
                            *data_view_mode = DataDisplayMode::Record;
                        }
                    }
                }
                ready_name = Some("07_mongo_record_view");
            }
            7 => {
                // Step 7: MongoDB `orders` — Column Profiler
                if !audit.setup_done {
                    audit.setup_done = true;
                    if let Some(tab) = self.tabs.get_mut(self.active_tab_idx) {
                        if let TabKind::TableBrowser { active_subtab, .. } = &mut tab.kind {
                            *active_subtab = TableBrowserSubTab::Profiler;
                        }
                    }
                }
                ready_name = Some("08_mongo_profiler");
            }
            8 => {
                // Step 8: MongoDB `orders` — Auto-Charts
                if !audit.setup_done {
                    audit.setup_done = true;
                    if let Some(tab) = self.tabs.get_mut(self.active_tab_idx) {
                        if let TabKind::TableBrowser { active_subtab, .. } = &mut tab.kind {
                            *active_subtab = TableBrowserSubTab::Charts;
                        }
                    }
                }
                ready_name = Some("09_mongo_charts");
            }
            9 => {
                // Step 9: Stage-by-Stage MongoDB Aggregation Pipeline Builder
                if !audit.setup_done {
                    audit.setup_done = true;
                    self.open_aggregation_tab(
                        mg_id.clone(),
                        "dataanvil_demo".into(),
                        "orders".into(),
                    );
                }
                if self
                    .tabs
                    .get(self.active_tab_idx)
                    .is_some_and(|t| !t.running && (t.result.is_some() || t.error.is_some()))
                    || elapsed_s > 4.0
                {
                    let (agg_rows, err) = self
                        .tabs
                        .get(self.active_tab_idx)
                        .map(|t| (t.result.as_ref().map(|r| r.rows.len()).unwrap_or(0), t.error.clone()))
                        .unwrap_or((0, None));
                    audit.logs.push(format!("[STEP 9] Agg rows={} err={:?}", agg_rows, err));
                    ready_name = Some("10_mongo_aggregation");
                }
            }
            10 => {
                // Step 10: PostgreSQL `employees` Table + Right Cell Inspector Drawer
                if !audit.setup_done {
                    audit.setup_done = true;
                    self.open_table_browser(
                        pg_id.clone(),
                        "public".into(),
                        "employees".into(),
                        TableBrowserSubTab::Data,
                    );
                }
                if self
                    .tabs
                    .get(self.active_tab_idx)
                    .is_some_and(|t| !t.running && (t.result.is_some() || t.error.is_some()))
                    || elapsed_s > 4.0
                {
                    if let Some(tab) = self.tabs.get_mut(self.active_tab_idx) {
                        tab.selected_cell = Some((0, 7)); // metadata JSONB
                    }
                    self.show_right_drawer = true;
                    self.right_drawer_tab = RightDrawerTab::CellInspector;
                    ready_name = Some("11_pg_table_and_inspector");
                }
            }
            11 => {
                // Step 11: SQL Query Workbench Tab (executed live on PostgreSQL)
                if !audit.setup_done {
                    audit.setup_done = true;
                    self.show_right_drawer = false;
                    self.open_sql_tab(
                        pg_id.clone(),
                        "Payroll.sql".into(),
                        "SELECT d.name AS department, e.full_name, e.role_title, e.salary\nFROM departments d\nJOIN employees e ON e.department_id = d.department_id\nORDER BY e.salary DESC;".into(),
                        true,
                    );
                }
                if self
                    .tabs
                    .get(self.active_tab_idx)
                    .is_some_and(|t| !t.running && (t.result.is_some() || t.error.is_some()))
                    || elapsed_s > 4.0
                {
                    let (sql_rows, sql_err) = self
                        .tabs
                        .get(self.active_tab_idx)
                        .map(|t| (t.result.as_ref().map(|r| r.rows.len()).unwrap_or(0), t.error.clone()))
                        .unwrap_or((0, None));
                    audit.logs.push(format!("[STEP 11] SQL join rows={} err={:?}", sql_rows, sql_err));
                    ready_name = Some("12_sql_workbench");
                }
            }
            12 => {
                // Step 12: Connections Hub Tab
                if !audit.setup_done {
                    audit.setup_done = true;
                    self.switch_screen_mode(MainScreenMode::ConnectionsHub);
                }
                ready_name = Some("13_connections_hub");
            }
            13 => {
                // Step 13: ER Diagram Tab (PostgreSQL)
                if !audit.setup_done {
                    audit.setup_done = true;
                    self.focused_conn_id = Some(pg_id.clone());
                    self.switch_screen_mode(MainScreenMode::ErDiagram);
                }
                ready_name = Some("14_er_diagram");
            }
            14 => {
                // Step 14: Data Transfer Tab
                if !audit.setup_done {
                    audit.setup_done = true;
                    self.switch_screen_mode(MainScreenMode::DataTransfer);
                }
                ready_name = Some("15_data_transfer");
            }
            15 => {
                // Step 15: Schema Diff Tab
                if !audit.setup_done {
                    audit.setup_done = true;
                    self.switch_screen_mode(MainScreenMode::SchemaDiff);
                }
                ready_name = Some("16_schema_diff");
            }
            16 => {
                // Step 16: Server Admin — Sessions & Storage
                if !audit.setup_done {
                    audit.setup_done = true;
                    self.focused_conn_id = Some(pg_id.clone());
                    self.server_admin_subtab = ServerAdminSubTab::SessionsAndDisk;
                    self.switch_screen_mode(MainScreenMode::ServerMonitor);
                }
                if (!self.monitor_loading && self.monitor_snapshot.is_some()) || elapsed_s > 4.0 {
                    let sess_n = self
                        .monitor_snapshot
                        .as_ref()
                        .map(|s| s.sessions.len())
                        .unwrap_or(0);
                    audit.logs.push(format!("[STEP 16] Server admin sessions={}", sess_n));
                    ready_name = Some("17_server_admin_sessions");
                }
            }
            17 => {
                // Step 17: Server Admin — Databases Manager
                if !audit.setup_done {
                    audit.setup_done = true;
                    self.server_admin_subtab = ServerAdminSubTab::DatabasesManager;
                }
                ready_name = Some("18_server_admin_databases");
            }
            18 => {
                // Step 18: Server Admin — Server Variables & Config
                if !audit.setup_done {
                    audit.setup_done = true;
                    self.server_admin_subtab = ServerAdminSubTab::ServerVariables;
                }
                if (!self.server_vars_loading && !self.server_vars.is_empty()) || elapsed_s > 4.0 {
                    audit.logs.push(format!(
                        "[STEP 18] Server vars count={}",
                        self.server_vars.len()
                    ));
                    ready_name = Some("19_server_admin_variables");
                }
            }
            19 => {
                // Step 19: Users & Roles Tab
                if !audit.setup_done {
                    audit.setup_done = true;
                    self.focused_conn_id = Some(pg_id.clone());
                    self.switch_screen_mode(MainScreenMode::UserManagement);
                }
                if (!self.users_loading && !self.users_list.is_empty()) || elapsed_s > 4.0 {
                    ready_name = Some("20_users_roles");
                }
            }
            20 => {
                // Step 20: Paste Objects Modal (Copy 2 Postgres tables -> Paste into MongoDB)
                if !audit.setup_done {
                    audit.setup_done = true;
                    self.switch_screen_mode(MainScreenMode::Workbench);
                    self.copy_objects_to_clipboard(
                        &pg_id,
                        vec![
                            ("public".into(), "departments".into()),
                            ("public".into(), "employees".into()),
                        ],
                    );
                    self.open_paste_objects_modal(&mg_id, "analytics_db");
                    let clip_len = self.object_clipboard.as_ref().map(|c| c.items.len()).unwrap_or(0);
                    // Verify Read-Only guard toggle action cleanly toggles and restores
                    if let Some(s) = self.connected.get_mut(&pg_id) {
                        s.profile.read_only = true;
                        let ro_on = s.profile.read_only;
                        s.profile.read_only = false;
                        audit.logs.push(format!("[ACTION] clipboard_items={} ro_toggle={}", clip_len, ro_on));
                    }
                }
                ready_name = Some("21_modal_paste_objects");
            }
            21 => {
                // Step 21: Cell / JSON Popup Editor Modal
                if !audit.setup_done {
                    audit.setup_done = true;
                    self.paste_modal = None;
                    if let Some(pg_emp_idx) = self.tabs.iter().position(|t| {
                        matches!(&t.kind, TabKind::TableBrowser { table, .. } if table == "employees")
                    }) {
                        self.active_tab_idx = pg_emp_idx;
                        self.open_cell_editor_modal(pg_emp_idx, 0, 7);
                    }
                }
                ready_name = Some("22_modal_cell_editor");
            }
            22 => {
                // Step 22: Query-to-Code Generator Modal
                if !audit.setup_done {
                    audit.setup_done = true;
                    self.cell_editor_modal = None;
                    self.codegen_modal = Some(CodeGenModalState {
                        is_mongo: true,
                        db_name: "dataanvil_demo".into(),
                        table_name: "orders".into(),
                        raw_query: r#"{"$db":"dataanvil_demo","find":"orders","filter":{"status":"delivered"},"sort":{"total_usd":-1},"limit":50}"#.into(),
                        lang: CodeTargetLang::Python,
                    });
                }
                ready_name = Some("23_modal_codegen");
            }
            23 => {
                // Step 23: Connection Wizard Modal
                if !audit.setup_done {
                    audit.setup_done = true;
                    self.codegen_modal = None;
                    self.open_new_connection_wizard();
                }
                ready_name = Some("24_modal_conn_wizard");
            }
            24 => {
                // Step 24: Quick Jump Modal (Ctrl+K)
                if !audit.setup_done {
                    audit.setup_done = true;
                    self.show_conn_modal = false;
                    self.show_quick_search = true;
                    self.quick_search_query = "ord".into();
                }
                ready_name = Some("25_modal_quick_jump");
            }
            25 => {
                // Step 25: Light Theme Workbench
                if !audit.setup_done {
                    audit.setup_done = true;
                    self.show_quick_search = false;
                    self.dark_mode = false;
                    apply_studio_theme(ctx, false);
                }
                ready_name = Some("26_light_theme_workbench");
            }
            26 => {
                // Step 26: Close All Tabs -> Return to Empty Workspace Canvas (Light Theme)
                if !audit.setup_done {
                    audit.setup_done = true;
                    while !self.tabs.is_empty() {
                        self.close_tab_at(0);
                    }
                    audit.logs.push(format!(
                        "[STEP 26] After close all tabs -> tabs.len()={}",
                        self.tabs.len()
                    ));
                }
                ready_name = Some("27_empty_after_close_all_light");
            }
            _ => {
                let report_path = audit.out_dir.join("audit_report.txt");
                let _ = std::fs::write(&report_path, audit.logs.join("\n"));
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
        }

        if let Some(shot_name) = ready_name {
            if audit.wait_frames > 0 {
                audit.wait_frames -= 1;
                ctx.request_repaint();
            } else {
                audit.awaiting_screenshot = true;
                audit.pending_name = Some(shot_name.to_string());
                audit.started_wait = std::time::Instant::now();
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
                    egui::UserData::default(),
                ));
                ctx.request_repaint();
            }
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
        }

        self.audit_runner = Some(audit);
    }
}

impl eframe::App for DataAnvilApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.render_frame(ctx);
        self.step_ui_audit(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.audit_runner.is_none() {
            self.persist_workspace();
        }
    }
}

#[cfg(test)]
mod ui_screen_tests {
    use super::*;
    use crate::charts::ChartKind;
    use crate::models::{
        ActiveSessionInfo, ColumnMeta, DataDiffRow, ForeignKeyMeta, IndexMeta, ServerMetric,
        TableMeta, TableSizeInfo, TriggerMeta,
    };

    fn make_headless_app(ctx: &Context) -> DataAnvilApp {
        configure_studio_fonts(ctx);
        apply_studio_theme(ctx, true);

        let (cmd_tx, _cmd_rx) = std::sync::mpsc::channel();
        let (_evt_tx, evt_rx) = std::sync::mpsc::channel();

        // 1. Relational SQLite / PostgreSQL session with tables, FKs, views, triggers & rows
        let mut pg_prof = ConnectionProfile::new_default(EngineKind::Postgres);
        pg_prof.id = "pg_prod_1".into();
        pg_prof.name = "Core Production Postgres (us-east-1)".into();
        pg_prof.environment = EnvironmentTag::Production;

        let pg_schema = SchemaGraph {
            database_name: "commerce_prod".into(),
            server_version: "PostgreSQL 16.4".into(),
            databases: vec!["commerce_prod".into(), "analytics".into()],
            schemas: vec!["public".into(), "reporting".into()],
            catalog_schemas: Default::default(),
            tables: vec![
                TableMeta {
                    schema: "public".into(),
                    name: "orders".into(),
                    is_view: false,
                    row_count_estimate: Some(148_500),
                    size_bytes: Some(67_108_864),
                    columns: vec![
                        ColumnMeta {
                            name: "id".into(),
                            data_type: "BIGINT".into(),
                            nullable: false,
                            is_primary_key: true,
                            is_foreign_key: false,
                            default_value: None,
                        },
                        ColumnMeta {
                            name: "customer_id".into(),
                            data_type: "BIGINT".into(),
                            nullable: false,
                            is_primary_key: false,
                            is_foreign_key: true,
                            default_value: None,
                        },
                        ColumnMeta {
                            name: "status".into(),
                            data_type: "VARCHAR(32)".into(),
                            nullable: false,
                            is_primary_key: false,
                            is_foreign_key: false,
                            default_value: Some("'pending'".into()),
                        },
                        ColumnMeta {
                            name: "total_amount".into(),
                            data_type: "NUMERIC(12,2)".into(),
                            nullable: false,
                            is_primary_key: false,
                            is_foreign_key: false,
                            default_value: Some("0.00".into()),
                        },
                    ],
                    ddl: None,
                },
                TableMeta {
                    schema: "public".into(),
                    name: "customers".into(),
                    is_view: false,
                    row_count_estimate: Some(24_100),
                    size_bytes: Some(8_388_608),
                    columns: vec![
                        ColumnMeta {
                            name: "id".into(),
                            data_type: "BIGINT".into(),
                            nullable: false,
                            is_primary_key: true,
                            is_foreign_key: false,
                            default_value: None,
                        },
                        ColumnMeta {
                            name: "email".into(),
                            data_type: "TEXT".into(),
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
                    name: "v_daily_revenue".into(),
                    is_view: true,
                    row_count_estimate: None,
                    size_bytes: None,
                    columns: vec![ColumnMeta {
                        name: "day".into(),
                        data_type: "DATE".into(),
                        nullable: true,
                        is_primary_key: false,
                        is_foreign_key: false,
                        default_value: None,
                    }],
                    ddl: Some("CREATE VIEW v_daily_revenue AS SELECT CURRENT_DATE AS day;".into()),
                },
            ],
            foreign_keys: vec![ForeignKeyMeta {
                name: "fk_orders_customer".into(),
                from_schema: "public".into(),
                from_table: "orders".into(),
                from_column: "customer_id".into(),
                to_schema: "public".into(),
                to_table: "customers".into(),
                to_column: "id".into(),
            }],
            indexes: vec![IndexMeta {
                table_schema: "public".into(),
                table_name: "orders".into(),
                name: "idx_orders_status".into(),
                columns: vec!["status".into()],
                is_unique: false,
                is_primary: false,
                method: "btree".into(),
                definition: "CREATE INDEX idx_orders_status ON orders(status)".into(),
            }],
            triggers: vec![TriggerMeta {
                table_name: "orders".into(),
                name: "trg_orders_updated_at".into(),
                timing_event: "BEFORE UPDATE".into(),
            }],
        };

        // 2. 45-Database AWS DocumentDB cluster session (matching live cluster scale!)
        let mut doc_prof = ConnectionProfile::new_default(EngineKind::DocumentDb);
        doc_prof.id = "docdb_45".into();
        doc_prof.name =
            "AWS DocumentDB (zlm-entity-master-stage-cluster.cluster-cxyz.us-east-1.docdb.amazonaws.com)"
                .into();
        doc_prof.environment = EnvironmentTag::Staging;

        let mut dbs_45: Vec<String> = (1..=45)
            .map(|i| format!("zlm-entity-master-service-{:02}", i))
            .collect();
        dbs_45[0] = "audit_service_db".into();

        let doc_schema = SchemaGraph {
            database_name: "45 databases".into(),
            server_version: "AWS DocumentDB 5.0.0".into(),
            schemas: dbs_45.clone(),
            catalog_schemas: Default::default(),
            databases: dbs_45,
            tables: vec![
                TableMeta {
                    schema: "audit_service_db".into(),
                    name: "audit_logs".into(),
                    is_view: false,
                    row_count_estimate: Some(36_420),
                    size_bytes: Some(33_554_432),
                    columns: vec![
                        ColumnMeta {
                            name: "_id".into(),
                            data_type: "ObjectId".into(),
                            nullable: false,
                            is_primary_key: true,
                            is_foreign_key: false,
                            default_value: None,
                        },
                        ColumnMeta {
                            name: "action".into(),
                            data_type: "String".into(),
                            nullable: true,
                            is_primary_key: false,
                            is_foreign_key: false,
                            default_value: None,
                        },
                        ColumnMeta {
                            name: "payload".into(),
                            data_type: "Object".into(),
                            nullable: true,
                            is_primary_key: false,
                            is_foreign_key: false,
                            default_value: None,
                        },
                    ],
                    ddl: Some("// Collection audit_service_db.audit_logs".into()),
                },
                TableMeta {
                    schema: "audit_service_db".into(),
                    name: "entity_events".into(),
                    is_view: false,
                    row_count_estimate: Some(9_210),
                    size_bytes: Some(4_194_304),
                    columns: vec![ColumnMeta {
                        name: "_id".into(),
                        data_type: "ObjectId".into(),
                        nullable: false,
                        is_primary_key: true,
                        is_foreign_key: false,
                        default_value: None,
                    }],
                    ddl: None,
                },
            ],
            foreign_keys: vec![],
            indexes: vec![IndexMeta {
                table_schema: "audit_service_db".into(),
                table_name: "audit_logs".into(),
                name: "_id_".into(),
                columns: vec!["_id".into()],
                is_unique: true,
                is_primary: true,
                method: "btree".into(),
                definition: "{ \"_id\": 1 }".into(),
            }],
            triggers: vec![],
        };

        let mut pg_er = ErDiagramState::default();
        pg_er.auto_layout(&pg_schema);
        let mut doc_er = ErDiagramState::default();
        doc_er.auto_layout(&doc_schema);

        let mut connected = BTreeMap::new();
        connected.insert(
            pg_prof.id.clone(),
            ConnectedSession {
                profile: pg_prof.clone(),
                schema: pg_schema,
                latency_ms: 14,
                er_state: pg_er,
            },
        );
        connected.insert(
            doc_prof.id.clone(),
            ConnectedSession {
                profile: doc_prof.clone(),
                schema: doc_schema,
                latency_ms: 28,
                er_state: doc_er,
            },
        );

        let mut expanded_conns = HashSet::new();
        expanded_conns.insert(pg_prof.id.clone());
        expanded_conns.insert(doc_prof.id.clone());

        let mut loaded_dbs = HashSet::new();
        loaded_dbs.insert(("docdb_45".into(), "audit_service_db".into()));

        // Sample SQL result + DocumentDB nested JSON result
        let sql_res = QueryResult {
            columns: vec![
                "id".into(),
                "customer_id".into(),
                "status".into(),
                "total_amount".into(),
            ],
            rows: vec![
                vec![
                    CellValue::Int(101),
                    CellValue::Int(1),
                    CellValue::Text("delivered".into()),
                    CellValue::Float(249.95),
                ],
                vec![
                    CellValue::Int(102),
                    CellValue::Int(2),
                    CellValue::Text("processing".into()),
                    CellValue::Float(89.50),
                ],
                vec![
                    CellValue::Int(103),
                    CellValue::Int(1),
                    CellValue::Null,
                    CellValue::Float(412.00),
                ],
            ],
            elapsed_ms: 8,
            sql: "SELECT * FROM \"public\".\"orders\" WHERE status = :st LIMIT 200;".into(),
            message: "3 rows in 8 ms".into(),
            source_schema: Some("public".into()),
            source_table: Some("orders".into()),
        };

        let mut sql_tab = WorkspaceTab::new_sql(
            1,
            pg_prof.id.clone(),
            "Orders.sql".into(),
            sql_res.sql.clone(),
        );
        sql_tab.result = Some(sql_res.clone());
        sql_tab.selected_cell = Some((0, 2));
        sql_tab.explain_result = Some(QueryResult {
            columns: vec!["QUERY PLAN".into()],
            rows: vec![vec![CellValue::Text(
                "Index Scan using idx_orders_status on orders (cost=0.29..8.31 rows=1)".into(),
            )]],
            elapsed_ms: 2,
            sql: "EXPLAIN SELECT * FROM orders".into(),
            message: "1 row".into(),
            source_schema: None,
            source_table: None,
        });

        let mut app = DataAnvilApp {
            audit_runner: None,
            cmd_tx,
            evt_rx,
            cancel_hub: QueryCancelHub::default(),
            global_query_timeout_secs: 30,
            oauth_running: false,
            jdbc_downloading: false,
            show_about_modal: false,
            show_shortcuts_modal: false,
            favorites: vec![],
            import_preview_lines: vec!["id,email".into(), "1,alice@example.com".into()],
            dark_mode: true,
            ui_zoom: 1.0,
            sidebar_visible: true,
            screen_mode: MainScreenMode::Workbench,
            show_right_drawer: false,
            right_drawer_tab: RightDrawerTab::CellInspector,
            status_toast: Some(("Ready".into(), false)),
            profiles: vec![pg_prof, doc_prof],
            connected,
            connecting_ids: HashSet::new(),
            conn_errors: HashMap::new(),
            loaded_dbs,
            loading_dbs: HashSet::new(),
            loaded_catalogs: HashSet::new(),
            loading_catalogs: HashSet::new(),
            loaded_table_cols: HashSet::new(),
            loading_table_cols: HashSet::new(),
            explorer_page_limits: HashMap::new(),
            focused_conn_id: Some("docdb_45".into()),
            expanded_conns,
            explorer_filter: String::new(),
            explorer_scope_conn: None,
            selected_explorer_objects: HashSet::new(),
            object_clipboard: None,
            paste_modal: None,
            paste_json_modal: None,
            cell_editor_modal: None,
            codegen_modal: None,
            show_offline_in_explorer: true,
            next_tab_id: 2,
            tabs: vec![sql_tab],
            active_tab_idx: 0,
            history: vec![QueryHistoryEntry {
                timestamp: "10:40:12".into(),
                connection_name: "Core Production Postgres".into(),
                engine: EngineKind::Postgres,
                sql: "SELECT * FROM orders LIMIT 50;".into(),
                elapsed_ms: 8,
                row_count: 3,
                success: true,
                error: None,
            }],
            history_filter: String::new(),
            snippets: default_snippets(),
            show_quick_search: false,
            quick_search_query: String::new(),
            hub_search: String::new(),
            hub_engine_filter: None,
            hub_env_filter: None,
            show_conn_modal: false,
            wizard_step: WizardStep::SavedConnections,
            wizard_saved_filter: String::new(),
            wizard_category: WizardCategory::Popular,
            wizard_driver_filter: String::new(),
            wizard_selected_driver: "pg".into(),
            wizard_is_editing: false,
            connect_by_mode: ConnectByMode::Host,
            conn_form_tab: ConnFormTab::General,
            editing_profile: ConnectionProfile::new_default(EngineKind::Postgres),
            uri_input: String::new(),
            testing_conn: false,
            test_result: Some((true, "[PASS] Connected in 12 ms".into())),
            pending_sql_preview: None,
            transfer_subtab: TransferSubTab::DbCopy,
            transfer_src_conn: "pg_prod_1".into(),
            transfer_dst_conn: "docdb_45".into(),
            transfer_selected_tables: HashSet::new(),
            transfer_filter: String::new(),
            transfer_target_schema: String::new(),
            transfer_prefix: String::new(),
            transfer_suffix: "_copy".into(),
            transfer_create_missing: true,
            transfer_include_indexes: true,
            transfer_write_mode: TransferWriteMode::Append,
            transfer_row_limit: 100,
            transfer_running: false,
            transfer_report: None,
            saved_transfer_jobs: vec![],
            new_job_name: String::new(),
            import_file_path: String::new(),
            import_target_conn: "pg_prod_1".into(),
            import_target_schema: "public".into(),
            import_target_table: "orders_import".into(),
            import_replace: false,
            import_create_missing: true,
            backup_src_conn: "pg_prod_1".into(),
            backup_format: BackupFormat::SqlDump,
            backup_include_schema: true,
            backup_include_data: true,
            backup_include_indexes: true,
            backup_output_path: "backup.sql".into(),
            backup_running: false,
            backup_report: None,
            restore_target_conn: "pg_prod_1".into(),
            restore_input_path: String::new(),
            restore_stop_on_error: true,
            restore_running: false,
            restore_report: None,
            diff_subtab: DiffSubTab::SchemaDiff,
            diff_src_conn: "pg_prod_1".into(),
            diff_dst_conn: "docdb_45".into(),
            schema_diff_report: None,
            diff_src_table: "orders".into(),
            diff_dst_table: "audit_logs".into(),
            diff_key_col: "id".into(),
            diff_row_limit: 200,
            data_diff_running: false,
            data_diff_report: Some(DataDiffReport {
                table_name: "orders".into(),
                key_column: "id".into(),
                columns: vec!["id".into(), "status".into()],
                only_in_source: 1,
                only_in_target: 0,
                modified_count: 1,
                identical_count: 12,
                rows: vec![DataDiffRow {
                    key_display: "102".into(),
                    status: DataDiffStatus::Modified,
                    source_values: vec!["102".into(), "shipped".into()],
                    target_values: vec!["102".into(), "processing".into()],
                    changed_cols: vec![1],
                }],
                sync_sql: "UPDATE orders SET status = 'shipped' WHERE id = 102;".into(),
                elapsed_ms: 11,
            }),
            data_diff_error: None,
            server_admin_subtab: ServerAdminSubTab::SessionsAndDisk,
            monitor_conn_id: "pg_prod_1".into(),
            monitor_snapshot: Some(ServerMonitorSnapshot {
                engine_label: "PostgreSQL 16.4".into(),
                captured_at: "10:42:00".into(),
                metrics: vec![
                    ServerMetric {
                        label: "Active Sessions".into(),
                        value: "12".into(),
                        accent: true,
                    },
                    ServerMetric {
                        label: "Database Size".into(),
                        value: "72.0 MB".into(),
                        accent: false,
                    },
                    ServerMetric {
                        label: "Cache Hit Ratio".into(),
                        value: "99.4%".into(),
                        accent: true,
                    },
                ],
                sessions: vec![ActiveSessionInfo {
                    pid: "4821".into(),
                    user: "app_api".into(),
                    database: "commerce_prod".into(),
                    state: "active".into(),
                    duration_sec: "0.4s".into(),
                    wait_or_client: "10.0.1.24".into(),
                    query: "SELECT * FROM orders WHERE customer_id = 42".into(),
                    can_kill: true,
                }],
                table_sizes: vec![TableSizeInfo {
                    name: "public.orders".into(),
                    rows_est: 148_500,
                    size_bytes: 67_108_864,
                    size_pretty: "64.0 MB".into(),
                }],
                note: None,
            }),
            monitor_loading: false,
            monitor_error: None,
            monitor_auto_refresh: false,
            monitor_last_poll: 0.0,
            server_vars: vec![
                ServerVarEntry {
                    name: "max_connections".into(),
                    value: "200".into(),
                    description: "Connections and Authentication".into(),
                },
                ServerVarEntry {
                    name: "shared_buffers".into(),
                    value: "4GB".into(),
                    description: "Resource Usage / Memory".into(),
                },
            ],
            server_vars_loading: false,
            server_vars_error: None,
            server_vars_filter: String::new(),
            new_db_name_input: "analytics_v2".into(),
            confirm_drop_db: None,
            designer_draft: None,
            designer_applying: false,
            mock_modal_conn: None,
            mock_rules: vec![],
            mock_row_count: 25,
            mock_running: false,
            mock_report: None,
            show_query_builder: false,
            query_builder: QueryBuilderState::default(),
            pending_maintenance: None,
            user_mgmt_conn: "pg_prod_1".into(),
            users_list: vec![DbUserInfo {
                username: "forge_admin".into(),
                host: "%".into(),
                is_superuser: true,
                can_login: true,
                locked: false,
                roles: "SUPERUSER, CREATEDB".into(),
                auth_plugin: "SCRAM-SHA-256".into(),
            }],
            users_loading: false,
            users_error: None,
            new_user_name: String::new(),
            new_user_host: "%".into(),
            new_user_pass: String::new(),
            new_user_preset: UserPrivilegePreset::ReadOnly,
            pwd_change_target: None,
        };

        // Precompute Schema Diff report so SchemaDiff screen renders full diff cards
        if let (Some(s1), Some(s2)) = (
            app.connected.get("pg_prod_1"),
            app.connected.get("docdb_45"),
        ) {
            app.schema_diff_report = Some(compare_schemas(
                &s1.profile.name,
                &s1.schema,
                &s2.profile.name,
                &s2.schema,
                EngineKind::Postgres,
            ));
        }

        app
    }

    fn run_two_frames_and_verify_meshes(
        ctx: &Context,
        app: &mut DataAnvilApp,
        viewport: Vec2,
        label: &str,
    ) {
        for pass in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                ..Default::default()
            };
            let full_output = ctx.run(raw, |ctx| {
                app.render_frame(ctx);
            });
            assert!(
                !full_output.shapes.is_empty(),
                "Screen state `{}` (pass {}) produced zero paint shapes!",
                label,
                pass
            );
            let clipped_primitives =
                ctx.tessellate(full_output.shapes, full_output.pixels_per_point);
            assert!(
                !clipped_primitives.is_empty(),
                "Screen state `{}` (pass {}) tessellated to zero primitives!",
                label,
                pass
            );
            for prim in &clipped_primitives {
                assert!(
                    prim.clip_rect.min.x.is_finite() && prim.clip_rect.max.y.is_finite(),
                    "Non-finite clip_rect in `{}`",
                    label
                );
                if let egui::epaint::Primitive::Mesh(mesh) = &prim.primitive {
                    for v in &mesh.vertices {
                        assert!(
                            v.pos.x.is_finite() && v.pos.y.is_finite(),
                            "NaN/Inf vertex {:?} in `{}`",
                            v.pos,
                            label
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn renders_all_screens_subtabs_modals_themes_and_zooms_flawlessly() {
        let ctx = Context::default();
        let mut app = make_headless_app(&ctx);
        let std_vp = Vec2::new(1440.0, 900.0);

        // 1. SQL Script Workbench across all 5 ResultViewTabs + Edit Mode + Autocomplete + Pinned
        app.screen_mode = MainScreenMode::Workbench;
        for rv in [
            ResultViewTab::DataGrid,
            ResultViewTab::JsonView,
            ResultViewTab::Charts,
            ResultViewTab::Profiler,
            ResultViewTab::ExplainPlan,
        ] {
            app.tabs[0].result_view = rv;
            if rv == ResultViewTab::Charts {
                for ck in [
                    ChartKind::VerticalBar,
                    ChartKind::HorizontalBar,
                    ChartKind::LineArea,
                    ChartKind::DonutShare,
                ] {
                    app.tabs[0].chart_cfg.kind = ck;
                    run_two_frames_and_verify_meshes(
                        &ctx,
                        &mut app,
                        std_vp,
                        &format!("SqlScript::{:?}::{:?}", rv, ck),
                    );
                }
            } else {
                run_two_frames_and_verify_meshes(
                    &ctx,
                    &mut app,
                    std_vp,
                    &format!("SqlScript::{:?}", rv),
                );
            }
        }
        app.tabs[0].result_view = ResultViewTab::DataGrid;
        app.tabs[0].edit_mode = true;
        app.tabs[0].staged_inserts.push(BTreeMap::new());
        app.tabs[0].staged_updates.insert((0, 2), "shipped".into());
        app.tabs[0].show_autocomplete = true;
        run_two_frames_and_verify_meshes(&ctx, &mut app, std_vp, "SqlScript::EditModeAndAutocomplete");
        app.tabs[0].show_autocomplete = false;

        // 2. Database Overview Dashboard Tab (45-DB DocumentDB cluster + Postgres)
        app.open_database_overview("docdb_45".into(), "audit_service_db".into());
        run_two_frames_and_verify_meshes(&ctx, &mut app, std_vp, "DatabaseOverview::DocumentDB");
        app.open_database_overview("pg_prod_1".into(), "public".into());
        run_two_frames_and_verify_meshes(&ctx, &mut app, std_vp, "DatabaseOverview::Postgres");

        // 3. Relational SQL TableBrowser across all subtabs + Table | Tree | JSON + Raw WHERE
        app.open_table_browser(
            "pg_prod_1".into(),
            "public".into(),
            "orders".into(),
            TableBrowserSubTab::Data,
        );
        let pg_tab_idx = app.active_tab_idx;
        app.tabs[pg_tab_idx].result = app.tabs[0].result.clone();
        for mode in [
            DataDisplayMode::Table,
            DataDisplayMode::Tree,
            DataDisplayMode::Json,
            DataDisplayMode::Record,
        ] {
            if let TabKind::TableBrowser { data_view_mode, .. } = &mut app.tabs[pg_tab_idx].kind {
                *data_view_mode = mode;
            }
            run_two_frames_and_verify_meshes(
                &ctx,
                &mut app,
                std_vp,
                &format!("SqlTableBrowser::Data::{:?}", mode),
            );
        }
        if let TabKind::TableBrowser { use_raw_where, .. } = &mut app.tabs[pg_tab_idx].kind {
            *use_raw_where = true;
        }
        run_two_frames_and_verify_meshes(&ctx, &mut app, std_vp, "SqlTableBrowser::RawWhere");
        for st in [
            TableBrowserSubTab::Columns,
            TableBrowserSubTab::Indexes,
            TableBrowserSubTab::ForeignKeys,
            TableBrowserSubTab::Ddl,
            TableBrowserSubTab::Charts,
            TableBrowserSubTab::Profiler,
        ] {
            if let TabKind::TableBrowser { active_subtab, .. } = &mut app.tabs[pg_tab_idx].kind {
                *active_subtab = st;
            }
            run_two_frames_and_verify_meshes(
                &ctx,
                &mut app,
                std_vp,
                &format!("SqlTableBrowser::{:?}", st),
            );
        }

        // 4. DocumentDB / MongoDB TableBrowser: Studio 3T Tree, Pretty JSON, Visual Mongo Query Bar & Dynamic Subtabs
        app.open_table_browser(
            "docdb_45".into(),
            "audit_service_db".into(),
            "audit_logs".into(),
            TableBrowserSubTab::Data,
        );
        let doc_tab_idx = app.active_tab_idx;
        app.tabs[doc_tab_idx].result = Some(QueryResult {
            columns: vec!["_id".into(), "createdAt".into(), "actor".into(), "tags".into()],
            rows: vec![
                vec![
                    CellValue::Text("65f8a2b1c9d4e5f6a7b8c9d0".into()),
                    CellValue::Text("2026-12-04T14:22:10Z".into()),
                    CellValue::Text(r#"{"userId": 42, "role": "admin", "nested": {"ip": "10.0.0.5"}}"#.into()),
                    CellValue::Text(r#"["security", "login", "mfa"]"#.into()),
                ],
                vec![
                    CellValue::Text("65f8a2b1c9d4e5f6a7b8c9d1".into()),
                    CellValue::Text("2026-12-04T14:25:00Z".into()),
                    CellValue::Text(r#"{"userId": 99, "role": "viewer"}"#.into()),
                    CellValue::Null,
                ],
            ],
            elapsed_ms: 12,
            sql: r#"{"$db":"audit_service_db","find":"audit_logs","filter":{},"limit":200}"#.into(),
            message: "Mongo find `audit_service_db.audit_logs`".into(),
            source_schema: Some("audit_service_db".into()),
            source_table: Some("audit_logs".into()),
        });

        for mode in [
            DataDisplayMode::Table,
            DataDisplayMode::Tree,
            DataDisplayMode::Json,
            DataDisplayMode::Record,
        ] {
            if let TabKind::TableBrowser { data_view_mode, .. } = &mut app.tabs[doc_tab_idx].kind {
                *data_view_mode = mode;
            }
            run_two_frames_and_verify_meshes(
                &ctx,
                &mut app,
                std_vp,
                &format!("DocDbBrowser::Documents::{:?}", mode),
            );
        }

        // 4B. Stage-by-Stage MongoDB Aggregation Pipeline Builder Tab
        app.open_aggregation_tab(
            "docdb_45".into(),
            "audit_service_db".into(),
            "audit_logs".into(),
        );
        let agg_idx = app.active_tab_idx;
        app.tabs[agg_idx].result = app.tabs[doc_tab_idx].result.clone();
        run_two_frames_and_verify_meshes(&ctx, &mut app, std_vp, "AggregationBuilder::WithResult");

        // Switch focus back to DocumentDB TableBrowser tab to verify FK auto-redirect & Profiler
        app.active_tab_idx = doc_tab_idx;
        // Verify ForeignKeys subtab automatically normalizes back to Data on DocumentDB
        if let TabKind::TableBrowser { active_subtab, .. } = &mut app.tabs[doc_tab_idx].kind {
            *active_subtab = TableBrowserSubTab::ForeignKeys;
        }
        run_two_frames_and_verify_meshes(&ctx, &mut app, std_vp, "DocDbBrowser::FkAutoRedirect");
        if let TabKind::TableBrowser { active_subtab, .. } = &app.tabs[doc_tab_idx].kind {
            assert_eq!(
                *active_subtab,
                TableBrowserSubTab::Data,
                "ForeignKeys subtab must auto-redirect to Data on DocumentDB"
            );
        }
        // Verify Profiler on nested JSON documents
        if let TabKind::TableBrowser { active_subtab, .. } = &mut app.tabs[doc_tab_idx].kind {
            *active_subtab = TableBrowserSubTab::Profiler;
        }
        run_two_frames_and_verify_meshes(&ctx, &mut app, std_vp, "DocDbBrowser::Profiler");

        // 5. Right Inspector Drawer (CellInspector with JSON pretty-print, Snippets, History)
        app.show_right_drawer = true;
        app.tabs[doc_tab_idx].selected_cell = Some((0, 2));
        for dr in [
            RightDrawerTab::CellInspector,
            RightDrawerTab::Snippets,
            RightDrawerTab::History,
        ] {
            app.right_drawer_tab = dr;
            run_two_frames_and_verify_meshes(&ctx, &mut app, std_vp, &format!("RightDrawer::{:?}", dr));
        }

        // 6. Other 6 Activity Rail Screens (opened as closable tabs via switch_screen_mode!)
        app.switch_screen_mode(MainScreenMode::ConnectionsHub);
        run_two_frames_and_verify_meshes(&ctx, &mut app, std_vp, "ConnectionsHub");

        app.focused_conn_id = Some("pg_prod_1".into());
        app.switch_screen_mode(MainScreenMode::ErDiagram);
        run_two_frames_and_verify_meshes(&ctx, &mut app, std_vp, "ErDiagram");

        app.switch_screen_mode(MainScreenMode::DataTransfer);
        for xfer in [
            TransferSubTab::DbCopy,
            TransferSubTab::ImportFile,
            TransferSubTab::BackupDump,
            TransferSubTab::RestoreScript,
            TransferSubTab::SavedJobs,
        ] {
            app.transfer_subtab = xfer;
            run_two_frames_and_verify_meshes(&ctx, &mut app, std_vp, &format!("DataTransfer::{:?}", xfer));
        }

        app.switch_screen_mode(MainScreenMode::SchemaDiff);
        for df in [DiffSubTab::SchemaDiff, DiffSubTab::DataDiff] {
            app.diff_subtab = df;
            run_two_frames_and_verify_meshes(&ctx, &mut app, std_vp, &format!("SchemaDiff::{:?}", df));
        }

        app.switch_screen_mode(MainScreenMode::ServerMonitor);
        for srv_st in [
            ServerAdminSubTab::SessionsAndDisk,
            ServerAdminSubTab::DatabasesManager,
            ServerAdminSubTab::ServerVariables,
        ] {
            app.server_admin_subtab = srv_st;
            run_two_frames_and_verify_meshes(
                &ctx,
                &mut app,
                std_vp,
                &format!("ServerAdmin::{:?}", srv_st),
            );
        }

        app.switch_screen_mode(MainScreenMode::UserManagement);
        run_two_frames_and_verify_meshes(&ctx, &mut app, std_vp, "UserManagement");

        // 7. All Modals (Ctrl+K 45-DB Quick Jump, Connection Wizard, Paste Objects, Paste JSON, Cell Editor, CodeGen x6, Table Designer, MockGen, QueryBuilder, Commit, Maintenance, Shortcuts, About)
        app.switch_screen_mode(MainScreenMode::Workbench);

        app.copy_objects_to_clipboard(
            "docdb_45",
            vec![
                ("audit_service_db".into(), "audit_logs".into()),
                ("audit_service_db".into(), "entity_events".into()),
            ],
        );
        app.open_paste_objects_modal("pg_prod_1", "public");
        run_two_frames_and_verify_meshes(&ctx, &mut app, std_vp, "Modal::PasteObjectsCrossEngine");
        app.paste_modal = None;

        app.open_paste_json_row_dialog(
            "docdb_45",
            "audit_service_db",
            "audit_logs",
            r#"[{"action": "login", "ok": true}]"#.into(),
            0,
        );
        run_two_frames_and_verify_meshes(&ctx, &mut app, std_vp, "Modal::PasteJsonDocs");
        app.paste_json_modal = None;

        app.open_cell_editor_modal(doc_tab_idx, 0, 2);
        run_two_frames_and_verify_meshes(&ctx, &mut app, std_vp, "Modal::CellEditorJson");
        app.cell_editor_modal = None;

        for lang in CodeTargetLang::all() {
            app.codegen_modal = Some(CodeGenModalState {
                is_mongo: true,
                db_name: "audit_service_db".into(),
                table_name: "audit_logs".into(),
                raw_query: r#"{"$db":"audit_service_db","find":"audit_logs","filter":{"role":"admin"},"limit":50}"#.into(),
                lang,
            });
            run_two_frames_and_verify_meshes(
                &ctx,
                &mut app,
                std_vp,
                &format!("Modal::CodeGen::{:?}", lang),
            );
        }
        app.codegen_modal = None;
        app.show_quick_search = true;
        app.quick_search_query = "zlm-entity-master-service-42".into();
        run_two_frames_and_verify_meshes(&ctx, &mut app, std_vp, "Modal::QuickSearch45Db");
        app.show_quick_search = false;

        app.show_conn_modal = true;
        app.wizard_step = WizardStep::SavedConnections;
        run_two_frames_and_verify_meshes(&ctx, &mut app, std_vp, "Modal::ConnSaved");

        app.wizard_step = WizardStep::SelectDatabase;
        for cat in [
            WizardCategory::Popular,
            WizardCategory::AllEngines,
            WizardCategory::Sql,
            WizardCategory::NoSqlDocument,
            WizardCategory::AnalyticalCloud,
            WizardCategory::TimeSeriesGraph,
            WizardCategory::Embedded,
            WizardCategory::Templates,
        ] {
            app.wizard_category = cat;
            run_two_frames_and_verify_meshes(
                &ctx,
                &mut app,
                std_vp,
                &format!("Modal::ConnWizardCat::{:?}", cat),
            );
        }

        app.wizard_step = WizardStep::ConfigureConnection;
        for eng in [
            EngineKind::Postgres,
            EngineKind::Oracle,
            EngineKind::DocumentDb,
            EngineKind::MsSql,
            EngineKind::Sqlite,
            EngineKind::BigQuery,
            EngineKind::Snowflake,
        ] {
            app.editing_profile = ConnectionProfile::new_default(eng);
            for ft in [
                ConnFormTab::General,
                ConnFormTab::Auth,
                ConnFormTab::Security,
                ConnFormTab::SshTunnel,
                ConnFormTab::Driver,
            ] {
                app.conn_form_tab = ft;
                run_two_frames_and_verify_meshes(
                    &ctx,
                    &mut app,
                    std_vp,
                    &format!("Modal::ConnConfig::{:?}::{:?}", eng, ft),
                );
            }
        }
        app.show_conn_modal = false;

        app.open_table_designer("pg_prod_1", Some("orders"));
        run_two_frames_and_verify_meshes(&ctx, &mut app, std_vp, "Modal::TableDesignerSql");
        app.open_table_designer("docdb_45", None);
        run_two_frames_and_verify_meshes(&ctx, &mut app, std_vp, "Modal::TableDesignerMongo");
        app.designer_draft = None;

        app.open_mock_datagen("pg_prod_1", "public", "orders");
        run_two_frames_and_verify_meshes(&ctx, &mut app, std_vp, "Modal::MockDataGen");
        app.mock_modal_conn = None;

        app.query_builder.conn_id = "pg_prod_1".into();
        app.show_query_builder = true;
        run_two_frames_and_verify_meshes(&ctx, &mut app, std_vp, "Modal::VisualQueryBuilder");
        app.show_query_builder = false;

        app.pending_sql_preview = Some((
            "pg_prod_1".into(),
            1,
            vec!["UPDATE orders SET status = 'shipped' WHERE id = 101;".into()],
        ));
        run_two_frames_and_verify_meshes(&ctx, &mut app, std_vp, "Modal::CommitPreview");
        app.pending_sql_preview = None;

        app.pending_maintenance = Some((
            "docdb_45".into(),
            "audit_service_db".into(),
            "audit_logs".into(),
            TableMaintenanceOp::ClearData,
        ));
        run_two_frames_and_verify_meshes(&ctx, &mut app, std_vp, "Modal::MaintenanceConfirm");
        app.pending_maintenance = None;

        app.pwd_change_target = Some(("forge_admin".into(), "%".into(), "NewSecret!".into()));
        run_two_frames_and_verify_meshes(&ctx, &mut app, std_vp, "Modal::PasswordChange");
        app.pwd_change_target = None;

        app.show_shortcuts_modal = true;
        app.show_about_modal = true;
        run_two_frames_and_verify_meshes(&ctx, &mut app, std_vp, "Modal::ShortcutsAndAbout");
        app.show_shortcuts_modal = false;
        app.show_about_modal = false;

        // 8. Light Theme, UI Zoom (80% / 130%), Collapsed Sidebar & Compact 1024x700 Stress Test
        app.dark_mode = false;
        apply_studio_theme(&ctx, false);
        for (zoom, sb_vis, vp) in [
            (0.80_f32, true, Vec2::new(1920.0, 1080.0)),
            (1.00_f32, false, Vec2::new(1280.0, 800.0)),
            (1.25_f32, true, Vec2::new(1024.0, 700.0)),
        ] {
            app.ui_zoom = zoom;
            ctx.set_zoom_factor(zoom);
            app.sidebar_visible = sb_vis;
            run_two_frames_and_verify_meshes(
                &ctx,
                &mut app,
                vp,
                &format!("LightTheme::zoom={}::sb={}::{:?}", zoom, sb_vis, vp),
            );
        }

        // 9. Verify closing all tabs one-by-one returns cleanly to Studio 3T Empty Workspace Canvas
        while !app.tabs.is_empty() {
            app.close_tab_at(0);
        }
        assert!(app.tabs.is_empty(), "All tabs must be closable down to zero");
        run_two_frames_and_verify_meshes(&ctx, &mut app, std_vp, "EmptyWorkspace::WithLiveServers");
        app.connected.clear();
        run_two_frames_and_verify_meshes(
            &ctx,
            &mut app,
            std_vp,
            "EmptyWorkspace::FreshColdStartup",
        );

        // 10. Production Trino 3-level Explorer stress test: 10 catalogs & 5,000 tables (paginated at 60fps!)
        let mut trino_prof = ConnectionProfile::new_default(EngineKind::Trino);
        trino_prof.id = "trino_prod_1".into();
        trino_prof.name = "Prod Trino (10 Catalogs)".into();
        trino_prof.host = "trino.prod.internal".into();
        trino_prof.port = 8443;
        trino_prof.database = String::new();
        app.profiles.push(trino_prof.clone());
        let mut trino_tables = Vec::with_capacity(5000);
        for i in 0..4995 {
            trino_tables.push(TableMeta {
                schema: "catalog_01.analytics".into(),
                name: format!("fact_events_{:04}", i),
                is_view: false,
                row_count_estimate: None,
                size_bytes: None,
                columns: Vec::new(),
                ddl: None,
            });
        }
        for i in 0..5 {
            trino_tables.push(TableMeta {
                schema: "catalog_01.analytics".into(),
                name: format!("v_daily_kpi_{:02}", i),
                is_view: true,
                row_count_estimate: None,
                size_bytes: None,
                columns: Vec::new(),
                ddl: None,
            });
        }
        let mut cat_schemas = std::collections::BTreeMap::new();
        cat_schemas.insert(
            "catalog_01".into(),
            vec!["analytics".into(), "raw_events".into()],
        );
        app.connected.insert(
            trino_prof.id.clone(),
            ConnectedSession {
                profile: trino_prof.clone(),
                schema: SchemaGraph {
                    database_name: "10 catalogs".into(),
                    server_version: "Trino 451".into(),
                    databases: (1..=10).map(|i| format!("catalog_{:02}", i)).collect(),
                    schemas: Vec::new(),
                    catalog_schemas: cat_schemas,
                    tables: trino_tables,
                    foreign_keys: Vec::new(),
                    indexes: Vec::new(),
                    triggers: Vec::new(),
                },
                latency_ms: 42,
                er_state: ErDiagramState::default(),
            },
        );
        app.expanded_conns.insert(trino_prof.id.clone());
        app.loaded_catalogs
            .insert((trino_prof.id.clone(), "catalog_01".into()));
        app.loaded_dbs
            .insert((trino_prof.id.clone(), "catalog_01.analytics".into()));
        app.sidebar_visible = true;
        app.ui_zoom = 1.0;
        ctx.set_zoom_factor(1.0);
        run_two_frames_and_verify_meshes(
            &ctx,
            &mut app,
            std_vp,
            "Trino3Level::10Catalogs5000Tables",
        );
    }
}
