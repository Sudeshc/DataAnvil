// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::charts::{render_column_profiler, render_result_charts, ChartConfig};
use crate::connections::{
    docker_dev_profiles, export_connections_to, import_connections_from, load_connections,
    load_history, parse_connection_uri, sample_db_path, save_connections, save_history,
};
use crate::db::sqlite::create_sample_database;
use crate::db::{spawn_db_worker, DbCommand, DbEvent};
use crate::er_diagram::{ErDiagramAction, ErDiagramState};
use crate::export::{to_csv, to_json, to_markdown, to_sql_inserts};
use crate::models::{
    CellValue, CenterWorkspaceMode, ConnectionProfile, EngineKind, EnvironmentTag,
    QueryHistoryEntry, QueryResult, ResultViewTab, RightDrawerTab, SchemaGraph, SqlSnippet,
    SslMode,
};
use crate::sql_editor::{
    autocomplete_suggestions, default_snippets, format_sql, highlight_sql,
};
use crate::theme::{
    accent_button, apply_studio_theme, card_frame, configure_studio_fonts, danger_button,
    pill_badge, StudioPalette,
};
use egui::{
    Align, Color32, Context, CornerRadius, Layout, Margin, RichText, ScrollArea, Sense, Stroke, Ui,
    Vec2,
};
use egui_extras::{Column, TableBuilder};
use std::collections::{BTreeMap, HashSet};
use std::sync::mpsc::{Receiver, Sender};

#[derive(Debug, Clone, PartialEq, Eq)]
enum TabKind {
    SqlScript,
    TableBrowser {
        schema: String,
        table: String,
        where_clause: String,
        row_limit: usize,
        active_subtab: TableBrowserSubTab,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TableBrowserSubTab {
    Data,
    Structure,
    Charts,
    Profiler,
    Json,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConnFormTab {
    General,
    Security,
    SshTunnel,
    PasteUri,
}

struct WorkspaceTab {
    id: u64,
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
    selected_cell: Option<(usize, usize)>,
    edit_mode: bool,
    staged_updates: BTreeMap<(usize, usize), String>,
    staged_deletes: HashSet<usize>,
    staged_inserts: Vec<BTreeMap<usize, String>>,
    show_autocomplete: bool,
}

impl WorkspaceTab {
    fn new_sql(id: u64, title: String, sql: String) -> Self {
        Self {
            id,
            title,
            kind: TabKind::SqlScript,
            sql,
            editor_height: 210.0,
            running: false,
            result: None,
            explain_result: None,
            error: None,
            result_view: ResultViewTab::DataGrid,
            grid_filter: String::new(),
            grid_sort_col: None,
            grid_sort_asc: true,
            chart_cfg: ChartConfig::default(),
            selected_cell: None,
            edit_mode: false,
            staged_updates: BTreeMap::new(),
            staged_deletes: HashSet::new(),
            staged_inserts: Vec::new(),
            show_autocomplete: false,
        }
    }

    fn new_table(id: u64, schema: String, table: String, sql: String) -> Self {
        let mut tab = Self::new_sql(id, table.clone(), sql);
        tab.kind = TabKind::TableBrowser {
            schema,
            table,
            where_clause: String::new(),
            row_limit: 200,
            active_subtab: TableBrowserSubTab::Data,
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

pub struct DataForgeApp {
    cmd_tx: Sender<DbCommand>,
    evt_rx: Receiver<DbEvent>,

    // Theme & layout
    dark_mode: bool,
    workspace_mode: CenterWorkspaceMode,
    show_right_drawer: bool,
    right_drawer_tab: RightDrawerTab,
    status_toast: Option<(String, bool)>,

    // Connections & active session
    profiles: Vec<ConnectionProfile>,
    active_profile: Option<ConnectionProfile>,
    connecting: bool,
    connection_latency_ms: Option<u64>,
    schema: SchemaGraph,
    explorer_filter: String,

    // Multi-tab Workbench (SQL Scripts + DBeaver-style Table Browsers)
    next_tab_id: u64,
    tabs: Vec<WorkspaceTab>,
    active_tab_idx: usize,

    // Visual ER Diagram
    er_diagram: ErDiagramState,

    // History & Snippets
    history: Vec<QueryHistoryEntry>,
    history_filter: String,
    snippets: Vec<SqlSnippet>,

    // Connection Manager Wizard Modal
    show_conn_modal: bool,
    conn_form_tab: ConnFormTab,
    editing_profile: ConnectionProfile,
    uri_input: String,
    testing_conn: bool,
    test_result: Option<(bool, String)>,

    // Pending SQL Preview Modal
    pending_sql_preview: Option<(u64, Vec<String>)>,
}

impl DataForgeApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        configure_studio_fonts(&cc.egui_ctx);
        let dark_mode = cc
            .egui_ctx
            .system_theme()
            .map(|t| t == egui::Theme::Dark)
            .unwrap_or(true);
        apply_studio_theme(&cc.egui_ctx, dark_mode);

        let (cmd_tx, evt_rx) = spawn_db_worker(cc.egui_ctx.clone());
        let mut profiles = load_connections();
        let history = load_history();

        // Provision Sample E-Commerce SQLite DB + Docker Dev Stack profiles on first run
        let auto_connect_profile: Option<ConnectionProfile> = if profiles.is_empty() {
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

            // Also pre-add local Docker PostgreSQL, MySQL, and SQL Server profiles for instant testing
            profiles.extend(docker_dev_profiles());
            let _ = save_connections(&profiles);
            Some(sample)
        } else {
            // Ensure Docker profiles are available if user hasn't added any network DB yet
            let has_network = profiles.iter().any(|p| p.engine != EngineKind::Sqlite);
            if !has_network {
                profiles.extend(docker_dev_profiles());
                let _ = save_connections(&profiles);
            }
            profiles.first().cloned()
        };

        let starter_sql = "-- Welcome to DataForge! Double-click any table on the left to browse it directly,\n-- or press Ctrl+Enter / F5 to run SQL here.\n\nSELECT category, orders_count, units_sold, net_revenue\nFROM v_category_revenue\nORDER BY net_revenue DESC;";

        let editing_profile = profiles
            .first()
            .cloned()
            .unwrap_or_else(|| ConnectionProfile::new_default(EngineKind::Postgres));

        let mut app = Self {
            cmd_tx,
            evt_rx,
            dark_mode,
            workspace_mode: CenterWorkspaceMode::SqlWorkbench,
            show_right_drawer: false, // Clean, spacious default workspace (like DBeaver/TablePlus)
            right_drawer_tab: RightDrawerTab::CellInspector,
            status_toast: None,
            profiles,
            active_profile: None,
            connecting: false,
            connection_latency_ms: None,
            schema: SchemaGraph::default(),
            explorer_filter: String::new(),
            next_tab_id: 2,
            tabs: vec![WorkspaceTab::new_sql(
                1,
                "Query 1.sql".into(),
                starter_sql.into(),
            )],
            active_tab_idx: 0,
            er_diagram: ErDiagramState::default(),
            history,
            history_filter: String::new(),
            snippets: default_snippets(),
            show_conn_modal: false,
            conn_form_tab: ConnFormTab::General,
            editing_profile,
            uri_input: String::new(),
            testing_conn: false,
            test_result: None,
            pending_sql_preview: None,
        };

        if let Some(p) = auto_connect_profile {
            app.connect_profile(p);
        }
        app
    }

    fn connect_profile(&mut self, profile: ConnectionProfile) {
        self.connecting = true;
        self.status_toast = Some((format!("Connecting to {}...", profile.name), false));
        let _ = self.cmd_tx.send(DbCommand::Connect { profile });
    }

    fn open_sql_tab(&mut self, title: String, sql: String, auto_run: bool) {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(WorkspaceTab::new_sql(id, title, sql));
        self.active_tab_idx = self.tabs.len() - 1;
        self.workspace_mode = CenterWorkspaceMode::SqlWorkbench;
        if auto_run {
            self.run_active_tab_query();
        }
    }

    fn build_table_browse_sql(
        &self,
        schema: &str,
        table: &str,
        where_clause: &str,
        limit: usize,
    ) -> String {
        let engine = self
            .active_profile
            .as_ref()
            .map(|p| p.engine)
            .unwrap_or(EngineKind::Sqlite);
        let qualified = if schema.is_empty() || matches!(engine, EngineKind::Sqlite) {
            engine.quote_ident(table)
        } else {
            format!("{}.{}", engine.quote_ident(schema), engine.quote_ident(table))
        };
        let where_sql = if where_clause.trim().is_empty() {
            String::new()
        } else {
            format!("\nWHERE {}", where_clause.trim())
        };
        if limit == 0 {
            format!("SELECT *\nFROM {}{};", qualified, where_sql)
        } else if engine == EngineKind::MsSql {
            format!("SELECT TOP {} *\nFROM {}{};", limit, qualified, where_sql)
        } else {
            format!("SELECT *\nFROM {}{}\nLIMIT {};", qualified, where_sql, limit)
        }
    }

    fn open_table_browser(&mut self, schema: String, table: String) {
        // Reuse existing Table Browser tab if already open
        if let Some(existing_idx) = self.tabs.iter().position(|t| {
            matches!(
                &t.kind,
                TabKind::TableBrowser { schema: s, table: tbl, .. }
                if s.eq_ignore_ascii_case(&schema) && tbl.eq_ignore_ascii_case(&table)
            )
        }) {
            self.active_tab_idx = existing_idx;
            self.workspace_mode = CenterWorkspaceMode::SqlWorkbench;
            self.run_active_tab_query();
            return;
        }

        let sql = self.build_table_browse_sql(&schema, &table, "", 200);
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs
            .push(WorkspaceTab::new_table(id, schema, table, sql));
        self.active_tab_idx = self.tabs.len() - 1;
        self.workspace_mode = CenterWorkspaceMode::SqlWorkbench;
        self.run_active_tab_query();
    }

    fn run_active_tab_query(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.active_tab_idx) else {
            return;
        };
        let sql = tab.sql.trim().to_string();
        if sql.is_empty() {
            return;
        }
        tab.running = true;
        tab.error = None;
        tab.clear_staged();
        let tab_id = tab.id;
        let _ = self.cmd_tx.send(DbCommand::ExecuteQuery {
            tab_id,
            sql,
            allow_mutations: false,
        });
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
        self.test_result = Some((
            true,
            if added > 0 {
                format!(
                    "Added {} Docker Dev profiles (PostgreSQL :5439, MySQL :3309, MSSQL :1439).",
                    added
                )
            } else {
                "Docker Dev profiles refreshed (PostgreSQL :5439, MySQL :3309, MSSQL :1439).".into()
            },
        ));
    }

    fn build_staged_sql(&self, tab: &WorkspaceTab) -> Result<Vec<String>, String> {
        let Some(profile) = &self.active_profile else {
            return Err("No active database connection.".into());
        };
        let Some(res) = &tab.result else {
            return Err("No query result loaded.".into());
        };
        let Some(table_name) = &res.source_table else {
            return Err(
                "Inline editing requires a single-table SELECT query (no JOIN / GROUP BY).".into(),
            );
        };
        let table_meta = self
            .schema
            .tables
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(table_name));
        let pk_cols: Vec<String> = table_meta
            .map(|t| t.primary_key_columns().into_iter().map(String::from).collect())
            .unwrap_or_default();

        let engine = profile.engine;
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

        // 1. Updates grouped per row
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

        // 2. Deletes
        let mut deletes: Vec<usize> = tab.staged_deletes.iter().copied().collect();
        deletes.sort_unstable();
        for row_idx in deletes {
            let where_clause = build_where(row_idx)?;
            statements.push(format!(
                "DELETE FROM {} WHERE {};",
                qualified_table, where_clause
            ));
        }

        // 3. Inserts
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
                    self.connecting = false;
                    self.connection_latency_ms = Some(latency_ms);
                    let is_sample = profile.name.contains("Sample E-Commerce");
                    self.status_toast = Some((
                        format!(
                            "Connected to {} ({}) in {} ms — {} objects",
                            profile.name,
                            schema.server_version,
                            latency_ms,
                            schema.tables.len()
                        ),
                        false,
                    ));
                    self.active_profile = Some(profile);
                    self.schema = schema;
                    self.er_diagram.auto_layout(&self.schema);

                    // Auto-open the first table/view on connect if the current tab has no results yet
                    if is_sample
                        && self
                            .tabs
                            .first()
                            .is_some_and(|t| t.result.is_none() && !t.running)
                    {
                        self.run_active_tab_query();
                    } else if let Some(first_tbl) =
                        self.schema.tables.iter().find(|t| !t.is_view).cloned()
                    {
                        self.open_table_browser(first_tbl.schema, first_tbl.name);
                    }
                }
                DbEvent::ConnectionError { message } => {
                    self.connecting = false;
                    self.status_toast = Some((message, true));
                }
                DbEvent::Disconnected => {
                    self.active_profile = None;
                    self.schema = SchemaGraph::default();
                    self.connection_latency_ms = None;
                    self.status_toast = Some(("Disconnected from database.".into(), false));
                }
                DbEvent::SchemaRefreshed { schema } => {
                    self.schema = schema;
                    self.er_diagram.auto_layout(&self.schema);
                }
                DbEvent::QueryFinished { tab_id, result } => {
                    let conn_name = self
                        .active_profile
                        .as_ref()
                        .map(|p| p.name.clone())
                        .unwrap_or_else(|| "Unknown".into());
                    let engine = self
                        .active_profile
                        .as_ref()
                        .map(|p| p.engine)
                        .unwrap_or(EngineKind::Sqlite);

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
                                format!("Committed {} database change(s) successfully.", count),
                                false,
                            ));
                        }
                    }
                }
            }
        }
    }

    // ==================== CLEAN TOP TOOLBAR ====================

    fn render_top_bar(&mut self, ctx: &Context, p: &StudioPalette) {
        let mut switch_to: Option<ConnectionProfile> = None;

        egui::TopBottomPanel::top("studio_top_bar")
            .frame(
                egui::Frame::NONE
                    .fill(p.sidebar_bg)
                    .stroke(Stroke::new(1.0_f32, p.card_border))
                    .inner_margin(Margin::symmetric(14, 7)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    // Brand
                    let (rect, _) =
                        ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(6), p.accent);
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "DF",
                        egui::FontId::proportional(11.5),
                        p.accent_text,
                    );
                    ui.label(
                        RichText::new("DataForge")
                            .size(15.5)
                            .strong()
                            .color(p.text_primary),
                    );

                    ui.separator();

                    // Quick Connection Switcher Dropdown (DBeaver/TablePlus style)
                    let selected_label = match &self.active_profile {
                        Some(ap) => format!("[{}] {}", ap.engine.short_badge(), ap.name),
                        None => "Select Database Connection...".into(),
                    };
                    egui::ComboBox::from_id_salt("top_connection_switcher")
                        .selected_text(selected_label)
                        .width(240.0)
                        .show_ui(ui, |ui| {
                            for prof in &self.profiles {
                                let is_cur = self
                                    .active_profile
                                    .as_ref()
                                    .is_some_and(|a| a.id == prof.id);
                                let lbl = format!(
                                    "{} [{}] {}",
                                    if is_cur { "●" } else { "○" },
                                    prof.engine.short_badge(),
                                    prof.name
                                );
                                if ui.selectable_label(is_cur, lbl).clicked() && !is_cur {
                                    switch_to = Some(prof.clone());
                                }
                            }
                            ui.separator();
                            if ui.button("+ New / Manage Connections...").clicked() {
                                self.show_conn_modal = true;
                                self.test_result = None;
                            }
                        });

                    if accent_button(ui, p, "+ New Connection").clicked() {
                        self.show_conn_modal = true;
                        self.conn_form_tab = ConnFormTab::General;
                        self.test_result = None;
                    }

                    if ui.button("+ SQL Script").clicked() {
                        let n = self.next_tab_id;
                        self.open_sql_tab(format!("Query {}.sql", n), String::new(), false);
                    }

                    ui.separator();

                    // Clean Workspace Mode Switcher
                    if ui
                        .selectable_label(
                            self.workspace_mode == CenterWorkspaceMode::SqlWorkbench,
                            "Workbench",
                        )
                        .clicked()
                    {
                        self.workspace_mode = CenterWorkspaceMode::SqlWorkbench;
                    }
                    if ui
                        .selectable_label(
                            self.workspace_mode == CenterWorkspaceMode::ErDiagram,
                            format!("ER Diagram ({})", self.schema.tables.len()),
                        )
                        .clicked()
                    {
                        self.workspace_mode = CenterWorkspaceMode::ErDiagram;
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let theme_txt = if self.dark_mode { "Light" } else { "Dark" };
                        if ui.small_button(theme_txt).clicked() {
                            self.dark_mode = !self.dark_mode;
                            apply_studio_theme(ctx, self.dark_mode);
                        }

                        if ui
                            .selectable_label(self.show_right_drawer, "Snippets / History")
                            .clicked()
                        {
                            self.show_right_drawer = !self.show_right_drawer;
                        }

                        if let Some(active) = self.active_profile.clone() {
                            let ro_lbl = if active.read_only {
                                "Read-Only: ON"
                            } else {
                                "Read/Write"
                            };
                            let ro_resp = if active.read_only {
                                ui.add(
                                    egui::Button::new(
                                        RichText::new(ro_lbl).size(11.0).strong().color(p.warning),
                                    )
                                    .fill(p.warning_soft)
                                    .stroke(Stroke::new(1.0_f32, p.warning.gamma_multiply(0.5))),
                                )
                            } else {
                                ui.small_button(ro_lbl)
                            };
                            if ro_resp
                                .on_hover_text("Toggle client-side Read-Only Guard")
                                .clicked()
                            {
                                if let Some(ap) = self.active_profile.as_mut() {
                                    ap.read_only = !ap.read_only;
                                    let updated = ap.clone();
                                    if let Some(saved) =
                                        self.profiles.iter_mut().find(|x| x.id == updated.id)
                                    {
                                        saved.read_only = updated.read_only;
                                        let _ = save_connections(&self.profiles);
                                    }
                                    let _ =
                                        self.cmd_tx.send(DbCommand::Connect { profile: updated });
                                }
                            }

                            let (eb, ef) = p.env_colors(active.environment);
                            pill_badge(ui, active.environment.label(), eb, ef);
                        }
                    });
                });

                // Production safety warning strip
                if let Some(active) = &self.active_profile {
                    if active.environment == EnvironmentTag::Production {
                        ui.add_space(4.0);
                        egui::Frame::NONE
                            .fill(p.danger_soft)
                            .stroke(Stroke::new(1.0_f32, p.danger.gamma_multiply(0.6)))
                            .corner_radius(CornerRadius::same(5))
                            .inner_margin(Margin::symmetric(10, 3))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "PRODUCTION CONNECTION: {} ({}) — verify statements carefully before executing.",
                                        active.name,
                                        active.summary_endpoint()
                                    ))
                                    .size(11.5)
                                    .strong()
                                    .color(p.danger),
                                );
                            });
                    }
                }
            });

        if let Some(prof) = switch_to {
            self.connect_profile(prof);
        }
    }

    // ==================== BOTTOM STATUS BAR (DBEAVER / VS CODE STYLE) ====================

    fn render_status_bar(&mut self, ctx: &Context, p: &StudioPalette) {
        egui::TopBottomPanel::bottom("studio_status_bar")
            .exact_height(26.0)
            .frame(
                egui::Frame::NONE
                    .fill(p.sidebar_bg)
                    .stroke(Stroke::new(1.0_f32, p.card_border))
                    .inner_margin(Margin::symmetric(12, 3)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some(active) = &self.active_profile {
                        let (dot_rect, _) =
                            ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                        ui.painter()
                            .circle_filled(dot_rect.center(), 4.0, p.success);
                        let lat = self
                            .connection_latency_ms
                            .map(|m| format!(" ({} ms)", m))
                            .unwrap_or_default();
                        ui.label(
                            RichText::new(format!(
                                "{}  |  {}{}",
                                self.schema.server_version,
                                active.summary_endpoint(),
                                lat
                            ))
                            .size(11.5)
                            .color(p.text_secondary),
                        );
                        if ui.small_button("Disconnect").clicked() {
                            let _ = self.cmd_tx.send(DbCommand::Disconnect);
                        }
                    } else if self.connecting {
                        ui.spinner();
                        ui.label(RichText::new("Connecting...").size(11.5).color(p.accent));
                    } else {
                        ui.label(
                            RichText::new("Not connected")
                                .size(11.5)
                                .color(p.text_muted),
                        );
                    }

                    if let Some((msg, is_err)) = &self.status_toast {
                        ui.separator();
                        ui.label(
                            RichText::new(msg)
                                .size(11.5)
                                .color(if *is_err { p.danger } else { p.accent }),
                        );
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new("Ctrl+Enter Run  •  Ctrl+Shift+F Format  •  Double-click table to browse")
                                .size(11.0)
                                .color(p.text_muted),
                        );
                    });
                });
            });
    }

    // ==================== DBEAVER-STYLE DATABASE NAVIGATOR ====================

    fn render_database_navigator(&mut self, ctx: &Context, p: &StudioPalette) {
        let mut connect_target: Option<ConnectionProfile> = None;
        let mut edit_target: Option<ConnectionProfile> = None;
        let mut browse_table: Option<(String, String)> = None;
        let mut focus_er_table: Option<String> = None;

        egui::SidePanel::left("database_navigator")
            .resizable(true)
            .default_width(270.0)
            .min_width(220.0)
            .max_width(430.0)
            .frame(
                egui::Frame::NONE
                    .fill(p.sidebar_bg)
                    .stroke(Stroke::new(1.0_f32, p.card_border))
                    .inner_margin(Margin::same(10)),
            )
            .show(ctx, |ui| {
                // Header + Filter
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("DATABASE NAVIGATOR")
                            .size(11.0)
                            .strong()
                            .color(p.text_muted),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.active_profile.is_some()
                            && ui
                                .small_button("Refresh")
                                .on_hover_text("Reload tables, views, columns, and foreign keys")
                                .clicked()
                        {
                            let _ = self.cmd_tx.send(DbCommand::RefreshSchema);
                        }
                    });
                });
                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.explorer_filter)
                        .hint_text("Search tables, views, columns...")
                        .desired_width(ui.available_width()),
                );
                ui.add_space(8.0);

                let filter = self.explorer_filter.trim().to_lowercase();

                ScrollArea::vertical()
                    .id_salt("dbeaver_navigator_tree")
                    .show(ui, |ui| {
                        // 1. Connections Tree
                        egui::CollapsingHeader::new(
                            RichText::new(format!("Connections ({})", self.profiles.len()))
                                .strong()
                                .size(12.5)
                                .color(p.text_primary),
                        )
                        .default_open(true)
                        .show(ui, |ui| {
                            for prof in &self.profiles {
                                let is_active = self
                                    .active_profile
                                    .as_ref()
                                    .is_some_and(|a| a.id == prof.id);
                                let ec = p.engine_color(prof.engine);

                                egui::Frame::NONE
                                    .fill(if is_active {
                                        p.card_bg
                                    } else {
                                        Color32::TRANSPARENT
                                    })
                                    .stroke(Stroke::new(
                                        1.0_f32,
                                        if is_active {
                                            p.accent
                                        } else {
                                            Color32::TRANSPARENT
                                        },
                                    ))
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(Margin::symmetric(7, 4))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            let (dot, _) = ui.allocate_exact_size(
                                                Vec2::splat(9.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().circle_filled(
                                                dot.center(),
                                                3.8,
                                                if is_active { p.success } else { ec },
                                            );

                                            let resp = ui.add(
                                                egui::Label::new(
                                                    RichText::new(&prof.name)
                                                        .size(12.5)
                                                        .strong()
                                                        .color(if is_active {
                                                            p.text_primary
                                                        } else {
                                                            p.text_secondary
                                                        }),
                                                )
                                                .truncate()
                                                .sense(Sense::click()),
                                            );
                                            if resp.clicked() && !is_active {
                                                connect_target = Some(prof.clone());
                                            }
                                            resp.on_hover_text(format!(
                                                "{} — {} (click to connect)",
                                                prof.engine.label(),
                                                prof.summary_endpoint()
                                            ));

                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if ui.small_button("Edit").clicked() {
                                                        edit_target = Some(prof.clone());
                                                    }
                                                },
                                            );
                                        });
                                    });
                            }
                        });

                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(6.0);

                        // 2. Active Database Objects (Tables / Views / Relationships folders)
                        if self.active_profile.is_none() {
                            ui.label(
                                RichText::new("Select a connection above to browse tables and views.")
                                    .size(12.0)
                                    .color(p.text_muted),
                            );
                            return;
                        }

                        if !self.schema.database_name.is_empty() {
                            ui.label(
                                RichText::new(format!("Database: {}", self.schema.database_name))
                                    .size(11.5)
                                    .strong()
                                    .color(p.accent),
                            );
                            ui.add_space(4.0);
                        }

                        let tables_only: Vec<_> =
                            self.schema.tables.iter().filter(|t| !t.is_view).collect();
                        let views_only: Vec<_> =
                            self.schema.tables.iter().filter(|t| t.is_view).collect();

                        // Tables Folder
                        egui::CollapsingHeader::new(
                            RichText::new(format!("Tables ({})", tables_only.len()))
                                .strong()
                                .size(12.5)
                                .color(p.text_primary),
                        )
                        .id_salt("nav_tables_folder")
                        .default_open(true)
                        .show(ui, |ui| {
                            for tbl in &tables_only {
                                let matches = filter.is_empty()
                                    || tbl.name.to_lowercase().contains(&filter)
                                    || tbl
                                        .columns
                                        .iter()
                                        .any(|c| c.name.to_lowercase().contains(&filter));
                                if !matches {
                                    continue;
                                }

                                ui.horizontal(|ui| {
                                    let row_hint = tbl
                                        .row_count_estimate
                                        .map(|n| format!(" ({})", n))
                                        .unwrap_or_default();
                                    let lbl = ui.add(
                                        egui::Label::new(
                                            RichText::new(format!("{}{}", tbl.name, row_hint))
                                                .size(12.5)
                                                .color(p.text_primary),
                                        )
                                        .truncate()
                                        .sense(Sense::click()),
                                    );
                                    if lbl.double_clicked() || lbl.clicked() {
                                        browse_table =
                                            Some((tbl.schema.clone(), tbl.name.clone()));
                                    }
                                    lbl.on_hover_text("Click to open Table Data & Structure");

                                    ui.with_layout(
                                        Layout::right_to_left(Align::Center),
                                        |ui| {
                                            if ui
                                                .small_button("ER")
                                                .on_hover_text("Locate in ER Diagram")
                                                .clicked()
                                            {
                                                focus_er_table = Some(tbl.qualified_key());
                                            }
                                        },
                                    );
                                });

                                // Compact expandable column tree
                                egui::CollapsingHeader::new(
                                    RichText::new(format!("{} columns", tbl.columns.len()))
                                        .size(10.5)
                                        .color(p.text_muted),
                                )
                                .id_salt(("cols", tbl.qualified_key()))
                                .default_open(!filter.is_empty())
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
                                                    .size(11.5)
                                                    .color(p.text_secondary),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    ui.label(
                                                        RichText::new(&col.data_type)
                                                            .monospace()
                                                            .size(10.0)
                                                            .color(p.text_muted),
                                                    );
                                                },
                                            );
                                        });
                                    }
                                });
                            }
                        });

                        // Views Folder
                        if !views_only.is_empty() {
                            ui.add_space(4.0);
                            egui::CollapsingHeader::new(
                                RichText::new(format!("Views ({})", views_only.len()))
                                    .strong()
                                    .size(12.5)
                                    .color(p.purple),
                            )
                            .id_salt("nav_views_folder")
                            .default_open(true)
                            .show(ui, |ui| {
                                for vw in &views_only {
                                    if !filter.is_empty()
                                        && !vw.name.to_lowercase().contains(&filter)
                                    {
                                        continue;
                                    }
                                    if ui
                                        .add(
                                            egui::Label::new(
                                                RichText::new(&vw.name)
                                                    .size(12.5)
                                                    .color(p.purple),
                                            )
                                            .truncate()
                                            .sense(Sense::click()),
                                        )
                                        .clicked()
                                    {
                                        browse_table =
                                            Some((vw.schema.clone(), vw.name.clone()));
                                    }
                                }
                            });
                        }

                        // Foreign Keys Folder
                        if !self.schema.foreign_keys.is_empty() {
                            ui.add_space(4.0);
                            egui::CollapsingHeader::new(
                                RichText::new(format!(
                                    "Relationships ({})",
                                    self.schema.foreign_keys.len()
                                ))
                                .strong()
                                .size(12.0)
                                .color(p.text_secondary),
                            )
                            .id_salt("nav_fks_folder")
                            .default_open(false)
                            .show(ui, |ui| {
                                for fk in &self.schema.foreign_keys {
                                    let txt = format!(
                                        "{}.{} -> {}",
                                        fk.from_table, fk.from_column, fk.to_table
                                    );
                                    if ui
                                        .add(
                                            egui::Label::new(
                                                RichText::new(txt)
                                                    .size(11.0)
                                                    .color(p.text_muted),
                                            )
                                            .truncate()
                                            .sense(Sense::click()),
                                        )
                                        .clicked()
                                    {
                                        focus_er_table = Some(if fk.from_schema.is_empty() {
                                            fk.from_table.clone()
                                        } else {
                                            format!("{}.{}", fk.from_schema, fk.from_table)
                                        });
                                    }
                                }
                            });
                        }
                    });
            });

        if let Some(prof) = connect_target {
            self.connect_profile(prof);
        }
        if let Some(prof) = edit_target {
            self.editing_profile = prof;
            self.show_conn_modal = true;
            self.conn_form_tab = ConnFormTab::General;
            self.test_result = None;
        }
        if let Some((schema, table)) = browse_table {
            self.open_table_browser(schema, table);
        }
        if let Some(key) = focus_er_table {
            self.workspace_mode = CenterWorkspaceMode::ErDiagram;
            self.er_diagram.focus_table(&key, Vec2::new(780.0, 520.0));
        }
    }

    // ==================== CENTER WORKBENCH (MULTI-TAB SQL + TABLE BROWSER) ====================

    fn render_workbench(&mut self, ctx: &Context, ui: &mut Ui, p: &StudioPalette) {
        // Keyboard shortcuts
        let run_shortcut = ui.input(|i| {
            i.key_pressed(egui::Key::F5)
                || (i.modifiers.ctrl && i.key_pressed(egui::Key::Enter))
        });
        let fmt_shortcut = ui.input(|i| {
            i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(egui::Key::F)
        });
        let new_tab_shortcut = ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::T));
        let ac_shortcut = ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Space));

        if new_tab_shortcut {
            let n = self.next_tab_id;
            self.open_sql_tab(format!("Query {}.sql", n), String::new(), false);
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

        // 1. Unified Document Tab Bar (SQL Scripts + Table Browsers, like DBeaver)
        let mut close_idx: Option<usize> = None;
        let mut add_sql_tab = false;
        ui.horizontal_wrapped(|ui| {
            for (idx, tab) in self.tabs.iter().enumerate() {
                let selected = idx == self.active_tab_idx;
                let (prefix, accent_col) = match &tab.kind {
                    TabKind::SqlScript => ("SQL", p.accent),
                    TabKind::TableBrowser { .. } => ("TBL", p.teal),
                };
                egui::Frame::NONE
                    .fill(if selected { p.card_bg } else { p.subtle_bg })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if selected { accent_col } else { p.card_border },
                    ))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if tab.running {
                                ui.spinner();
                            } else {
                                ui.label(
                                    RichText::new(prefix)
                                        .monospace()
                                        .size(10.0)
                                        .strong()
                                        .color(accent_col),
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
            let n = self.next_tab_id;
            self.open_sql_tab(format!("Query {}.sql", n), String::new(), false);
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

    /// DBeaver-style Table Viewer: Data (with visual WHERE filter & limit) | Columns & Keys | Charts | Profiler | JSON
    fn render_table_browser_tab(&mut self, ctx: &Context, ui: &mut Ui, p: &StudioPalette) {
        let Some(tab_idx) = (self.active_tab_idx < self.tabs.len()).then_some(self.active_tab_idx)
        else {
            return;
        };

        let mut requery_sql: Option<String> = None;
        let mut open_in_sql: Option<(String, String)> = None;
        let mut jump_to_table: Option<(String, String)> = None;

        // Top Table Header + DBeaver Sub-Tabs
        let (schema_name, table_name, subtab) = match &mut self.tabs[tab_idx].kind {
            TabKind::TableBrowser {
                schema,
                table,
                active_subtab,
                ..
            } => (schema.clone(), table.clone(), *active_subtab),
            _ => return,
        };

        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(if schema_name.is_empty() {
                    table_name.clone()
                } else {
                    format!("{}.{}", schema_name, table_name)
                })
                .size(15.5)
                .strong()
                .color(p.text_primary),
            );
            ui.separator();

            if let TabKind::TableBrowser { active_subtab, .. } = &mut self.tabs[tab_idx].kind {
                for (st, lbl) in [
                    (TableBrowserSubTab::Data, "Data"),
                    (TableBrowserSubTab::Structure, "Columns & Keys"),
                    (TableBrowserSubTab::Charts, "Auto-Charts"),
                    (TableBrowserSubTab::Profiler, "Profiler"),
                    (TableBrowserSubTab::Json, "JSON"),
                ] {
                    if ui.selectable_label(*active_subtab == st, lbl).clicked() {
                        *active_subtab = st;
                    }
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("Open SQL").clicked() {
                    open_in_sql = Some((
                        format!("{}.sql", table_name),
                        self.tabs[tab_idx].sql.clone(),
                    ));
                }
                if ui.small_button("Show in ER").clicked() {
                    self.workspace_mode = CenterWorkspaceMode::ErDiagram;
                    let key = if schema_name.is_empty() {
                        table_name.clone()
                    } else {
                        format!("{}.{}", schema_name, table_name)
                    };
                    self.er_diagram.focus_table(&key, Vec2::new(780.0, 520.0));
                }
            });
        });

        ui.add_space(6.0);

        match subtab {
            TableBrowserSubTab::Data => {
                // Visual WHERE Filter + Row Limit bar (no SQL editor clutter!)
                let mut run_filter = false;
                let mut current_where = String::new();
                let mut current_limit = 200usize;

                let tab_id = self.tabs[tab_idx].id;
                if let TabKind::TableBrowser {
                    where_clause,
                    row_limit,
                    ..
                } = &mut self.tabs[tab_idx].kind
                {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("WHERE").monospace().strong().color(p.accent));
                        let edit = ui.add(
                            egui::TextEdit::singleline(where_clause)
                                .hint_text("Optional SQL filter (e.g. status = 'Delivered' AND total_amount > 500)")
                                .desired_width((ui.available_width() - 260.0).max(180.0)),
                        );
                        if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            run_filter = true;
                        }
                        egui::ComboBox::from_id_salt(("tbl_limit", tab_id))
                            .selected_text(if *row_limit == 0 {
                                "All rows".into()
                            } else {
                                format!("Limit {}", row_limit)
                            })
                            .width(90.0)
                            .show_ui(ui, |ui| {
                                for n in [100usize, 200, 500, 1000, 0] {
                                    let lbl = if n == 0 {
                                        "All rows".into()
                                    } else {
                                        format!("Limit {}", n)
                                    };
                                    if ui.selectable_value(row_limit, n, lbl).changed() {
                                        run_filter = true;
                                    }
                                }
                            });
                        if accent_button(ui, p, "Apply / Refresh").clicked() {
                            run_filter = true;
                        }
                    });
                    current_where = where_clause.clone();
                    current_limit = *row_limit;
                }

                if run_filter {
                    requery_sql = Some(self.build_table_browse_sql(
                        &schema_name,
                        &table_name,
                        &current_where,
                        current_limit,
                    ));
                }

                ui.add_space(6.0);
                self.tabs[tab_idx].result_view = ResultViewTab::DataGrid;
                self.render_results_pane(ctx, ui, p, false);
            }

            TableBrowserSubTab::Structure => {
                let tbl_opt = self
                    .schema
                    .tables
                    .iter()
                    .find(|t| t.name.eq_ignore_ascii_case(&table_name))
                    .cloned();

                ScrollArea::vertical().show(ui, |ui| {
                    if let Some(tbl) = tbl_opt {
                        card_frame(p).show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("Columns ({})", tbl.columns.len()))
                                    .strong()
                                    .size(14.0),
                            );
                            ui.add_space(6.0);
                            egui::Grid::new("tbl_structure_grid")
                                .striped(true)
                                .spacing([18.0, 6.0])
                                .show(ui, |ui| {
                                    for h in ["Key", "Column Name", "Data Type", "Nullable", "Default"]
                                    {
                                        ui.label(RichText::new(h).strong().color(p.text_muted));
                                    }
                                    ui.end_row();

                                    for col in &tbl.columns {
                                        ui.horizontal(|ui| {
                                            if col.is_primary_key {
                                                pill_badge(ui, "PK", p.warning_soft, p.gold);
                                            }
                                            if col.is_foreign_key {
                                                pill_badge(ui, "FK", p.accent_soft, p.accent);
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
                                            RichText::new(if col.nullable { "NULL" } else { "NOT NULL" })
                                                .size(11.5)
                                                .color(if col.nullable {
                                                    p.text_muted
                                                } else {
                                                    p.text_primary
                                                }),
                                        );
                                        ui.label(
                                            RichText::new(
                                                col.default_value.as_deref().unwrap_or("—"),
                                            )
                                            .monospace()
                                            .size(11.5)
                                            .color(p.text_secondary),
                                        );
                                        ui.end_row();
                                    }
                                });
                        });

                        ui.add_space(10.0);

                        // Relationships referencing or referenced by this table
                        let rels: Vec<_> = self
                            .schema
                            .foreign_keys
                            .iter()
                            .filter(|fk| {
                                fk.from_table.eq_ignore_ascii_case(&tbl.name)
                                    || fk.to_table.eq_ignore_ascii_case(&tbl.name)
                            })
                            .cloned()
                            .collect();

                        card_frame(p).show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("Foreign Key Relationships ({})", rels.len()))
                                    .strong()
                                    .size(14.0),
                            );
                            ui.add_space(6.0);
                            if rels.is_empty() {
                                ui.label(
                                    RichText::new("No foreign key constraints on this table.")
                                        .color(p.text_muted),
                                );
                            } else {
                                for fk in rels {
                                    ui.horizontal(|ui| {
                                        let is_outgoing =
                                            fk.from_table.eq_ignore_ascii_case(&tbl.name);
                                        pill_badge(
                                            ui,
                                            if is_outgoing { "OUTGOING" } else { "INCOMING" },
                                            if is_outgoing { p.accent_soft } else { p.purple_soft },
                                            if is_outgoing { p.accent } else { p.purple },
                                        );
                                        ui.label(
                                            RichText::new(format!(
                                                "{}.{}  -->  {}.{}",
                                                fk.from_table,
                                                fk.from_column,
                                                fk.to_table,
                                                fk.to_column
                                            ))
                                            .monospace()
                                            .size(12.0),
                                        );
                                        let target_tbl = if is_outgoing {
                                            (fk.to_schema.clone(), fk.to_table.clone())
                                        } else {
                                            (fk.from_schema.clone(), fk.from_table.clone())
                                        };
                                        if ui
                                            .small_button(format!("Open {}", target_tbl.1))
                                            .clicked()
                                        {
                                            jump_to_table = Some(target_tbl);
                                        }
                                    });
                                }
                            }
                        });
                    }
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
        }

        if let Some(sql) = requery_sql {
            self.tabs[tab_idx].sql = sql;
            self.run_active_tab_query();
        }
        if let Some((title, sql)) = open_in_sql {
            self.open_sql_tab(title, sql, false);
        }
        if let Some((s, t)) = jump_to_table {
            self.open_table_browser(s, t);
        }
    }

    /// Rich SQL Script Editor Tab with draggable splitter between Editor and Results.
    fn render_sql_script_tab(&mut self, ctx: &Context, ui: &mut Ui, p: &StudioPalette) {
        let mut trigger_run = false;
        let mut trigger_explain = false;
        let mut save_snippet_sql: Option<String> = None;

        if let Some(tab) = self.tabs.get_mut(self.active_tab_idx) {
            ui.horizontal_wrapped(|ui| {
                if accent_button(ui, p, "Run (Ctrl+Enter)").clicked() {
                    trigger_run = true;
                }
                if ui.button("Explain").clicked() {
                    trigger_explain = true;
                }
                if ui.button("Format SQL").clicked() {
                    tab.sql = format_sql(&tab.sql);
                }
                if ui
                    .selectable_label(tab.show_autocomplete, "Autocomplete")
                    .clicked()
                {
                    tab.show_autocomplete = !tab.show_autocomplete;
                }
                if ui.button("Save Snippet").clicked() && !tab.sql.trim().is_empty() {
                    save_snippet_sql = Some(tab.sql.clone());
                }
                if ui.button("Clear").clicked() {
                    tab.sql.clear();
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(res) = &tab.result {
                        ui.label(RichText::new(&res.message).size(11.5).color(p.success));
                    }
                });
            });
        }

        if trigger_run {
            self.run_active_tab_query();
        }
        if trigger_explain {
            self.explain_active_tab_query();
        }
        if let Some(sql) = save_snippet_sql {
            let n = self.snippets.len() + 1;
            self.snippets.insert(
                0,
                SqlSnippet {
                    title: format!("Saved Query #{}", n),
                    category: "Custom".into(),
                    description: "Saved from SQL Workbench".into(),
                    sql,
                },
            );
            self.show_right_drawer = true;
            self.right_drawer_tab = RightDrawerTab::Snippets;
            self.status_toast = Some(("Saved query to Snippets.".into(), false));
        }

        ui.add_space(5.0);

        let max_editor_h = (ui.available_height() - 190.0).max(120.0);
        let palette_copy = *p;
        if let Some(tab) = self.tabs.get_mut(self.active_tab_idx) {
            tab.editor_height = tab.editor_height.clamp(95.0, max_editor_h);
            let editor_h = tab.editor_height;

            egui::Frame::NONE
                .fill(p.editor_bg)
                .stroke(Stroke::new(1.0_f32, p.card_border))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    ScrollArea::vertical()
                        .id_salt(("sql_editor_scroll", tab.id))
                        .max_height(editor_h)
                        .show(ui, |ui| {
                            let mut layouter = |ui: &Ui, string: &str, wrap_width: f32| {
                                let job = highlight_sql(string, &palette_copy, wrap_width);
                                ui.fonts(|f| f.layout_job(job))
                            };
                            let resp = ui.add_sized(
                                [ui.available_width(), editor_h - 10.0],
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

            // Interactive autocomplete strip
            if tab.show_autocomplete {
                let (prefix, suggestions) = autocomplete_suggestions(&tab.sql, &self.schema);
                if !suggestions.is_empty() {
                    ui.add_space(3.0);
                    egui::Frame::NONE
                        .fill(p.subtle_bg)
                        .stroke(Stroke::new(1.0_f32, p.card_border))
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

            // Draggable horizontal splitter handle between SQL Editor & Results Grid!
            let (split_rect, split_resp) = ui.allocate_exact_size(
                Vec2::new(ui.available_width(), 8.0),
                Sense::drag(),
            );
            let hovered = split_resp.hovered() || split_resp.dragged();
            if hovered {
                ctx.set_cursor_icon(egui::CursorIcon::ResizeVertical);
            }
            let handle_rect = egui::Rect::from_center_size(
                split_rect.center(),
                Vec2::new(if hovered { 80.0 } else { 44.0 }, 3.0),
            );
            ui.painter().rect_filled(
                handle_rect,
                CornerRadius::same(2),
                if hovered { p.accent } else { p.card_border },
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
        let mut preview_commit_tab: Option<u64> = None;
        let mut export_action: Option<(&'static str, bool)> = None;

        let Some(tab_idx) = (self.active_tab_idx < self.tabs.len()).then_some(self.active_tab_idx)
        else {
            return;
        };

        if let Some(err) = self.tabs[tab_idx].error.clone() {
            egui::Frame::NONE
                .fill(p.danger_soft)
                .stroke(Stroke::new(1.0_f32, p.danger.gamma_multiply(0.6)))
                .corner_radius(CornerRadius::same(7))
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
            .active_profile
            .as_ref()
            .is_some_and(|prof| prof.read_only);
        {
            let tab = &mut self.tabs[tab_idx];
            ui.horizontal_wrapped(|ui| {
                if show_mode_tabs {
                    for (mode, lbl) in [
                        (ResultViewTab::DataGrid, "Data Grid"),
                        (ResultViewTab::Charts, "Auto-Charts"),
                        (ResultViewTab::Profiler, "Column Profiler"),
                        (ResultViewTab::JsonView, "JSON View"),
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
                            .hint_text("Filter displayed rows...")
                            .desired_width(165.0),
                    );

                    let editable = tab
                        .result
                        .as_ref()
                        .is_some_and(|r| r.source_table.is_some())
                        && !is_read_only;
                    if editable {
                        ui.checkbox(&mut tab.edit_mode, "Inline Edit");
                        if tab.edit_mode && ui.small_button("+ Add Row").clicked() {
                            tab.staged_inserts.push(BTreeMap::new());
                        }
                    }

                    let staged = tab.staged_count();
                    if staged > 0 {
                        if accent_button(ui, p, &format!("Commit ({})", staged)).clicked() {
                            preview_commit_tab = Some(tab.id);
                        }
                        if ui.small_button("Discard").clicked() {
                            tab.clear_staged();
                        }
                    }
                }

                if let Some(res) = &tab.result {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.menu_button("Export", |ui| {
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
                        if !show_mode_tabs {
                            ui.label(
                                RichText::new(&res.message)
                                    .size(11.5)
                                    .color(p.text_muted),
                            );
                        }
                    });
                }
            });
        }

        if let Some(tid) = preview_commit_tab {
            match self.build_staged_sql(&self.tabs[tab_idx]) {
                Ok(stmts) if !stmts.is_empty() => {
                    self.pending_sql_preview = Some((tid, stmts));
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
                    .active_profile
                    .as_ref()
                    .map(|p| p.engine)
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
                    card_frame(p).show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.add_space(28.0);
                            ui.label(
                                RichText::new("Run a query or click any table on the left to inspect data")
                                    .color(p.text_muted),
                            );
                            ui.add_space(28.0);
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
                let avail_h = ui.available_height().max(150.0);

                card_frame(p).inner_margin(Margin::same(6)).show(ui, |ui| {
                    let mut builder = TableBuilder::new(ui)
                        .striped(true)
                        .resizable(true)
                        .cell_layout(Layout::left_to_right(Align::Center))
                        .min_scrolled_height(avail_h - 14.0)
                        .column(Column::exact(if edit_mode { 56.0 } else { 40.0 }));

                    for _ in 0..col_count {
                        builder = builder.column(Column::initial(150.0).at_least(80.0));
                    }

                    builder
                        .header(28.0, |mut header| {
                            header.col(|ui| {
                                ui.label(RichText::new("#").size(11.0).color(p.text_muted));
                            });
                            for (ci, col_name) in res.columns.iter().enumerate() {
                                header.col(|ui| {
                                    let arrow = if tab.grid_sort_col == Some(ci) {
                                        if tab.grid_sort_asc { " ^" } else { " v" }
                                    } else {
                                        ""
                                    };
                                    if ui
                                        .add(
                                            egui::Label::new(
                                                RichText::new(format!("{}{}", col_name, arrow))
                                                    .strong()
                                                    .size(12.0),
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
                            body.rows(27.0, total_display, |mut row| {
                                let idx = row.index();
                                if idx >= visible_rows.len() {
                                    let ins_idx = idx - visible_rows.len();
                                    row.col(|ui| {
                                        pill_badge(ui, "NEW", p.success_soft, p.success);
                                    });
                                    for ci in 0..col_count {
                                        row.col(|ui| {
                                            let entry =
                                                tab.staged_inserts[ins_idx].entry(ci).or_default();
                                            ui.add(
                                                egui::TextEdit::singleline(entry)
                                                    .hint_text("NULL")
                                                    .desired_width(ui.available_width()),
                                            );
                                        });
                                    }
                                    return;
                                }

                                let orig_row = visible_rows[idx];
                                let is_deleted = tab.staged_deletes.contains(&orig_row);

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
                                                    tab.staged_updates.remove(&(orig_row, ci));
                                                } else {
                                                    tab.staged_updates.insert((orig_row, ci), val);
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
                                            let mut rt = RichText::new(text).size(12.0);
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
                                        }
                                    });
                                }
                            });
                        });
                });
            }

            ResultViewTab::Charts => {
                let tab = &mut self.tabs[tab_idx];
                if let Some(res) = &tab.result {
                    render_result_charts(ui, res, &mut tab.chart_cfg, p);
                } else {
                    ui.label(RichText::new("Run a query first to chart results.").color(p.text_muted));
                }
            }

            ResultViewTab::Profiler => {
                if let Some(res) = &self.tabs[tab_idx].result {
                    render_column_profiler(ui, res, p);
                } else {
                    ui.label(
                        RichText::new("Run a query first to profile columns.").color(p.text_muted),
                    );
                }
            }

            ResultViewTab::JsonView => {
                if let Some(res) = &self.tabs[tab_idx].result {
                    let preview_json = to_json(res);
                    card_frame(p).show(ui, |ui| {
                        ScrollArea::vertical().show(ui, |ui| {
                            ui.label(
                                RichText::new(preview_json)
                                    .monospace()
                                    .size(11.5)
                                    .color(p.text_secondary),
                            );
                        });
                    });
                } else {
                    ui.label(RichText::new("Run a query first to view JSON.").color(p.text_muted));
                }
            }

            ResultViewTab::ExplainPlan => {
                if let Some(plan) = &self.tabs[tab_idx].explain_result {
                    card_frame(p).show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("Query Execution Plan ({} ms)", plan.elapsed_ms))
                                .strong()
                                .color(p.accent),
                        );
                        ui.separator();
                        ScrollArea::vertical().show(ui, |ui| {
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
                    card_frame(p).show(ui, |ui| {
                        ui.label(
                            RichText::new("Click 'Explain' to inspect the database query plan.")
                                .color(p.text_muted),
                        );
                    });
                }
            }
        }

        if let Some((r, c)) = cell_clicked {
            self.tabs[tab_idx].selected_cell = Some((r, c));
            self.show_right_drawer = true;
            self.right_drawer_tab = RightDrawerTab::CellInspector;
        }
    }

    // ==================== RIGHT DRAWER (INSPECTOR / SNIPPETS / HISTORY) ====================

    fn render_right_drawer(&mut self, ctx: &Context, p: &StudioPalette) {
        if !self.show_right_drawer {
            return;
        }

        let mut load_sql: Option<(String, String, bool)> = None;

        egui::SidePanel::right("studio_right_drawer")
            .resizable(true)
            .default_width(310.0)
            .min_width(250.0)
            .max_width(480.0)
            .frame(
                egui::Frame::NONE
                    .fill(p.sidebar_bg)
                    .stroke(Stroke::new(1.0_f32, p.card_border))
                    .inner_margin(Margin::same(12)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    for (tab, lbl) in [
                        (RightDrawerTab::CellInspector, "Cell"),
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
                        let tab = self.tabs.get(self.active_tab_idx);
                        let cell_info = tab.and_then(|t| {
                            let (r, c) = t.selected_cell?;
                            let res = t.result.as_ref()?;
                            let col_name = res.columns.get(c)?.clone();
                            let cell = res.rows.get(r)?.get(c)?.clone();
                            let row = res.rows.get(r)?.clone();
                            Some((r, col_name, cell, res.columns.clone(), row))
                        });

                        if let Some((row_idx, col_name, cell, cols, row)) = cell_info {
                            ui.label(
                                RichText::new(format!("Row {} — {}", row_idx + 1, col_name))
                                    .strong()
                                    .color(p.text_primary),
                            );
                            ui.add_space(6.0);
                            let raw_text = cell.display_text();
                            ui.horizontal(|ui| {
                                if ui.small_button("Copy Value").clicked() {
                                    ctx.copy_text(raw_text.clone());
                                    self.status_toast = Some(("Copied cell value.".into(), false));
                                }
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
                            ui.add_space(8.0);

                            let pretty_json = serde_json::from_str::<serde_json::Value>(&raw_text)
                                .ok()
                                .and_then(|v| serde_json::to_string_pretty(&v).ok());
                            if pretty_json.is_some() {
                                pill_badge(ui, "JSON PRETTY-PRINT", p.accent_soft, p.accent);
                                ui.add_space(4.0);
                            }

                            card_frame(p).show(ui, |ui| {
                                ScrollArea::vertical().show(ui, |ui| {
                                    ui.label(
                                        RichText::new(pretty_json.unwrap_or(raw_text))
                                            .monospace()
                                            .size(12.0)
                                            .color(p.text_primary),
                                    );
                                });
                            });
                        } else {
                            ui.label(
                                RichText::new(
                                    "Click any cell in the Data Grid to inspect long text or pretty-print JSON payloads.",
                                )
                                .size(12.0)
                                .color(p.text_muted),
                            );
                        }
                    }

                    RightDrawerTab::Snippets => {
                        ScrollArea::vertical().show(ui, |ui| {
                            for snip in &self.snippets {
                                card_frame(p).inner_margin(Margin::same(10)).show(ui, |ui| {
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
                                card_frame(p).inner_margin(Margin::same(8)).show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let (bg, fg, lbl) = if entry.success {
                                            (p.success_soft, p.success, "OK")
                                        } else {
                                            (p.danger_soft, p.danger, "ERR")
                                        };
                                        pill_badge(ui, lbl, bg, fg);
                                        ui.label(
                                            RichText::new(format!(
                                                "{}  •  {} ms  •  {} rows",
                                                entry.timestamp, entry.elapsed_ms, entry.row_count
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
            self.open_sql_tab(title, sql, run_now);
        }
    }

    // ==================== DBEAVER-STYLE VISUAL CONNECTION WIZARD ====================

    fn render_modals(&mut self, ctx: &Context, p: &StudioPalette) {
        if self.show_conn_modal {
            let mut open = self.show_conn_modal;
            let mut connect_now: Option<ConnectionProfile> = None;

            egui::Window::new("Connection Manager")
                .open(&mut open)
                .collapsible(false)
                .resizable(true)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .default_width(820.0)
                .default_height(570.0)
                .show(ctx, |ui| {
                    // Top: Visual Database Engine Cards (DBeaver-style picker!)
                    ui.label(
                        RichText::new("Select Database Engine (New Connection)")
                            .size(12.0)
                            .strong()
                            .color(p.text_muted),
                    );
                    ui.add_space(4.0);
                    ui.columns(4, |cols| {
                        let cards = [
                            (EngineKind::Postgres, "PostgreSQL", "Port 5432 • TLS/SSL"),
                            (EngineKind::MySql, "MySQL / MariaDB", "Port 3306 • TLS/SSL"),
                            (EngineKind::MsSql, "SQL Server", "Port 1433 • TDS/TLS"),
                            (EngineKind::Sqlite, "SQLite", "Local File • Bundled"),
                        ];
                        for (i, (eng, title, desc)) in cards.into_iter().enumerate() {
                            let active = self.editing_profile.engine == eng;
                            let ec = p.engine_color(eng);
                            let resp = egui::Frame::NONE
                                .fill(if active { p.card_hover_bg } else { p.subtle_bg })
                                .stroke(Stroke::new(
                                    if active { 1.6_f32 } else { 1.0_f32 },
                                    if active { ec } else { p.card_border },
                                ))
                                .corner_radius(CornerRadius::same(7))
                                .inner_margin(Margin::symmetric(10, 7))
                                .show(&mut cols[i], |ui| {
                                    ui.horizontal(|ui| {
                                        pill_badge(
                                            ui,
                                            eng.short_badge(),
                                            ec.gamma_multiply(0.22),
                                            ec,
                                        );
                                        ui.label(RichText::new(title).strong().size(12.5));
                                    });
                                    ui.label(RichText::new(desc).size(10.5).color(p.text_muted));
                                })
                                .response
                                .interact(Sense::click());
                            if resp.clicked() {
                                self.editing_profile = ConnectionProfile::new_default(eng);
                                self.conn_form_tab = ConnFormTab::General;
                                self.test_result = None;
                            }
                        }
                    });

                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(6.0);

                    ui.columns(2, |cols| {
                        // Left: Saved Profiles + Quick Docker / Sample / Import / Export actions
                        cols[0].vertical(|ui| {
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .small_button("Load Docker Dev DBs")
                                    .on_hover_text("Add local Docker Postgres (:5439), MySQL (:3309), and MSSQL (:1439)")
                                    .clicked()
                                {
                                    self.add_or_refresh_docker_profiles();
                                }
                                if ui.small_button("Reset Sample SQLite").clicked() {
                                    let sp = sample_db_path();
                                    if create_sample_database(&sp).is_ok() {
                                        let mut prof =
                                            ConnectionProfile::new_default(EngineKind::Sqlite);
                                        prof.id = "sample_ecommerce_sqlite".into();
                                        prof.name = "Sample E-Commerce (SQLite)".into();
                                        prof.environment = EnvironmentTag::Local;
                                        prof.file_path = sp.to_string_lossy().to_string();
                                        self.editing_profile = prof;
                                        self.test_result = Some((
                                            true,
                                            "Recreated Sample E-Commerce SQLite DB.".into(),
                                        ));
                                    }
                                }
                            });
                            ui.horizontal(|ui| {
                                if ui.small_button("Export JSON").clicked() {
                                    if let Some(path) = rfd::FileDialog::new()
                                        .set_file_name("dataforge-connections.json")
                                        .add_filter("JSON", &["json"])
                                        .save_file()
                                    {
                                        match export_connections_to(&path, &self.profiles) {
                                            Ok(()) => {
                                                self.test_result = Some((
                                                    true,
                                                    format!("Exported profiles to {}", path.display()),
                                                ));
                                            }
                                            Err(e) => self.test_result = Some((false, e)),
                                        }
                                    }
                                }
                                if ui.small_button("Import JSON").clicked() {
                                    if let Some(path) = rfd::FileDialog::new()
                                        .add_filter("JSON", &["json"])
                                        .pick_file()
                                    {
                                        match import_connections_from(&path) {
                                            Ok(imported) => {
                                                let n = imported.len();
                                                self.profiles.extend(imported);
                                                let _ = save_connections(&self.profiles);
                                                self.test_result = Some((
                                                    true,
                                                    format!("Imported {} profile(s).", n),
                                                ));
                                            }
                                            Err(e) => self.test_result = Some((false, e)),
                                        }
                                    }
                                }
                            });

                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(format!("Saved Profiles ({})", self.profiles.len()))
                                    .strong()
                                    .size(12.5),
                            );
                            ScrollArea::vertical()
                                .id_salt("wizard_saved_list")
                                .max_height(330.0)
                                .show(ui, |ui| {
                                    for prof in &self.profiles {
                                        let sel = prof.id == self.editing_profile.id;
                                        let resp = egui::Frame::NONE
                                            .fill(if sel { p.card_hover_bg } else { p.subtle_bg })
                                            .stroke(Stroke::new(
                                                1.0_f32,
                                                if sel { p.accent } else { p.card_border },
                                            ))
                                            .corner_radius(CornerRadius::same(6))
                                            .inner_margin(Margin::same(8))
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    let ec = p.engine_color(prof.engine);
                                                    pill_badge(
                                                        ui,
                                                        prof.engine.short_badge(),
                                                        ec.gamma_multiply(0.22),
                                                        ec,
                                                    );
                                                    let (eb, ef) = p.env_colors(prof.environment);
                                                    pill_badge(ui, prof.environment.label(), eb, ef);
                                                    ui.label(RichText::new(&prof.name).strong());
                                                });
                                                ui.label(
                                                    RichText::new(prof.summary_endpoint())
                                                        .size(11.0)
                                                        .color(p.text_muted),
                                                );
                                            })
                                            .response
                                            .interact(Sense::click());
                                        if resp.clicked() {
                                            self.editing_profile = prof.clone();
                                            self.test_result = None;
                                        }
                                        ui.add_space(4.0);
                                    }
                                });
                        });

                        // Right: Clean Tabbed Configuration Form
                        cols[1].vertical(|ui| {
                            ui.horizontal(|ui| {
                                for (ft, lbl) in [
                                    (ConnFormTab::General, "General"),
                                    (ConnFormTab::Security, "SSL & Safety"),
                                    (ConnFormTab::SshTunnel, "SSH Tunnel"),
                                    (ConnFormTab::PasteUri, "Paste URI"),
                                ] {
                                    if ui.selectable_label(self.conn_form_tab == ft, lbl).clicked() {
                                        self.conn_form_tab = ft;
                                    }
                                }
                            });
                            ui.separator();
                            ui.add_space(6.0);

                            ScrollArea::vertical()
                                .id_salt("wizard_form_scroll")
                                .max_height(335.0)
                                .show(ui, |ui| match self.conn_form_tab {
                                    ConnFormTab::General => {
                                        egui::Grid::new("conn_general_grid")
                                            .num_columns(2)
                                            .spacing([12.0, 8.0])
                                            .show(ui, |ui| {
                                                ui.label("Connection Name:");
                                                ui.text_edit_singleline(
                                                    &mut self.editing_profile.name,
                                                );
                                                ui.end_row();

                                                ui.label("Environment:");
                                                egui::ComboBox::from_id_salt("wiz_env")
                                                    .selected_text(
                                                        self.editing_profile.environment.label(),
                                                    )
                                                    .show_ui(ui, |ui| {
                                                        for env in EnvironmentTag::all() {
                                                            ui.selectable_value(
                                                                &mut self
                                                                    .editing_profile
                                                                    .environment,
                                                                env,
                                                                env.label(),
                                                            );
                                                        }
                                                    });
                                                ui.end_row();

                                                if self.editing_profile.engine == EngineKind::Sqlite
                                                {
                                                    ui.label("SQLite File:");
                                                    ui.horizontal(|ui| {
                                                        ui.text_edit_singleline(
                                                            &mut self.editing_profile.file_path,
                                                        );
                                                        if ui.small_button("Browse...").clicked() {
                                                            if let Some(f) = rfd::FileDialog::new()
                                                                .add_filter(
                                                                    "SQLite DB",
                                                                    &["sqlite", "sqlite3", "db"],
                                                                )
                                                                .pick_file()
                                                            {
                                                                self.editing_profile.file_path =
                                                                    f.to_string_lossy().to_string();
                                                            }
                                                        }
                                                    });
                                                    ui.end_row();
                                                } else {
                                                    ui.label("Host:");
                                                    ui.text_edit_singleline(
                                                        &mut self.editing_profile.host,
                                                    );
                                                    ui.end_row();

                                                    ui.label("Port:");
                                                    let mut port_s =
                                                        self.editing_profile.port.to_string();
                                                    if ui.text_edit_singleline(&mut port_s).changed()
                                                    {
                                                        if let Ok(v) = port_s.parse::<u16>() {
                                                            self.editing_profile.port = v;
                                                        }
                                                    }
                                                    ui.end_row();

                                                    ui.label("Database:");
                                                    ui.text_edit_singleline(
                                                        &mut self.editing_profile.database,
                                                    );
                                                    ui.end_row();

                                                    ui.label("Username:");
                                                    ui.text_edit_singleline(
                                                        &mut self.editing_profile.username,
                                                    );
                                                    ui.end_row();

                                                    ui.label("Password:");
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self.editing_profile.password,
                                                        )
                                                        .password(true),
                                                    );
                                                    ui.end_row();
                                                }
                                            });
                                    }

                                    ConnFormTab::Security => {
                                        ui.checkbox(
                                            &mut self.editing_profile.read_only,
                                            "Enable Read-Only Guard (block INSERT/UPDATE/DELETE/DROP)",
                                        );
                                        ui.add_space(6.0);
                                        ui.checkbox(
                                            &mut self.editing_profile.save_password,
                                            "Remember password in local profile store",
                                        );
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
                                                "Trust self-signed server certificate (recommended for local Docker/Dev)",
                                            );
                                        }
                                    }

                                    ConnFormTab::SshTunnel => {
                                        if self.editing_profile.engine == EngineKind::Sqlite {
                                            ui.label(
                                                RichText::new(
                                                    "SSH tunneling applies to network engines (PostgreSQL, MySQL, MSSQL).",
                                                )
                                                .color(p.text_muted),
                                            );
                                        } else {
                                            ui.checkbox(
                                                &mut self.editing_profile.ssh_tunnel.enabled,
                                                "Connect through an SSH jump host (`ssh -N -L`)",
                                            );
                                            ui.add_space(6.0);
                                            if self.editing_profile.ssh_tunnel.enabled {
                                                egui::Grid::new("wiz_ssh_grid")
                                                    .num_columns(2)
                                                    .spacing([10.0, 6.0])
                                                    .show(ui, |ui| {
                                                        ui.label("SSH Host:");
                                                        ui.text_edit_singleline(
                                                            &mut self
                                                                .editing_profile
                                                                .ssh_tunnel
                                                                .ssh_host,
                                                        );
                                                        ui.end_row();

                                                        ui.label("SSH Port:");
                                                        let mut sp = self
                                                            .editing_profile
                                                            .ssh_tunnel
                                                            .ssh_port
                                                            .to_string();
                                                        if ui.text_edit_singleline(&mut sp).changed()
                                                        {
                                                            if let Ok(v) = sp.parse::<u16>() {
                                                                self.editing_profile
                                                                    .ssh_tunnel
                                                                    .ssh_port = v;
                                                            }
                                                        }
                                                        ui.end_row();

                                                        ui.label("SSH User:");
                                                        ui.text_edit_singleline(
                                                            &mut self
                                                                .editing_profile
                                                                .ssh_tunnel
                                                                .ssh_user,
                                                        );
                                                        ui.end_row();

                                                        ui.label("Private Key:");
                                                        ui.horizontal(|ui| {
                                                            ui.text_edit_singleline(
                                                                &mut self
                                                                    .editing_profile
                                                                    .ssh_tunnel
                                                                    .identity_file,
                                                            );
                                                            if ui.small_button("Key...").clicked() {
                                                                if let Some(f) =
                                                                    rfd::FileDialog::new()
                                                                        .pick_file()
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
                                                        if ui.text_edit_singleline(&mut lp).changed()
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

                                    ConnFormTab::PasteUri => {
                                        ui.label(
                                            RichText::new(
                                                "Paste any database connection URI to auto-fill all fields:",
                                            )
                                            .size(12.0)
                                            .color(p.text_secondary),
                                        );
                                        ui.add_space(6.0);
                                        ui.add(
                                            egui::TextEdit::multiline(&mut self.uri_input)
                                                .hint_text(
                                                    "postgres://forge:ForgePass123!@127.0.0.1:5439/dataforge_demo?sslmode=prefer",
                                                )
                                                .desired_rows(3)
                                                .desired_width(ui.available_width()),
                                        );
                                        ui.add_space(6.0);
                                        if accent_button(ui, p, "Parse URI into Profile").clicked()
                                        {
                                            match parse_connection_uri(&self.uri_input) {
                                                Ok(parsed) => {
                                                    self.editing_profile = parsed;
                                                    self.conn_form_tab = ConnFormTab::General;
                                                    self.test_result = Some((
                                                        true,
                                                        "Parsed URI cleanly into form fields."
                                                            .into(),
                                                    ));
                                                }
                                                Err(e) => self.test_result = Some((false, e)),
                                            }
                                        }
                                    }
                                });

                            ui.add_space(6.0);
                            if self.testing_conn {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label("Testing connection...");
                                });
                            } else if let Some((ok, msg)) = &self.test_result {
                                ui.label(
                                    RichText::new(msg)
                                        .size(12.0)
                                        .color(if *ok { p.success } else { p.danger }),
                                );
                            }

                            ui.add_space(8.0);
                            ui.separator();
                            ui.horizontal(|ui| {
                                if ui.button("Test Connection").clicked() {
                                    self.testing_conn = true;
                                    self.test_result = None;
                                    let _ = self.cmd_tx.send(DbCommand::TestConnection {
                                        profile: self.editing_profile.clone(),
                                    });
                                }

                                if self.profiles.iter().any(|x| x.id == self.editing_profile.id)
                                    && danger_button(ui, p, "Delete").clicked()
                                {
                                    self.profiles.retain(|x| x.id != self.editing_profile.id);
                                    let _ = save_connections(&self.profiles);
                                    self.editing_profile = self
                                        .profiles
                                        .first()
                                        .cloned()
                                        .unwrap_or_else(|| {
                                            ConnectionProfile::new_default(EngineKind::Postgres)
                                        });
                                }

                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if accent_button(ui, p, "Save & Connect").clicked() {
                                        self.upsert_editing_profile();
                                        connect_now = Some(self.editing_profile.clone());
                                    }
                                    if ui.button("Save").clicked() {
                                        self.upsert_editing_profile();
                                        self.test_result =
                                            Some((true, "Connection profile saved.".into()));
                                    }
                                });
                            });
                        });
                    });
                });

            self.show_conn_modal = open;
            if let Some(prof) = connect_now {
                self.show_conn_modal = false;
                self.connect_profile(prof);
            }
        }

        // 2. Staged Grid Mutation SQL Preview & Commit Confirmation Modal
        if let Some((tab_id, statements)) = self.pending_sql_preview.clone() {
            let mut commit_now = false;
            let mut cancel = false;

            egui::Window::new("Review & Commit Staged Changes")
                .collapsible(false)
                .resizable(true)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .default_width(540.0)
                .show(ctx, |ui| {
                    ui.label(
                        RichText::new(format!(
                            "The following {} SQL statement(s) will be executed:",
                            statements.len()
                        ))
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
                    tab_id,
                    statements,
                    refresh_sql,
                });
                self.pending_sql_preview = None;
            } else if cancel {
                self.pending_sql_preview = None;
            }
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

impl eframe::App for DataForgeApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.process_db_events();
        let palette = StudioPalette::for_mode(self.dark_mode);

        self.render_top_bar(ctx, &palette);
        self.render_status_bar(ctx, &palette);
        self.render_database_navigator(ctx, &palette);
        self.render_right_drawer(ctx, &palette);

        let mut er_open_table: Option<(String, String)> = None;
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(palette.canvas_bg)
                    .inner_margin(Margin::same(12)),
            )
            .show(ctx, |ui| match self.workspace_mode {
                CenterWorkspaceMode::SqlWorkbench => {
                    self.render_workbench(ctx, ui, &palette);
                }
                CenterWorkspaceMode::ErDiagram => {
                    if let ErDiagramAction::OpenTableQuery { schema, table } =
                        self.er_diagram.render(ui, &self.schema, &palette)
                    {
                        er_open_table = Some((schema, table));
                    }
                }
            });

        if let Some((schema, table)) = er_open_table {
            self.open_table_browser(schema, table);
        }

        self.render_modals(ctx, &palette);
    }
}
