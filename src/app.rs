// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::charts::{render_column_profiler, render_result_charts, ChartConfig};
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
use crate::db::sqlite::create_sample_database;
use crate::db::transfer::build_maintenance_sql;
use crate::db::{spawn_db_worker, DbCommand, DbEvent, QueryCancelHub};
use crate::doc_viewer::{render_document_explorer, DocViewerState};
use crate::er_diagram::{ErDiagramAction, ErDiagramState};
use crate::export::{to_csv, to_json, to_markdown, to_sql_inserts};
use crate::filter_bar::{build_visual_where_sql, FilterOp, VisualFilterRule};
use crate::icons::{paint_chevron, ui_app_logo, ui_engine_icon, EngineIconKind};
use crate::models::{
    AuthMode, BackupFormat, BackupReport, BackupSpec, CellValue, ConnectionProfile, DataDiffReport,
    DataDiffStatus, DataTransferSpec, DbUserInfo, DesignerColumn, DesignerFk, DesignerIndex,
    DesignerMode, DiffKind, EngineKind, EnvironmentTag, FavoriteQuery, FileImportSpec,
    MainScreenMode, MockColumnRule, MockGenReport, MockGenSpec, MockGeneratorKind,
    QueryHistoryEntry, QueryResult, RestoreReport, RestoreSpec, ResultViewTab, RightDrawerTab,
    SavedTabState, SavedTransferJob, SavedWorkspaceState, SchemaDiffReport, SchemaGraph,
    ServerMonitorSnapshot, SqlSnippet, SslMode, TableDesignerDraft, TableMaintenanceOp,
    TransferReport, TransferWriteMode, UserManageOp, UserPrivilegePreset,
};
use crate::query_builder::{
    extract_sql_parameters, substitute_sql_parameters, QbCondition, QbSelectColumn,
    QueryBuilderState,
};
use crate::sql_editor::{
    autocomplete_suggestions, default_snippets, format_sql, highlight_sql,
};
use crate::theme::{
    accent_button, apply_studio_theme, card_frame, configure_studio_fonts, pill_badge, tile_frame,
    StudioPalette,
};
use egui::{
    Align, Color32, Context, CornerRadius, Layout, Margin, RichText, ScrollArea, Sense, Stroke, Ui,
    Vec2,
};
use egui_extras::{Column, TableBuilder};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::mpsc::{Receiver, Sender};

#[derive(Debug, Clone, PartialEq, Eq)]
enum TabKind {
    SqlScript,
    TableBrowser {
        schema: String,
        table: String,
        where_clause: String,
        use_raw_where: bool,
        filter_rules: Vec<VisualFilterRule>,
        row_limit: usize,
        active_subtab: TableBrowserSubTab,
    },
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
    ) -> Self {
        let mut tab = Self::new_sql(id, conn_id, table.clone(), sql);
        tab.kind = TabKind::TableBrowser {
            schema,
            table,
            where_clause: raw_where,
            use_raw_where: false,
            filter_rules: initial_rules,
            row_limit: 200,
            active_subtab: subtab,
        };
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

pub struct DataAnvilApp {
    cmd_tx: Sender<DbCommand>,
    evt_rx: Receiver<DbEvent>,
    cancel_hub: QueryCancelHub,
    global_query_timeout_secs: u64,
    oauth_running: bool,
    show_about_modal: bool,
    show_shortcuts_modal: bool,
    favorites: Vec<FavoriteQuery>,
    import_preview_lines: Vec<String>,

    // Theme & Option A Fluent Studio Layout
    dark_mode: bool,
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
    focused_conn_id: Option<String>,
    expanded_conns: HashSet<String>,
    explorer_filter: String,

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

    // Live Server Monitor & Session Manager State
    monitor_conn_id: String,
    monitor_snapshot: Option<ServerMonitorSnapshot>,
    monitor_loading: bool,
    monitor_error: Option<String>,
    monitor_auto_refresh: bool,
    monitor_last_poll: f64,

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
        apply_studio_theme(&cc.egui_ctx, dark_mode);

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

        let first_id = initial_conn
            .as_ref()
            .map(|p| p.id.clone())
            .unwrap_or_default();

        let starter_sql = "-- DataAnvil Studio — Press Ctrl+Enter to run, Esc to cancel, Ctrl+K to jump to any table or index\nSELECT category, orders_count, units_sold, net_revenue\nFROM v_category_revenue\nORDER BY net_revenue DESC;";

        let editing_profile = profiles
            .first()
            .cloned()
            .unwrap_or_else(|| ConnectionProfile::new_default(EngineKind::Postgres));

        // Restore persisted SQL tabs (if any) from previous session
        let mut restored_tabs: Vec<WorkspaceTab> = Vec::new();
        let mut next_tab_id: u64 = 1;
        for st in &saved_ws.tabs {
            let cid = if profiles.iter().any(|p| p.id == st.conn_id) {
                st.conn_id.clone()
            } else {
                first_id.clone()
            };
            restored_tabs.push(WorkspaceTab::new_sql(
                next_tab_id,
                cid,
                st.title.clone(),
                st.sql.clone(),
            ));
            next_tab_id += 1;
        }
        if restored_tabs.is_empty() {
            restored_tabs.push(WorkspaceTab::new_sql(
                next_tab_id,
                first_id,
                "Analytics.sql".into(),
                starter_sql.into(),
            ));
            next_tab_id += 1;
        }
        let active_tab_idx = saved_ws
            .active_tab_index
            .min(restored_tabs.len().saturating_sub(1));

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

        let mut app = Self {
            cmd_tx,
            evt_rx,
            cancel_hub,
            global_query_timeout_secs: saved_ws.global_query_timeout_secs,
            oauth_running: false,
            show_about_modal: false,
            show_shortcuts_modal: false,
            favorites: saved_ws.favorites,
            import_preview_lines: Vec::new(),
            dark_mode,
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
            focused_conn_id: initial_conn.as_ref().map(|p| p.id.clone()),
            expanded_conns: HashSet::new(),
            explorer_filter: String::new(),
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
            monitor_conn_id: String::new(),
            monitor_snapshot: None,
            monitor_loading: false,
            monitor_error: None,
            monitor_auto_refresh: false,
            monitor_last_poll: 0.0,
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
        };

        if let Some(p) = initial_conn {
            app.connect_profile(p);
        }
        app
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
            format!(
                "SELECT *\nFROM {}{}\nFETCH FIRST {} ROWS ONLY;",
                qualified, where_sql, limit
            )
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
                if let TabKind::TableBrowser { active_subtab, .. } =
                    &mut self.tabs[existing_idx].kind
                {
                    *active_subtab = subtab;
                }
                self.screen_mode = MainScreenMode::Workbench;
                if subtab == TableBrowserSubTab::Data && self.tabs[existing_idx].result.is_none() {
                    self.run_active_tab_query();
                }
                return;
            }
        }

        let sql = self.build_table_browse_sql(&conn_id, &schema, &table, &where_sql, 200);
        let _ = self.cmd_tx.send(DbCommand::LoadTableStats {
            conn_id: conn_id.clone(),
            schema: schema.clone(),
            table: table.clone(),
        });
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(WorkspaceTab::new_table(
            id, conn_id, schema, table, sql, subtab, rules, where_sql,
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
                } => {
                    let profile = *profile;
                    let conn_id = profile.id.clone();
                    self.connecting_ids.remove(&conn_id);
                    self.conn_errors.remove(&conn_id);
                    self.loaded_dbs.retain(|(c, _)| c != &conn_id);
                    self.loading_dbs.retain(|(c, _)| c != &conn_id);
                    for tbl in &schema.tables {
                        if !tbl.schema.is_empty() {
                            self.loaded_dbs.insert((conn_id.clone(), tbl.schema.clone()));
                        }
                    }
                    if schema.databases.len() <= 5 {
                        for d in &schema.databases {
                            self.loaded_dbs.insert((conn_id.clone(), d.clone()));
                        }
                    }
                    let is_sample = profile.name.contains("Sample E-Commerce");
                    self.status_toast = Some((
                        format!(
                            "Connected: {} ({}) in {} ms — {} tables, {} indexes",
                            profile.name,
                            schema.server_version,
                            latency_ms,
                            schema.tables.len(),
                            schema.indexes.len()
                        ),
                        false,
                    ));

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
                    for tbl in &schema.tables {
                        if !tbl.schema.is_empty() {
                            self.loaded_dbs.insert((conn_id.clone(), tbl.schema.clone()));
                        }
                    }
                    if schema.databases.len() <= 5 {
                        for d in &schema.databases {
                            self.loaded_dbs.insert((conn_id.clone(), d.clone()));
                        }
                    }
                    if let Some(sess) = self.connected.get_mut(&conn_id) {
                        sess.schema = schema;
                        sess.er_state.auto_layout(&sess.schema);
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
            }
        }
    }

    // ==================== 1. MODERN TOP MENU BAR & WORKSPACE NAVIGATION ====================

    fn switch_screen_mode(&mut self, mode: MainScreenMode) {
        self.screen_mode = mode;
        if mode == MainScreenMode::UserManagement {
            let target_cid = self
                .focused_conn_id
                .clone()
                .or_else(|| self.connected.keys().next().cloned())
                .unwrap_or_default();
            if !target_cid.is_empty() {
                self.user_mgmt_conn = target_cid.clone();
                self.users_loading = true;
                self.users_error = None;
                let _ = self.cmd_tx.send(DbCommand::ListUsers {
                    conn_id: target_cid,
                });
            }
        } else if mode == MainScreenMode::ServerMonitor {
            let target_cid = self
                .focused_conn_id
                .clone()
                .or_else(|| self.connected.keys().next().cloned())
                .unwrap_or_default();
            if !target_cid.is_empty() {
                self.monitor_conn_id = target_cid.clone();
                self.monitor_loading = true;
                self.monitor_error = None;
                let _ = self.cmd_tx.send(DbCommand::LoadServerMonitor {
                    conn_id: target_cid,
                });
            }
        }
    }

    fn render_top_bar(&mut self, ctx: &Context, p: &StudioPalette) {
        let mut toggle_ro_conn: Option<(String, bool)> = None;
        let mut focus_conn: Option<String> = None;
        let mut switch_mode: Option<MainScreenMode> = None;
        let mut open_new_sql = false;
        let mut open_new_table = false;
        let mut open_qb = false;

        // Tier 1: Clean Native Desktop Menu Bar (File | Database | Tools | View + Right Utilities)
        egui::TopBottomPanel::top("studio_menu_bar")
            .frame(
                egui::Frame::NONE
                    .fill(p.sidebar_bg)
                    .stroke(Stroke::new(1.0_f32, p.card_border))
                    .inner_margin(Margin::symmetric(10, 4)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    // Brand Mark (Forged DataAnvil Logo)
                    ui_app_logo(ui, 22.0);
                    ui.label(
                        RichText::new("DataAnvil")
                            .size(13.0)
                            .strong()
                            .color(p.text_primary),
                    );
                    ui.separator();

                    egui::menu::bar(ui, |ui| {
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
                            if ui.button("New SQL Script (Ctrl+T)").clicked() {
                                open_new_sql = true;
                                ui.close_menu();
                            }
                            if ui.button("Save Active SQL Script... (Ctrl+S)").clicked() {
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
                            if ui.button("Workbench (Tables & SQL)").clicked() {
                                switch_mode = Some(MainScreenMode::Workbench);
                                ui.close_menu();
                            }
                            if ui.button("Connections Hub").clicked() {
                                switch_mode = Some(MainScreenMode::ConnectionsHub);
                                ui.close_menu();
                            }
                            ui.separator();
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
                            if ui.button("About DataAnvil v1.0.0...").clicked() {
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

                    // Right-side utility controls on Menu Bar
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let theme_txt = if self.dark_mode { "☀ Light" } else { "☾ Dark" };
                        if ui
                            .small_button(theme_txt)
                            .on_hover_text("Toggle Dark / Light Theme")
                            .clicked()
                        {
                            self.dark_mode = !self.dark_mode;
                            apply_studio_theme(ctx, self.dark_mode);
                            self.persist_workspace();
                        }

                        let insp_btn = egui::Button::new(
                            RichText::new("Inspector")
                                .size(11.5)
                                .color(if self.show_right_drawer {
                                    Color32::WHITE
                                } else {
                                    p.text_primary
                                }),
                        )
                        .fill(if self.show_right_drawer {
                            p.accent_solid
                        } else {
                            p.btn_bg
                        })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if self.show_right_drawer {
                                p.accent
                            } else {
                                p.btn_border
                            },
                        ))
                        .corner_radius(CornerRadius::same(5));
                        if ui
                            .add(insp_btn)
                            .on_hover_text("Toggle Row Details / Snippets / Query History panel")
                            .clicked()
                        {
                            self.show_right_drawer = !self.show_right_drawer;
                        }

                        if ui
                            .small_button("Search (Ctrl+K)")
                            .on_hover_text("Quickly jump to any table, view, column, or index")
                            .clicked()
                        {
                            self.show_quick_search = true;
                            self.quick_search_query.clear();
                        }

                        if ui.small_button("+ SQL").clicked() {
                            open_new_sql = true;
                        }
                        if ui.small_button("+ Connect").clicked() {
                            self.open_saved_connections_modal();
                        }
                    });
                });
            });

        // Tier 2: Horizontal Workspace Navigation Tabs + Active Connection Context Pill
        egui::TopBottomPanel::top("studio_top_bar")
            .frame(
                egui::Frame::NONE
                    .fill(p.chrome_bg)
                    .stroke(Stroke::new(1.2_f32, p.card_border))
                    .inner_margin(Margin::symmetric(12, 6)),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    // Full-label horizontal navigation tabs (replaces the cramped vertical text rail!)
                    let nav_tabs = [
                        (MainScreenMode::Workbench, "Workbench"),
                        (MainScreenMode::ConnectionsHub, "Connections"),
                        (MainScreenMode::ErDiagram, "ER Diagram"),
                        (MainScreenMode::DataTransfer, "Data Transfer"),
                        (MainScreenMode::SchemaDiff, "Schema Diff"),
                        (MainScreenMode::ServerMonitor, "Monitor"),
                        (MainScreenMode::UserManagement, "Users"),
                    ];
                    for (mode, label) in nav_tabs {
                        let active = self.screen_mode == mode;
                        let btn = egui::Button::new(
                            RichText::new(label)
                                .size(12.0)
                                .strong()
                                .color(if active { Color32::WHITE } else { p.text_primary }),
                        )
                        .fill(if active { p.accent_solid } else { p.btn_bg })
                        .stroke(Stroke::new(
                            if active { 1.4_f32 } else { 1.0_f32 },
                            if active { p.accent } else { p.btn_border },
                        ))
                        .corner_radius(CornerRadius::same(6));
                        if ui.add(btn).clicked() {
                            switch_mode = Some(mode);
                        }
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(sess) = self.focused_session() {
                            let ro = sess.profile.read_only;
                            let ro_lbl = if ro { "READ-ONLY" } else { "Read/Write" };
                            let btn = if ro {
                                ui.add(
                                    egui::Button::new(
                                        RichText::new(ro_lbl).size(11.0).strong().color(p.warning),
                                    )
                                    .fill(p.warning_soft)
                                    .stroke(Stroke::new(1.2_f32, p.warning)),
                                )
                            } else {
                                ui.small_button(ro_lbl)
                            };
                            if btn
                                .on_hover_text("Toggle client-side Read-Only Guard")
                                .clicked()
                            {
                                toggle_ro_conn = Some((sess.profile.id.clone(), !ro));
                            }
                            let (eb, ef) = p.env_colors(sess.profile.environment);
                            pill_badge(ui, sess.profile.environment.label(), eb, ef);

                            // Compact Color-Coded Active Connection Pill with Switcher
                            let env_banner_bg = match sess.profile.environment {
                                EnvironmentTag::Local => Color32::from_rgb(16, 128, 72),
                                EnvironmentTag::Development => Color32::from_rgb(2, 114, 178),
                                EnvironmentTag::Staging => Color32::from_rgb(180, 96, 12),
                                EnvironmentTag::Production => Color32::from_rgb(185, 32, 42),
                            };
                            let banner_txt = format!(
                                "{} · {}",
                                sess.profile.name, sess.schema.database_name
                            );
                            egui::Frame::NONE
                                .fill(env_banner_bg)
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(Margin::symmetric(8, 3))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui_engine_icon(
                                            ui,
                                            EngineIconKind::from(sess.profile.engine),
                                            15.0,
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
                                            },
                                        );
                                    });
                                });
                        } else {
                            pill_badge(ui, "No Active Connection", p.subtle_bg, p.text_muted);
                        }
                    });
                });
            });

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

    // ==================== 3. COMPACT DBEAVER-STYLE LEFT CONNECTIONS TREE ====================

    fn render_persistent_left_panel(&mut self, ctx: &Context, p: &StudioPalette) {
        let mut connect_prof: Option<ConnectionProfile> = None;
        let mut disconnect_id: Option<String> = None;
        let mut refresh_id: Option<String> = None;
        let mut edit_prof: Option<ConnectionProfile> = None;
        let mut dup_prof: Option<ConnectionProfile> = None;
        let mut del_id: Option<String> = None;
        let mut open_new_sql_for: Option<String> = None;
        let mut open_table: Option<(String, String, String, TableBrowserSubTab)> = None;
        let mut open_er_for: Option<String> = None;
        let mut copy_table_req: Option<(String, String, String)> = None;
        let mut maint_req: Option<(String, String, String, TableMaintenanceOp)> = None;
        let mut design_table_req: Option<(String, Option<String>)> = None;
        let mut mock_data_req: Option<(String, String, String)> = None;
        let mut open_monitor_for: Option<String> = None;
        let mut open_new_conn = false;

        let active_table_key: Option<(String, String)> =
            self.tabs.get(self.active_tab_idx).and_then(|t| match &t.kind {
                TabKind::TableBrowser { table, .. } => Some((t.conn_id.clone(), table.clone())),
                _ => None,
            });

        egui::SidePanel::left("persistent_db_objects")
            .resizable(true)
            .default_width(275.0)
            .min_width(225.0)
            .max_width(450.0)
            .frame(
                egui::Frame::NONE
                    .fill(p.sidebar_bg)
                    .stroke(Stroke::new(1.2_f32, p.card_border))
                    .inner_margin(Margin::same(8)),
            )
            .show(ctx, |ui| {
                // DBeaver-style Connections tree header
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "CONNECTIONS ({}/{})",
                            self.connected.len(),
                            self.profiles.len()
                        ))
                        .size(11.0)
                        .strong()
                        .color(p.text_muted),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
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
                        .hint_text("Filter connections or tables...")
                        .desired_width(ui.available_width()),
                );
                ui.add_space(6.0);

                let filter = self.explorer_filter.trim().to_lowercase();
                let mut ordered_profiles = self.profiles.clone();
                ordered_profiles.sort_by(|a, b| {
                    let fa = a.folder.trim().to_lowercase();
                    let fb = b.folder.trim().to_lowercase();
                    let conn_a = !self.connected.contains_key(&a.id);
                    let conn_b = !self.connected.contains_key(&b.id);
                    fa.cmp(&fb)
                        .then_with(|| conn_a.cmp(&conn_b))
                        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                });

                ScrollArea::vertical()
                    .id_salt("always_visible_conn_tree")
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let mut last_folder: Option<String> = None;
                        for prof in &ordered_profiles {
                            let cid = &prof.id;
                            let is_connected = self.connected.contains_key(cid);
                            let is_connecting = self.connecting_ids.contains(cid);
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
                                        if ui.button("New SQL Script").clicked() {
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
                                        if ui.button("Live Server Monitor").clicked() {
                                            open_monitor_for = Some(cid.clone());
                                            ui.close_menu();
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

                            // Clean Flat Indented Object Tree with crisp high-contrast drill-down chevrons
                            if is_connected && is_expanded {
                                if let Some(sess) = self.connected.get(cid) {
                                    ui.indent(("conn_indent", cid), |ui| {
                                        let tables_only: Vec<_> = sess
                                            .schema
                                            .tables
                                            .iter()
                                            .filter(|t| !t.is_view)
                                            .collect();
                                        let views_only: Vec<_> = sess
                                            .schema
                                            .tables
                                            .iter()
                                            .filter(|t| t.is_view)
                                            .collect();

                                        let chev_main = p.text_primary;
                                        let chev_sub = p.text_secondary;
                                        let chev_accent = p.accent;

                                        // Group by database/schema when connecting to multi-database servers
                                        // (MongoDB, AWS DocumentDB, ClickHouse, MySQL multi-DB, BigQuery, Trino, Cassandra, etc.)
                                        let mut db_groups: std::collections::BTreeMap<String, Vec<&crate::models::TableMeta>> =
                                            std::collections::BTreeMap::new();
                                        for tbl in &tables_only {
                                            db_groups.entry(tbl.schema.clone()).or_default().push(*tbl);
                                        }
                                        if prof.engine.is_mongo_wire()
                                            || (prof.engine.is_mysql_wire()
                                                && prof.database.trim().is_empty())
                                            || matches!(
                                                prof.engine,
                                                EngineKind::BigQuery
                                                    | EngineKind::InfluxDb
                                                    | EngineKind::Cassandra
                                                    | EngineKind::ClickHouse
                                                    | EngineKind::Trino
                                            )
                                        {
                                            for db_n in &sess.schema.databases {
                                                db_groups.entry(db_n.clone()).or_default();
                                            }
                                        }
                                        let show_grouped_by_db = db_groups.len() > 1
                                            || ((prof.engine.is_mongo_wire()
                                                || (prof.engine.is_mysql_wire()
                                                    && prof.database.trim().is_empty()))
                                                && !db_groups.is_empty());

                                        // Tables or Collections (for Document Stores!)
                                        let tbl_folder_label = if show_grouped_by_db {
                                            format!(
                                                "Databases ({}) · {} {}",
                                                db_groups.len(),
                                                tables_only.len(),
                                                if prof.engine.is_document_store() {
                                                    "collections"
                                                } else {
                                                    "tables"
                                                }
                                            )
                                        } else if prof.engine.is_document_store() {
                                            format!("Collections ({})", tables_only.len())
                                        } else {
                                            format!("Tables ({})", tables_only.len())
                                        };
                                        egui::CollapsingHeader::new(
                                            RichText::new(tbl_folder_label)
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
                                            let render_table_list =
                                                |ui: &mut Ui,
                                                 list: &[&crate::models::TableMeta],
                                                 open_table: &mut Option<(String, String, String, TableBrowserSubTab)>,
                                                 design_table_req: &mut Option<(String, Option<String>)>,
                                                 mock_data_req: &mut Option<(String, String, String)>,
                                                 copy_table_req: &mut Option<(String, String, String)>,
                                                 maint_req: &mut Option<(String, String, String, TableMaintenanceOp)>| {
                                                    for tbl in list {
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

                                                        let matches = filter.is_empty()
                                                            || prof.name.to_lowercase().contains(&filter)
                                                            || tbl.schema.to_lowercase().contains(&filter)
                                                            || tbl.name.to_lowercase().contains(&filter)
                                                            || tbl.columns.iter().any(|c| {
                                                                c.name.to_lowercase().contains(&filter)
                                                            })
                                                            || tbl_idxs.iter().any(|ix| {
                                                                ix.name.to_lowercase().contains(&filter)
                                                            });
                                                        if !matches {
                                                            continue;
                                                        }

                                                        let is_sel = active_table_key
                                                            .as_ref()
                                                            .is_some_and(|(ac, at)| {
                                                                ac == cid
                                                                    && at.eq_ignore_ascii_case(&tbl.name)
                                                            });

                                                        let row_frame = egui::Frame::NONE
                                                            .fill(if is_sel {
                                                                p.accent_soft
                                                            } else {
                                                                Color32::TRANSPARENT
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
                                                            let hdr = egui::CollapsingHeader::new(
                                                                RichText::new(format!(
                                                                    "{}{}",
                                                                    tbl.name, stats_s
                                                                ))
                                                                .size(11.5)
                                                                .color(if is_sel {
                                                                    p.accent
                                                                } else {
                                                                    p.text_primary
                                                                }),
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
                                                            .id_salt(("trow", cid, &qkey))
                                                            .default_open(false)
                                                            .show(ui, |ui| {
                                                                egui::CollapsingHeader::new(
                                                                    RichText::new(format!(
                                                                        "Columns ({})",
                                                                        tbl.columns.len()
                                                                    ))
                                                                    .size(11.0)
                                                                    .color(p.text_secondary),
                                                                )
                                                                .id_salt(("tc", cid, &qkey))
                                                                .default_open(false)
                                                                .show(ui, |ui| {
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
                                                                });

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
                                                            }
                                                            hdr.header_response.context_menu(|ui| {
                                                                if ui.button("Open Data").clicked() {
                                                                    *open_table = Some((
                                                                        cid.clone(),
                                                                        tbl.schema.clone(),
                                                                        tbl.name.clone(),
                                                                        TableBrowserSubTab::Data,
                                                                    ));
                                                                    ui.close_menu();
                                                                }
                                                                if ui.button("View Columns").clicked() {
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
                                                                if ui.button("View DDL").clicked() {
                                                                    *open_table = Some((
                                                                        cid.clone(),
                                                                        tbl.schema.clone(),
                                                                        tbl.name.clone(),
                                                                        TableBrowserSubTab::Ddl,
                                                                    ));
                                                                    ui.close_menu();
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
                                                                if ui.button("Copy / Transfer Table...").clicked() {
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
                                                };

                                            if show_grouped_by_db {
                                                let mut lazy_load_db: Option<String> = None;
                                                for (db_key, grp_tables) in &db_groups {
                                                    let supports_lazy_db = prof.engine.is_mongo_wire()
                                                        || (prof.engine.is_mysql_wire()
                                                            && prof.database.trim().is_empty());
                                                    let is_db_loaded = !supports_lazy_db
                                                        || !grp_tables.is_empty()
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
                                                    } else {
                                                        format!("{} ({})", db_key, grp_tables.len())
                                                    };
                                                    let db_matches = filter.is_empty()
                                                        || db_key.to_lowercase().contains(&filter)
                                                        || grp_tables.iter().any(|t| {
                                                            t.name.to_lowercase().contains(&filter)
                                                        });
                                                    if !db_matches {
                                                        continue;
                                                    }
                                                    egui::CollapsingHeader::new(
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
                                                                lazy_load_db = Some(db_key.clone());
                                                            }
                                                            ui.horizontal(|ui| {
                                                                ui.spinner();
                                                                ui.label(
                                                                    RichText::new(if prof.engine.is_document_store() {
                                                                        "Loading collections..."
                                                                    } else {
                                                                        "Loading tables..."
                                                                    })
                                                                    .italics()
                                                                    .size(10.5)
                                                                    .color(p.text_muted),
                                                                );
                                                            });
                                                        } else if grp_tables.is_empty() {
                                                            ui.label(
                                                                RichText::new("(empty database)")
                                                                    .italics()
                                                                    .size(10.5)
                                                                    .color(p.text_muted),
                                                            );
                                                        } else {
                                                            render_table_list(
                                                                ui,
                                                                grp_tables,
                                                                &mut open_table,
                                                                &mut design_table_req,
                                                                &mut mock_data_req,
                                                                &mut copy_table_req,
                                                                &mut maint_req,
                                                            );
                                                        }
                                                    });
                                                }
                                                if let Some(db_to_load) = lazy_load_db {
                                                    self.loading_dbs.insert((cid.clone(), db_to_load.clone()));
                                                    let _ = self.cmd_tx.send(DbCommand::LoadDatabaseObjects {
                                                        conn_id: cid.clone(),
                                                        database: db_to_load,
                                                    });
                                                }
                                            } else {
                                                render_table_list(
                                                    ui,
                                                    &tables_only,
                                                    &mut open_table,
                                                    &mut design_table_req,
                                                    &mut mock_data_req,
                                                    &mut copy_table_req,
                                                    &mut maint_req,
                                                );
                                            }
                                        });

                                        // Show other discovered databases on the server when not already grouped
                                        if !show_grouped_by_db && sess.schema.databases.len() > 1 {
                                            egui::CollapsingHeader::new(
                                                RichText::new(format!(
                                                    "Server Databases ({})",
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
                                                    if resp.hovered() { chev_accent } else { chev_sub },
                                                );
                                            })
                                            .id_salt(("dg_srvdbs", cid))
                                            .default_open(false)
                                            .show(ui, |ui| {
                                                for db_name in &sess.schema.databases {
                                                    let is_cur = db_name
                                                        .eq_ignore_ascii_case(&sess.schema.database_name);
                                                    ui.label(
                                                        RichText::new(if is_cur {
                                                            format!("● {}", db_name)
                                                        } else {
                                                            format!("  {}", db_name)
                                                        })
                                                        .size(11.0)
                                                        .color(if is_cur {
                                                            p.accent
                                                        } else {
                                                            p.text_secondary
                                                        }),
                                                    );
                                                }
                                            });
                                        }

                                        // Views
                                        if !views_only.is_empty() {
                                            egui::CollapsingHeader::new(
                                                RichText::new(format!(
                                                    "Views ({})",
                                                    views_only.len()
                                                ))
                                                .strong()
                                                .size(11.5)
                                                .color(p.purple),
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
                                            .id_salt(("dg_views", cid))
                                            .default_open(false)
                                            .show(ui, |ui| {
                                                for vw in &views_only {
                                                    if !filter.is_empty()
                                                        && !prof.name.to_lowercase().contains(&filter)
                                                        && !vw.name.to_lowercase().contains(&filter)
                                                    {
                                                        continue;
                                                    }
                                                    if ui
                                                        .add(
                                                            egui::Label::new(
                                                                RichText::new(&vw.name)
                                                                    .size(11.5)
                                                                    .color(p.purple),
                                                            )
                                                            .truncate()
                                                            .sense(Sense::click()),
                                                        )
                                                        .clicked()
                                                    {
                                                        open_table = Some((
                                                            cid.clone(),
                                                            vw.schema.clone(),
                                                            vw.name.clone(),
                                                            TableBrowserSubTab::Data,
                                                        ));
                                                    }
                                                }
                                            });
                                        }

                                        // Table Triggers (Indexes are shown under their owning table/collection)
                                        if !sess.schema.triggers.is_empty() {
                                            egui::CollapsingHeader::new(
                                                RichText::new(format!(
                                                    "Table Triggers ({})",
                                                    sess.schema.triggers.len()
                                                ))
                                                .strong()
                                                .size(11.5)
                                                .color(p.purple),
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
                                            .id_salt(("dg_all_trig", cid))
                                            .default_open(false)
                                            .show(ui, |ui| {
                                                for tr in &sess.schema.triggers {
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
                                    });
                                }
                            }
                        }
                    });
            });

        if open_new_conn {
            self.open_new_connection_wizard();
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
        if let Some((cid, schema, table, subtab)) = open_table {
            self.open_table_browser(cid, schema, table, subtab);
        }
        if let Some(cid) = open_er_for {
            self.focused_conn_id = Some(cid);
            self.screen_mode = MainScreenMode::ErDiagram;
        }
        if let Some((cid, schema, table)) = copy_table_req {
            self.transfer_subtab = TransferSubTab::DbCopy;
            self.transfer_src_conn = cid.clone();
            if self.transfer_dst_conn.is_empty() {
                self.transfer_dst_conn = cid;
            }
            self.transfer_selected_tables.clear();
            self.transfer_selected_tables.insert((schema, table));
            self.screen_mode = MainScreenMode::DataTransfer;
        }
        if let Some((cid, tbl_opt)) = design_table_req {
            self.open_table_designer(&cid, tbl_opt.as_deref());
        }
        if let Some((cid, schema, table)) = mock_data_req {
            self.open_mock_datagen(&cid, &schema, &table);
        }
        if let Some(cid) = open_monitor_for {
            self.focused_conn_id = Some(cid.clone());
            self.monitor_conn_id = cid.clone();
            self.monitor_loading = true;
            self.monitor_error = None;
            self.screen_mode = MainScreenMode::ServerMonitor;
            let _ = self
                .cmd_tx
                .send(DbCommand::LoadServerMonitor { conn_id: cid });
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
            ui.horizontal_wrapped(|ui| {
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
                        .column(Column::initial(96.0).at_least(80.0)) // Status
                        .column(Column::initial(220.0).at_least(150.0)) // Name
                        .column(Column::initial(115.0).at_least(85.0)) // Engine
                        .column(Column::remainder().at_least(180.0)) // Endpoint
                        .column(Column::initial(88.0).at_least(70.0)) // Env
                        .column(Column::initial(220.0).at_least(195.0)) // Actions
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
            self.expanded_conns.insert(cid);
            self.screen_mode = MainScreenMode::Workbench;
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

        // Connection-Tagged Document Tab Strip
        let mut close_idx: Option<usize> = None;
        let mut add_sql_tab = false;
        ui.horizontal_wrapped(|ui| {
            for (idx, tab) in self.tabs.iter().enumerate() {
                let selected = idx == self.active_tab_idx;
                let (eng_opt, badge_col) = self
                    .connected
                    .get(&tab.conn_id)
                    .map(|s| {
                        let col = s
                            .profile
                            .tab_color
                            .map(|[r, g, b]| Color32::from_rgb(r, g, b))
                            .unwrap_or_else(|| p.engine_color(s.profile.engine));
                        (Some(s.profile.engine), col)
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
                                (Some(pr.engine), col)
                            })
                    })
                    .unwrap_or((None, p.accent));

                egui::Frame::NONE
                    .fill(if selected { p.card_bg } else { p.subtle_bg })
                    .stroke(Stroke::new(
                        if selected { 1.6_f32 } else { 1.0_f32 },
                        if selected { badge_col } else { p.card_border },
                    ))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if tab.running {
                                ui.spinner();
                            } else if let Some(eng) = eng_opt {
                                ui_engine_icon(ui, EngineIconKind::from(eng), 15.0, false);
                            } else {
                                ui.label(
                                    RichText::new("SQL")
                                        .monospace()
                                        .size(10.0)
                                        .strong()
                                        .color(badge_col),
                                );
                            }
                            if ui
                                .add(
                                    egui::Label::new(
                                        RichText::new(&tab.title)
                                            .size(12.0)
                                            .strong()
                                            .color(if selected {
                                                p.text_primary
                                            } else {
                                                p.text_secondary
                                            }),
                                    )
                                    .sense(Sense::click()),
                                )
                                .clicked()
                            {
                                self.active_tab_idx = idx;
                                self.focused_conn_id = Some(tab.conn_id.clone());
                            }
                            if self.tabs.len() > 1 && ui.small_button("x").clicked() {
                                close_idx = Some(idx);
                            }
                        });
                    });
            }
            if ui.small_button("+ SQL").clicked() {
                add_sql_tab = true;
            }
        });

        if let Some(ci) = close_idx {
            self.tabs.remove(ci);
            if self.active_tab_idx >= self.tabs.len() {
                self.active_tab_idx = self.tabs.len().saturating_sub(1);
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

        let is_table_browser = self
            .tabs
            .get(self.active_tab_idx)
            .is_some_and(|t| matches!(t.kind, TabKind::TableBrowser { .. }));

        if is_table_browser {
            self.render_table_browser_tab(ctx, ui, p);
        } else {
            self.render_sql_script_tab(ctx, ui, p);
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

        // Pinned Top Table Mode Bar (Data | Structure | Index | FKs | DDL | Charts | Profiler | Docs / JSON)
        // Always stays visible at the top with high-contrast tactile buttons!
        tile_frame(p, Some(conn_col))
            .fill(p.chrome_bg)
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui_engine_icon(ui, EngineIconKind::from(engine), 17.0, false);
                    pill_badge(ui, conn_badge, conn_col.gamma_multiply(0.22), conn_col);
                    if let TabKind::TableBrowser { active_subtab, .. } =
                        &mut self.tabs[tab_idx].kind
                    {
                        let col_n = tbl_meta.as_ref().map(|t| t.columns.len()).unwrap_or(0);
                        for (st, lbl) in [
                            (TableBrowserSubTab::Data, "Data".to_string()),
                            (TableBrowserSubTab::Columns, format!("Structure ({})", col_n)),
                            (
                                TableBrowserSubTab::Indexes,
                                format!("Index ({})", tbl_idxs.len()),
                            ),
                            (
                                TableBrowserSubTab::ForeignKeys,
                                format!("FKs ({})", tbl_fks.len()),
                            ),
                            (TableBrowserSubTab::Ddl, "DDL".to_string()),
                            (TableBrowserSubTab::Charts, "Charts".to_string()),
                            (TableBrowserSubTab::Profiler, "Profiler".to_string()),
                            (TableBrowserSubTab::Json, "Docs / JSON".to_string()),
                        ] {
                            let active = *active_subtab == st;
                            let btn = egui::Button::new(
                                RichText::new(lbl)
                                    .size(12.0)
                                    .strong()
                                    .color(if active { Color32::WHITE } else { p.text_primary }),
                            )
                            .fill(if active { p.accent_solid } else { p.btn_bg })
                            .stroke(Stroke::new(
                                if active { 1.5_f32 } else { 1.2_f32 },
                                if active { p.accent } else { p.btn_border },
                            ))
                            .corner_radius(CornerRadius::same(6));
                            if ui.add(btn).clicked() {
                                *active_subtab = st;
                            }
                        }
                    }

                    // Compact O(1) record count & size pill + one-click refresh (NoSQLBooster / DataGrip style)
                    if let Some(tm) = &tbl_meta {
                        let unit = if engine.is_document_store() { "docs" } else { "rows" };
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
                            ui.add_space(4.0);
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
                        ui.menu_button("Tools ▾", |ui| {
                            if ui.button("Design Table / Indexes...").clicked() {
                                self.open_table_designer(&conn_id, Some(&table_name));
                                ui.close_menu();
                            }
                            if ui.button("Generate Mock Data...").clicked() {
                                self.open_mock_datagen(&conn_id, &schema_name, &table_name);
                                ui.close_menu();
                            }
                            if ui.button("Copy / Transfer Table...").clicked() {
                                self.transfer_subtab = TransferSubTab::DbCopy;
                                self.transfer_src_conn = conn_id.clone();
                                if self.transfer_dst_conn.is_empty() {
                                    self.transfer_dst_conn = conn_id.clone();
                                }
                                self.transfer_selected_tables.clear();
                                self.transfer_selected_tables
                                    .insert((schema_name.clone(), table_name.clone()));
                                self.screen_mode = MainScreenMode::DataTransfer;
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
                        if ui.button("Open SQL").clicked() {
                            open_in_sql = Some((
                                format!("{}.sql", table_name),
                                self.tabs[tab_idx].sql.clone(),
                            ));
                        }
                        if ui.button("ER View").clicked() {
                            self.focused_conn_id = Some(conn_id.clone());
                            self.screen_mode = MainScreenMode::ErDiagram;
                            if let Some(sess) = self.connected.get_mut(&conn_id) {
                                let key = if schema_name.is_empty() {
                                    table_name.clone()
                                } else {
                                    format!("{}.{}", schema_name, table_name)
                                };
                                sess.er_state.focus_table(&key, Vec2::new(760.0, 500.0));
                            }
                        }
                    });
                });
            });
        ui.add_space(6.0);

        let subtab = match &self.tabs[tab_idx].kind {
            TabKind::TableBrowser { active_subtab, .. } => *active_subtab,
            _ => subtab,
        };

        // Clean TablePlus/Beekeeper Visual Filter Builder (only on Data subtab)
        if subtab == TableBrowserSubTab::Data {
            let mut apply_filter = false;
            let mut clear_filter = false;
            let mut computed_where = String::new();
            let mut cur_limit = 200usize;
            let tab_id = self.tabs[tab_idx].id;

            if let TabKind::TableBrowser {
                where_clause,
                use_raw_where,
                filter_rules,
                row_limit,
                ..
            } = &mut self.tabs[tab_idx].kind
            {
                tile_frame(p, None)
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        if *use_raw_where {
                            ui.horizontal_wrapped(|ui| {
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
                                        .desired_width((ui.available_width() - 250.0).max(160.0)),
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
                            // TablePlus / Beekeeper stackable visual filter rows!
                            if filter_rules.is_empty() {
                                filter_rules.push(VisualFilterRule::new(
                                    col_names.first().cloned().unwrap_or_default(),
                                ));
                            }
                            let mut remove_idx: Option<usize> = None;
                            let mut add_rule = false;

                            for (r_idx, rule) in filter_rules.iter_mut().enumerate() {
                                ui.horizontal_wrapped(|ui| {
                                    if r_idx == 0 {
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
                                        .width(135.0)
                                        .show_ui(ui, |ui| {
                                            for cn in &col_names {
                                                ui.selectable_value(&mut rule.column, cn.clone(), cn);
                                            }
                                        });
                                    egui::ComboBox::from_id_salt(("fop", tab_id, r_idx))
                                        .selected_text(rule.op.label())
                                        .width(92.0)
                                        .show_ui(ui, |ui| {
                                            for op in FilterOp::all() {
                                                ui.selectable_value(&mut rule.op, op, op.label());
                                            }
                                        });
                                    if rule.op.needs_value() {
                                        let edit = ui.add(
                                            egui::TextEdit::singleline(&mut rule.value)
                                                .hint_text("Enter value...")
                                                .desired_width(175.0),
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
                                                    .width(84.0)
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

            if apply_filter {
                requery_sql = Some(self.build_table_browse_sql(
                    &conn_id,
                    &schema_name,
                    &table_name,
                    &computed_where,
                    cur_limit,
                ));
            }
            ui.add_space(6.0);
        }

        // Main Table Sub-View Area (uses all remaining height cleanly!)
        let content_h = ui.available_height().max(180.0);
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), content_h),
            Layout::top_down(Align::LEFT),
            |ui| match subtab {
                TableBrowserSubTab::Data => {
                    self.tabs[tab_idx].result_view = ResultViewTab::DataGrid;
                    self.render_results_pane(ctx, ui, p, false);
                }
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
                    ui.horizontal_wrapped(|ui| {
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
                        ui.label(RichText::new("Target DB:").size(11.5).color(p.text_muted));
                        let cur_lbl = active_conn_choices
                            .iter()
                            .find(|(id, _)| id == &tab.conn_id)
                            .map(|(_, l)| l.clone())
                            .unwrap_or_else(|| "Select active DB...".into());
                        egui::ComboBox::from_id_salt(("sql_target_db", tab.id))
                            .selected_text(cur_lbl)
                            .width(210.0)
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

                        if let Some(res) = &tab.result {
                            pill_badge(
                                ui,
                                &format!("✓ {} row(s) · {} ms", res.rows.len(), res.elapsed_ms),
                                p.success_soft,
                                p.success,
                            );
                        }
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
            ui.horizontal_wrapped(|ui| {
                if show_mode_tabs {
                    for (mode, lbl) in [
                        (ResultViewTab::DataGrid, "Data Grid"),
                        (ResultViewTab::Charts, "Auto-Charts"),
                        (ResultViewTab::Profiler, "Column Profiler"),
                        (ResultViewTab::JsonView, "Docs / JSON"),
                        (ResultViewTab::ExplainPlan, "Query Plan"),
                    ] {
                        if ui.selectable_label(tab.result_view == mode, lbl).clicked() {
                            tab.result_view = mode;
                        }
                    }
                    ui.separator();
                }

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

                if let Some(res) = &tab.result {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.menu_button("Download / Export ▾", |ui| {
                            if ui.button("Save CSV...").clicked() {
                                export_action = Some(("csv", true));
                                ui.close_menu();
                            }
                            if ui.button("Save JSON...").clicked() {
                                export_action = Some(("json", true));
                                ui.close_menu();
                            }
                            if ui.button("Save SQL INSERTs...").clicked() {
                                export_action = Some(("sql", true));
                                ui.close_menu();
                            }
                            if ui.button("Save Markdown...").clicked() {
                                export_action = Some(("md", true));
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button("Copy CSV").clicked() {
                                export_action = Some(("csv", false));
                                ui.close_menu();
                            }
                            if ui.button("Copy JSON").clicked() {
                                export_action = Some(("json", false));
                                ui.close_menu();
                            }
                            if ui.button("Copy Markdown").clicked() {
                                export_action = Some(("md", false));
                                ui.close_menu();
                            }
                        });
                        if show_mode_tabs
                            && ui
                                .small_button("📌 Pin Result")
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
            });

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
                        if ui.selectable_label(sel, format!("📌 {}", plbl)).clicked() {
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
                                                        if ui
                                                            .add(
                                                                egui::Label::new(rt)
                                                                    .truncate()
                                                                    .sense(Sense::click()),
                                                            )
                                                            .clicked()
                                                        {
                                                            cell_clicked = Some((orig_row, ci));
                                                        }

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

        if let Some((r, c)) = cell_clicked {
            self.tabs[tab_idx].selected_cell = Some((r, c));
            self.show_right_drawer = true;
            self.right_drawer_tab = RightDrawerTab::CellInspector;
        }

        if let Some((cid, ts, tt, tc, val)) = fk_jump {
            let rule = VisualFilterRule {
                enabled: true,
                column: tc,
                op: FilterOp::Equals,
                value: val,
            };
            self.open_table_browser_filtered(cid, ts, tt, TableBrowserSubTab::Data, Some(rule));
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
                    for (tab, lbl) in [
                        (RightDrawerTab::CellInspector, "Row Details"),
                        (RightDrawerTab::Snippets, "Snippets"),
                        (RightDrawerTab::History, "History"),
                    ] {
                        if ui.selectable_label(self.right_drawer_tab == tab, lbl).clicked() {
                            self.right_drawer_tab = tab;
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("x").clicked() {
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

            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                open = false;
            }

            egui::Window::new("Quick Jump Across Active Databases (Ctrl+K)")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_TOP, Vec2::new(0.0, 72.0))
                .default_width(560.0)
                .show(ctx, |ui| {
                    let edit = ui.add(
                        egui::TextEdit::singleline(&mut self.quick_search_query)
                            .hint_text("Type table, view, column, or index name across all active DBs...")
                            .desired_width(ui.available_width()),
                    );
                    edit.request_focus();

                    let q = self.quick_search_query.trim().to_lowercase();
                    let mut hits: Vec<(String, EngineKind, String, String, String, String, TableBrowserSubTab)> =
                        Vec::new();

                    for (cid, sess) in &self.connected {
                        for tbl in &sess.schema.tables {
                            if q.is_empty() || tbl.name.to_lowercase().contains(&q) {
                                hits.push((
                                    cid.clone(),
                                    sess.profile.engine,
                                    sess.profile.name.clone(),
                                    tbl.schema.clone(),
                                    tbl.name.clone(),
                                    if tbl.is_view { "VIEW".into() } else { "TABLE".into() },
                                    TableBrowserSubTab::Data,
                                ));
                            }
                            if !q.is_empty() {
                                for col in &tbl.columns {
                                    if col.name.to_lowercase().contains(&q) {
                                        hits.push((
                                            cid.clone(),
                                            sess.profile.engine,
                                            sess.profile.name.clone(),
                                            tbl.schema.clone(),
                                            tbl.name.clone(),
                                            format!("COL: {}", col.name),
                                            TableBrowserSubTab::Columns,
                                        ));
                                    }
                                }
                            }
                        }
                        if !q.is_empty() {
                            for ix in &sess.schema.indexes {
                                if ix.name.to_lowercase().contains(&q) {
                                    hits.push((
                                        cid.clone(),
                                        sess.profile.engine,
                                        sess.profile.name.clone(),
                                        ix.table_schema.clone(),
                                        ix.table_name.clone(),
                                        format!("IDX: {}", ix.name),
                                        TableBrowserSubTab::Indexes,
                                    ));
                                }
                            }
                        }
                    }
                    hits.truncate(20);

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
                            for (idx, (cid, eng, cname, schema, tbl, kind_lbl, subtab)) in
                                hits.into_iter().enumerate()
                            {
                                let ec = p.engine_color(eng);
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
                                                eng.short_badge(),
                                                ec.gamma_multiply(0.22),
                                                ec,
                                            );
                                            ui.label(
                                                RichText::new(&tbl)
                                                    .strong()
                                                    .color(p.text_primary),
                                            );
                                            pill_badge(ui, &kind_lbl, p.card_bg, p.text_secondary);
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    ui.label(
                                                        RichText::new(&cname)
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
                                    jump_target = Some((cid, schema, tbl, subtab));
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
                            for (ft, lbl) in [
                                (ConnFormTab::General, "Main"),
                                (ConnFormTab::Auth, "Authentication"),
                                (ConnFormTab::Security, "SSL & Safety"),
                                (ConnFormTab::SshTunnel, "SSH Tunnel"),
                            ] {
                                if ui.selectable_label(self.conn_form_tab == ft, lbl).clicked() {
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
                                                "Paste a connection URL (postgres://, mysql://, mssql://, sqlite:///):",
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
                                            _ => "Database name",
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
                                                    _ => "Database:",
                                                });
                                                ui.add(
                                                    egui::TextEdit::singleline(
                                                        &mut self.editing_profile.database,
                                                    )
                                                    .hint_text(db_hint)
                                                    .desired_width(455.0),
                                                );
                                                ui.end_row();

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
                    for (tab_mode, lbl) in [
                        (TransferSubTab::DbCopy, "DB-to-DB Copy"),
                        (TransferSubTab::ImportFile, "Import CSV / JSON"),
                        (TransferSubTab::BackupDump, "Backup / Dump"),
                        (TransferSubTab::RestoreScript, "Restore Script"),
                        (
                            TransferSubTab::SavedJobs,
                            "Saved Jobs",
                        ),
                    ] {
                        let active = self.transfer_subtab == tab_mode;
                        let display = if tab_mode == TransferSubTab::SavedJobs {
                            format!("{} ({})", lbl, self.saved_transfer_jobs.len())
                        } else {
                            lbl.to_string()
                        };
                        let btn = egui::Button::new(
                            RichText::new(display)
                                .strong()
                                .color(if active { Color32::WHITE } else { p.text_primary }),
                        )
                        .fill(if active { p.accent_solid } else { p.btn_bg })
                        .stroke(Stroke::new(1.2_f32, p.btn_border))
                        .corner_radius(CornerRadius::same(6));
                        if ui.add(btn).clicked() {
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
                            .width(ui.available_width())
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
                            pill_badge(
                                ui,
                                "Intra-DB Clone Mode: Add a prefix/suffix (e.g. _copy) to clone within same DB",
                                p.accent_soft,
                                p.accent,
                            );
                        }

                        ui.add_space(8.0);
                        egui::Grid::new("xfer_opts_grid")
                            .num_columns(2)
                            .spacing([12.0, 7.0])
                            .show(ui, |ui| {
                                ui.label("Target Schema (optional):");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.transfer_target_schema)
                                        .hint_text("e.g. public, dbo, or leave blank")
                                        .desired_width(210.0),
                                );
                                ui.end_row();

                                ui.label("Target Name Prefix / Suffix:");
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.transfer_prefix)
                                            .hint_text("prefix_")
                                            .desired_width(95.0),
                                    );
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.transfer_suffix)
                                            .hint_text("_copy")
                                            .desired_width(95.0),
                                    );
                                });
                                ui.end_row();

                                ui.label("Write Mode:");
                                egui::ComboBox::from_id_salt("xfer_write_mode")
                                    .width(235.0)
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
                        ui.horizontal(|ui| {
                            let sel_n = self.transfer_selected_tables.len();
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
                                        create_if_missing: self.transfer_create_missing,
                                        include_indexes: self.transfer_include_indexes,
                                        write_mode: self.transfer_write_mode,
                                        row_limit_per_table: self.transfer_row_limit,
                                    },
                                });
                            }
                            ui.separator();
                            ui.add(
                                egui::TextEdit::singleline(&mut self.new_job_name)
                                    .hint_text("Template name...")
                                    .desired_width(150.0),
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
                    for (mode, lbl) in [
                        (DiffSubTab::SchemaDiff, "Schema Diff & Migration SQL"),
                        (DiffSubTab::DataDiff, "Row-Level Data Diff & Sync"),
                    ] {
                        let active = self.diff_subtab == mode;
                        let btn = egui::Button::new(
                            RichText::new(lbl)
                                .strong()
                                .color(if active { Color32::WHITE } else { p.text_primary }),
                        )
                        .fill(if active { p.accent_solid } else { p.btn_bg })
                        .stroke(Stroke::new(1.2_f32, p.btn_border))
                        .corner_radius(CornerRadius::same(6));
                        if ui.add(btn).clicked() {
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
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("Live Server Monitor & Session Manager")
                            .size(16.0)
                            .strong()
                            .color(p.text_primary),
                    );
                    ui.separator();
                    let cur_lbl = active_conns
                        .iter()
                        .find(|(id, _, _)| id == &self.monitor_conn_id)
                        .map(|(_, e, n)| format!("[{}] {}", e.short_badge(), n))
                        .unwrap_or_default();
                    let prev = self.monitor_conn_id.clone();
                    egui::ComboBox::from_id_salt("mon_conn_cb")
                        .width(260.0)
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
                    if self.monitor_conn_id != prev || ui.button("↻ Refresh Now").clicked() {
                        self.monitor_loading = true;
                        self.monitor_last_poll = ctx.input(|i| i.time);
                        let _ = self.cmd_tx.send(DbCommand::LoadServerMonitor {
                            conn_id: self.monitor_conn_id.clone(),
                        });
                    }
                    ui.checkbox(&mut self.monitor_auto_refresh, "Auto-Refresh (5s)");
                    if self.monitor_loading {
                        ui.spinner();
                    }
                });
            });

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
                        ScrollArea::horizontal()
                            .id_salt("mon_sess_scroll")
                            .show(ui, |ui| {
                                egui::Grid::new("mon_sess_grid")
                                    .striped(true)
                                    .spacing([12.0, 5.0])
                                    .show(ui, |ui| {
                                        for h in [
                                            "PID", "User", "DB", "State", "Time", "Wait/Client",
                                            "Query / Command", "Action",
                                        ] {
                                            ui.label(
                                                RichText::new(h)
                                                    .strong()
                                                    .size(11.5)
                                                    .color(p.text_secondary),
                                            );
                                        }
                                        ui.end_row();
                                        for s in &snap.sessions {
                                            ui.label(
                                                RichText::new(&s.pid)
                                                    .monospace()
                                                    .size(11.5)
                                                    .color(p.accent),
                                            );
                                            ui.label(&s.user);
                                            ui.label(&s.database);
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
                                            ui.label(RichText::new(&s.duration_sec).monospace());
                                            ui.label(
                                                RichText::new(&s.wait_or_client)
                                                    .size(11.0)
                                                    .color(p.text_muted),
                                            );
                                            let q_short: String =
                                                s.query.chars().take(90).collect();
                                            ui.label(
                                                RichText::new(q_short)
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(p.text_primary),
                                            )
                                            .on_hover_text(&s.query);
                                            if s.can_kill {
                                                if ui
                                                    .small_button(
                                                        RichText::new("Kill").color(p.danger),
                                                    )
                                                    .clicked()
                                                {
                                                    kill_pid = Some(s.pid.clone());
                                                }
                                            } else {
                                                ui.label("—");
                                            }
                                            ui.end_row();
                                        }
                                    });
                            });
                    }
                });

                ui.add_space(10.0);
                // Table / Collection Disk Size Breakdown
                card_frame(p).show(ui, |ui| {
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
}

impl eframe::App for DataAnvilApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.process_db_events();

        // Global Ctrl+K Quick Jump Shortcut (DataGrip style!)
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::K)) {
            self.show_quick_search = !self.show_quick_search;
            if self.show_quick_search {
                self.quick_search_query.clear();
            }
        }

        let palette = StudioPalette::for_mode(self.dark_mode);

        self.render_top_bar(ctx, &palette);
        self.render_status_bar(ctx, &palette);
        self.render_persistent_left_panel(ctx, &palette);
        self.render_right_drawer(ctx, &palette);

        let mut er_open_table: Option<(String, String, String)> = None;
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(palette.canvas_bg)
                    .inner_margin(Margin::same(11)),
            )
            .show(ctx, |ui| match self.screen_mode {
                MainScreenMode::ConnectionsHub => {
                    self.render_connections_hub(ui, &palette);
                }
                MainScreenMode::Workbench => {
                    self.render_workbench(ctx, ui, &palette);
                }
                MainScreenMode::ErDiagram => {
                    let target_id = self
                        .focused_conn_id
                        .clone()
                        .or_else(|| self.connected.keys().next().cloned());

                    if let Some(cid) = target_id {
                        if let Some(sess) = self.connected.get_mut(&cid) {
                            let label = format!(
                                "[{}] {}",
                                sess.profile.engine.short_badge(),
                                sess.profile.name
                            );
                            if let ErDiagramAction::OpenTableQuery { schema, table } =
                                sess.er_state.render(ui, &sess.schema, &label, &palette)
                            {
                                er_open_table = Some((cid, schema, table));
                            }
                        }
                    } else {
                        card_frame(&palette).show(ui, |ui| {
                            ui.vertical_centered(|ui| {
                                ui.add_space(40.0);
                                ui.label(
                                    RichText::new("Connect to any database in the left panel to view its ER Diagram")
                                        .size(14.5)
                                        .color(palette.text_muted),
                                );
                                ui.add_space(40.0);
                            });
                        });
                    }
                }
                MainScreenMode::DataTransfer => {
                    self.render_data_transfer_screen(ui, &palette);
                }
                MainScreenMode::SchemaDiff => {
                    self.render_schema_diff_screen(ui, &palette);
                }
                MainScreenMode::ServerMonitor => {
                    self.render_server_monitor_screen(ctx, ui, &palette);
                }
                MainScreenMode::UserManagement => {
                    self.render_user_management_screen(ui, &palette);
                }
            });

        if let Some((cid, schema, table)) = er_open_table {
            self.open_table_browser(cid, schema, table, TableBrowserSubTab::Data);
        }

        self.render_modals(ctx, &palette);

        // Keyboard Shortcuts Cheat Sheet Modal
        if self.show_shortcuts_modal {
            let mut open = self.show_shortcuts_modal;
            egui::Window::new("Keyboard Shortcuts — DataAnvil")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .default_width(480.0)
                .show(ctx, |ui| {
                    egui::Grid::new("shortcuts_help_grid")
                        .num_columns(2)
                        .striped(true)
                        .spacing([20.0, 8.0])
                        .show(ui, |ui| {
                            for (keys, desc) in [
                                ("Ctrl + Enter / F5", "Execute active SQL / NoSQL query or script"),
                                ("Escape", "Cancel currently running query"),
                                ("Ctrl + T", "Open new SQL script tab"),
                                ("Ctrl + S", "Save active SQL script to .sql file"),
                                ("Ctrl + Shift + F", "Format SQL query"),
                                ("Ctrl + Space", "Toggle SQL autocomplete popup"),
                                ("Ctrl + K", "Open Quick Jump palette (tables, views, indexes)"),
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

        // About DataAnvil v1.0.0 Modal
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

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.persist_workspace();
    }
}
