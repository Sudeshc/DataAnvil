// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::charts::{render_column_profiler, render_result_charts, ChartConfig};
use crate::connections::{
    export_connections_to, import_connections_from, load_connections, load_history,
    parse_connection_uri, sample_db_path, save_connections, save_history,
};
use crate::db::sqlite::create_sample_database;
use crate::db::{spawn_db_worker, DbCommand, DbEvent};
use crate::er_diagram::{ErDiagramAction, ErDiagramState};
use crate::export::{to_csv, to_json, to_markdown, to_sql_inserts};
use crate::models::{
    CellValue, CenterWorkspaceMode, ConnectionProfile, EngineKind, EnvironmentTag, QueryHistoryEntry,
    QueryResult, ResultViewTab, RightDrawerTab, SchemaGraph, SqlSnippet, SslMode,
};
use crate::sql_editor::{
    autocomplete_suggestions, default_snippets, format_sql, highlight_sql,
};
use crate::theme::{
    accent_button, apply_studio_theme, card_frame, configure_studio_fonts, danger_button,
    pill_badge, StudioPalette,
};
use egui::{
    Align, Color32, Context, CornerRadius, Layout, Margin, RichText, ScrollArea, Stroke, Ui,
};
use egui_extras::{Column, TableBuilder};
use std::collections::{BTreeMap, HashSet};
use std::sync::mpsc::{Receiver, Sender};

struct SqlTab {
    id: u64,
    title: String,
    sql: String,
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

impl SqlTab {
    fn new(id: u64, title: String, sql: String) -> Self {
        Self {
            id,
            title,
            sql,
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

    // Multi-tab SQL Workbench
    next_tab_id: u64,
    tabs: Vec<SqlTab>,
    active_tab_idx: usize,

    // Visual ER Diagram
    er_diagram: ErDiagramState,

    // History & Snippets
    history: Vec<QueryHistoryEntry>,
    history_filter: String,
    snippets: Vec<SqlSnippet>,

    // Connection Manager Modal
    show_conn_modal: bool,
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

        // First-run experience: automatically provision & open the Sample E-Commerce SQLite DB
        let auto_connect_profile: Option<ConnectionProfile> = if profiles.is_empty() {
            let sample_path = sample_db_path();
            if !sample_path.exists() {
                let _ = create_sample_database(&sample_path);
            }
            let mut sample = ConnectionProfile::new_default(EngineKind::Sqlite);
            sample.name = "Sample E-Commerce (SQLite)".into();
            sample.environment = EnvironmentTag::Local;
            sample.file_path = sample_path.to_string_lossy().to_string();
            profiles.push(sample.clone());
            let _ = save_connections(&profiles);
            Some(sample)
        } else {
            profiles.first().cloned()
        };

        let starter_sql = "-- Welcome to DataForge! Press Ctrl+Enter or F5 to execute.\n-- Switch between Grid, Auto-Charts, Column Profiler, JSON View, and ER Diagram.\n\nSELECT category, orders_count, units_sold, net_revenue\nFROM v_category_revenue\nORDER BY net_revenue DESC;";

        let editing_profile = profiles
            .first()
            .cloned()
            .unwrap_or_else(|| ConnectionProfile::new_default(EngineKind::Postgres));

        let mut app = Self {
            cmd_tx,
            evt_rx,
            dark_mode,
            workspace_mode: CenterWorkspaceMode::SqlWorkbench,
            show_right_drawer: true,
            right_drawer_tab: RightDrawerTab::Snippets,
            status_toast: None,
            profiles,
            active_profile: None,
            connecting: false,
            connection_latency_ms: None,
            schema: SchemaGraph::default(),
            explorer_filter: String::new(),
            next_tab_id: 2,
            tabs: vec![SqlTab::new(1, "Analytics.sql".into(), starter_sql.into())],
            active_tab_idx: 0,
            er_diagram: ErDiagramState::default(),
            history,
            history_filter: String::new(),
            snippets: default_snippets(),
            show_conn_modal: false,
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

    fn open_new_tab(&mut self, title: String, sql: String, auto_run: bool) {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(SqlTab::new(id, title, sql));
        self.active_tab_idx = self.tabs.len() - 1;
        self.workspace_mode = CenterWorkspaceMode::SqlWorkbench;
        if auto_run {
            self.run_active_tab_query();
        }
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

    fn build_staged_sql(&self, tab: &SqlTab) -> Result<Vec<String>, String> {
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

        // 1. Group updates per row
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
                            "Connected to {} ({}) in {} ms — {} tables discovered",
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

                    // Auto-run the initial showcase query on first connect to the Sample DB
                    if is_sample
                        && self
                            .tabs
                            .first()
                            .is_some_and(|t| t.result.is_none() && !t.running)
                    {
                        self.run_active_tab_query();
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
                    self.status_toast = Some(("Disconnected.".into(), false));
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

    // ==================== TOP BAR ====================

    fn render_top_bar(&mut self, ctx: &Context, p: &StudioPalette) {
        egui::TopBottomPanel::top("studio_top_bar")
            .frame(
                egui::Frame::NONE
                    .fill(p.sidebar_bg)
                    .stroke(Stroke::new(1.0_f32, p.card_border))
                    .inner_margin(Margin::symmetric(14, 8)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    // Brand emblem
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::hover());
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(6), p.accent);
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "DF",
                        egui::FontId::proportional(12.5),
                        p.accent_text,
                    );
                    ui.label(
                        RichText::new("DataForge")
                            .size(16.0)
                            .strong()
                            .color(p.text_primary),
                    );

                    ui.separator();

                    // Active Connection Status + Safety Environment Pill
                    if let Some(active) = self.active_profile.clone() {
                        let eng_color = p.engine_color(active.engine);
                        pill_badge(
                            ui,
                            active.engine.short_badge(),
                            eng_color.gamma_multiply(0.22),
                            eng_color,
                        );
                        let (env_bg, env_fg) = p.env_colors(active.environment);
                        pill_badge(ui, active.environment.label(), env_bg, env_fg);

                        ui.label(
                            RichText::new(&active.name)
                                .strong()
                                .color(p.text_primary),
                        );
                        if let Some(ms) = self.connection_latency_ms {
                            ui.label(
                                RichText::new(format!("{} ms", ms))
                                    .monospace()
                                    .size(11.0)
                                    .color(p.text_muted),
                            );
                        }

                        // Read-Only Guard toggle button
                        let ro_label = if active.read_only {
                            "READ-ONLY ON"
                        } else {
                            "Read/Write"
                        };
                        let ro_resp = if active.read_only {
                            ui.add(
                                egui::Button::new(
                                    RichText::new(ro_label).size(11.0).strong().color(p.warning),
                                )
                                .fill(p.warning_soft)
                                .stroke(Stroke::new(1.0_f32, p.warning.gamma_multiply(0.5))),
                            )
                        } else {
                            ui.small_button(ro_label)
                        };
                        if ro_resp
                            .on_hover_text("Toggle client-side Read-Only Guard (blocks INSERT/UPDATE/DELETE/DROP)")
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
                                let _ = self.cmd_tx.send(DbCommand::Connect { profile: updated });
                            }
                        }

                        if ui.small_button("Disconnect").clicked() {
                            let _ = self.cmd_tx.send(DbCommand::Disconnect);
                        }
                    } else if self.connecting {
                        ui.spinner();
                        ui.label(RichText::new("Connecting...").color(p.text_secondary));
                    } else {
                        pill_badge(ui, "DISCONNECTED", p.subtle_bg, p.text_muted);
                    }

                    ui.separator();

                    // Center Mode Switcher: SQL Workbench vs Visual ER Diagram
                    if ui
                        .selectable_label(
                            self.workspace_mode == CenterWorkspaceMode::SqlWorkbench,
                            "SQL Workbench",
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
                            .selectable_label(self.show_right_drawer, "Inspector / History")
                            .clicked()
                        {
                            self.show_right_drawer = !self.show_right_drawer;
                        }

                        if accent_button(ui, p, "+ Connections").clicked() {
                            self.show_conn_modal = true;
                            self.test_result = None;
                        }
                    });
                });

                // Production Environment Guard Banner
                if let Some(active) = &self.active_profile {
                    if active.environment == EnvironmentTag::Production {
                        ui.add_space(5.0);
                        egui::Frame::NONE
                            .fill(p.danger_soft)
                            .stroke(Stroke::new(1.0_f32, p.danger.gamma_multiply(0.6)))
                            .corner_radius(CornerRadius::same(5))
                            .inner_margin(Margin::symmetric(10, 4))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "PRODUCTION ENVIRONMENT ACTIVE: {} ({}) — double-check queries before executing.",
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

                if let Some((msg, is_err)) = self.status_toast.clone() {
                    ui.add_space(5.0);
                    let (bg, fg) = if is_err {
                        (p.danger_soft, p.danger)
                    } else {
                        (p.accent_soft, p.accent)
                    };
                    egui::Frame::NONE
                        .fill(bg)
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(msg).size(11.5).color(fg));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.small_button("Dismiss").clicked() {
                                        self.status_toast = None;
                                    }
                                });
                            });
                        });
                }
            });
    }

    // ==================== LEFT OBJECT EXPLORER ====================

    fn render_object_explorer(&mut self, ctx: &Context, p: &StudioPalette) {
        let mut connect_target: Option<ConnectionProfile> = None;
        let mut open_table_sql: Option<(String, String)> = None;
        let mut focus_er_table: Option<String> = None;

        egui::SidePanel::left("object_explorer")
            .resizable(true)
            .default_width(265.0)
            .min_width(210.0)
            .max_width(420.0)
            .frame(
                egui::Frame::NONE
                    .fill(p.sidebar_bg)
                    .stroke(Stroke::new(1.0_f32, p.card_border))
                    .inner_margin(Margin::same(10)),
            )
            .show(ctx, |ui| {
                // Saved Connections Header
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("CONNECTIONS")
                            .size(11.0)
                            .strong()
                            .color(p.text_muted),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Manage").clicked() {
                            self.show_conn_modal = true;
                        }
                    });
                });
                ui.add_space(4.0);

                ScrollArea::vertical()
                    .id_salt("connections_quick_list")
                    .max_height(155.0)
                    .show(ui, |ui| {
                        for prof in &self.profiles {
                            let is_active = self
                                .active_profile
                                .as_ref()
                                .is_some_and(|a| a.id == prof.id);
                            let fill = if is_active { p.card_bg } else { Color32::TRANSPARENT };
                            let resp = egui::Frame::NONE
                                .fill(fill)
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if is_active { p.accent } else { Color32::TRANSPARENT },
                                ))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(Margin::symmetric(8, 5))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let ec = p.engine_color(prof.engine);
                                        pill_badge(
                                            ui,
                                            prof.engine.short_badge(),
                                            ec.gamma_multiply(0.2),
                                            ec,
                                        );
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = 0.0;
                                            ui.label(
                                                RichText::new(&prof.name)
                                                    .size(12.5)
                                                    .strong()
                                                    .color(p.text_primary),
                                            );
                                            ui.label(
                                                RichText::new(prof.summary_endpoint())
                                                    .size(10.5)
                                                    .color(p.text_muted),
                                            );
                                        });
                                    });
                                })
                                .response
                                .interact(egui::Sense::click());

                            if resp.clicked() && !is_active {
                                connect_target = Some(prof.clone());
                            }
                        }
                    });

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);

                // Schema Browser Header
                ui.horizontal(|ui| {
                    let schema_hdr = if self.schema.database_name.is_empty() {
                        format!("SCHEMA ({})", self.schema.tables.len())
                    } else {
                        format!(
                            "SCHEMA: {} ({})",
                            self.schema.database_name,
                            self.schema.tables.len()
                        )
                    };
                    ui.label(
                        RichText::new(schema_hdr)
                            .size(11.0)
                            .strong()
                            .color(p.text_muted),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.active_profile.is_some()
                            && ui.small_button("Refresh").clicked()
                        {
                            let _ = self.cmd_tx.send(DbCommand::RefreshSchema);
                        }
                    });
                });
                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.explorer_filter)
                        .hint_text("Filter tables & columns...")
                        .desired_width(ui.available_width()),
                );
                ui.add_space(6.0);

                let filter = self.explorer_filter.trim().to_lowercase();
                ScrollArea::vertical()
                    .id_salt("schema_tree_scroll")
                    .show(ui, |ui| {
                        if self.schema.tables.is_empty() {
                            ui.label(
                                RichText::new("No tables loaded. Connect to a database above.")
                                    .size(12.0)
                                    .color(p.text_muted),
                            );
                            return;
                        }

                        for tbl in &self.schema.tables {
                            let matches_table = filter.is_empty()
                                || tbl.name.to_lowercase().contains(&filter)
                                || tbl
                                    .columns
                                    .iter()
                                    .any(|c| c.name.to_lowercase().contains(&filter));
                            if !matches_table {
                                continue;
                            }

                            let icon = if tbl.is_view { "VIEW" } else { "TBL" };
                            let row_info = tbl
                                .row_count_estimate
                                .map(|n| format!(" ({})", n))
                                .unwrap_or_default();
                            let header_lbl = format!("[{}] {}{}", icon, tbl.name, row_info);

                            egui::CollapsingHeader::new(
                                RichText::new(header_lbl)
                                    .size(12.5)
                                    .color(if tbl.is_view { p.purple } else { p.text_primary }),
                            )
                            .id_salt(tbl.qualified_key())
                            .default_open(!filter.is_empty())
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    if ui.small_button("SELECT 100").clicked() {
                                        open_table_sql =
                                            Some((tbl.schema.clone(), tbl.name.clone()));
                                    }
                                    if ui.small_button("ER View").clicked() {
                                        focus_er_table = Some(tbl.qualified_key());
                                    }
                                    if ui.small_button("Copy").clicked() {
                                        ctx.copy_text(tbl.name.clone());
                                    }
                                });
                                ui.add_space(3.0);
                                for col in &tbl.columns {
                                    ui.horizontal(|ui| {
                                        if col.is_primary_key {
                                            ui.label(
                                                RichText::new("PK")
                                                    .monospace()
                                                    .size(10.0)
                                                    .strong()
                                                    .color(p.gold),
                                            );
                                        } else if col.is_foreign_key {
                                            ui.label(
                                                RichText::new("FK")
                                                    .monospace()
                                                    .size(10.0)
                                                    .strong()
                                                    .color(p.accent),
                                            );
                                        } else {
                                            ui.label(
                                                RichText::new("  ")
                                                    .monospace()
                                                    .size(10.0),
                                            );
                                        }
                                        ui.label(
                                            RichText::new(&col.name)
                                                .size(12.0)
                                                .color(p.text_primary),
                                        );
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                ui.label(
                                                    RichText::new(&col.data_type)
                                                        .monospace()
                                                        .size(10.5)
                                                        .color(p.text_muted),
                                                );
                                            },
                                        );
                                    });
                                }
                            });
                        }
                    });
            });

        if let Some(prof) = connect_target {
            self.connect_profile(prof);
        }
        if let Some((schema, table)) = open_table_sql {
            let engine = self
                .active_profile
                .as_ref()
                .map(|p| p.engine)
                .unwrap_or(EngineKind::Sqlite);
            let sql = engine.sample_select(&schema, &table, 100);
            self.open_new_tab(format!("{}.sql", table), sql, true);
        }
        if let Some(key) = focus_er_table {
            self.workspace_mode = CenterWorkspaceMode::ErDiagram;
            self.er_diagram
                .focus_table(&key, egui::vec2(760.0, 520.0));
        }
    }

    // ==================== CENTER SQL WORKBENCH ====================

    fn render_sql_workbench(&mut self, ctx: &Context, ui: &mut Ui, p: &StudioPalette) {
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
            self.open_new_tab(format!("Query {}.sql", n), String::new(), false);
        }
        if fmt_shortcut {
            if let Some(tab) = self.tabs.get_mut(self.active_tab_idx) {
                tab.sql = format_sql(&tab.sql);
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

        // 1. Multi-tab strip
        let mut close_idx: Option<usize> = None;
        let mut add_new_tab = false;
        ui.horizontal(|ui| {
            for (idx, tab) in self.tabs.iter().enumerate() {
                let selected = idx == self.active_tab_idx;
                let bg = if selected { p.card_bg } else { p.subtle_bg };
                egui::Frame::NONE
                    .fill(bg)
                    .stroke(Stroke::new(
                        1.0_f32,
                        if selected { p.accent } else { p.card_border },
                    ))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if tab.running {
                                ui.spinner();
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
                                    .sense(egui::Sense::click()),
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
            if ui.small_button("+ Tab").clicked() {
                add_new_tab = true;
            }
        });

        if let Some(ci) = close_idx {
            self.tabs.remove(ci);
            if self.active_tab_idx >= self.tabs.len() {
                self.active_tab_idx = self.tabs.len().saturating_sub(1);
            }
        }
        if add_new_tab {
            let n = self.next_tab_id;
            self.open_new_tab(format!("Query {}.sql", n), String::new(), false);
        }

        ui.add_space(6.0);

        // 2. Editor Action Bar
        let mut trigger_run = false;
        let mut trigger_explain = false;
        let mut save_snippet_sql: Option<String> = None;

        if let Some(tab) = self.tabs.get_mut(self.active_tab_idx) {
            ui.horizontal_wrapped(|ui| {
                if accent_button(ui, p, "Run Query (Ctrl+Enter)")
                    .on_hover_text("Execute SQL statement (Ctrl+Enter or F5)")
                    .clicked()
                {
                    trigger_run = true;
                }
                if ui.button("Explain Plan").clicked() {
                    trigger_explain = true;
                }
                if ui
                    .button("Format SQL")
                    .on_hover_text("Pretty-print SQL clauses (Ctrl+Shift+F)")
                    .clicked()
                {
                    tab.sql = format_sql(&tab.sql);
                }
                if ui
                    .selectable_label(tab.show_autocomplete, "Autocomplete (Ctrl+Space)")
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
                        ui.label(
                            RichText::new(&res.message)
                                .size(11.5)
                                .color(p.success),
                        );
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
            self.status_toast = Some(("Saved query to Snippets drawer.".into(), false));
        }

        ui.add_space(6.0);

        // 3. Syntax-Highlighted SQL Editor + Live Autocomplete Bar
        let editor_h = (ui.available_height() * 0.34).clamp(135.0, 260.0);
        let palette_copy = *p;
        if let Some(tab) = self.tabs.get_mut(self.active_tab_idx) {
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
                            let mut layouter =
                                |ui: &Ui, string: &str, wrap_width: f32| {
                                    let job = highlight_sql(string, &palette_copy, wrap_width);
                                    ui.fonts(|f| f.layout_job(job))
                                };
                            let resp = ui.add_sized(
                                [ui.available_width(), editor_h - 12.0],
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

            // Context-aware schema autocomplete bar
            if tab.show_autocomplete {
                let (prefix, suggestions) = autocomplete_suggestions(&tab.sql, &self.schema);
                if !suggestions.is_empty() {
                    ui.add_space(4.0);
                    egui::Frame::NONE
                        .fill(p.subtle_bg)
                        .stroke(Stroke::new(1.0_f32, p.card_border))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new("Suggestions:")
                                        .size(11.0)
                                        .color(p.text_muted),
                                );
                                for item in suggestions.iter().take(8) {
                                    let label =
                                        format!("[{}] {}", item.kind, item.insert_text);
                                    if ui
                                        .small_button(label)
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
        }

        ui.add_space(8.0);

        // 4. Multi-Mode Results Workspace (Grid | Auto-Charts | Profiler | JSON | Query Plan)
        self.render_results_pane(ctx, ui, p);
    }

    fn render_results_pane(&mut self, ctx: &Context, ui: &mut Ui, p: &StudioPalette) {
        let mut preview_commit_tab: Option<u64> = None;
        let mut export_action: Option<(&'static str, bool)> = None; // (format, save_to_file)

        let Some(tab_idx) = (self.active_tab_idx < self.tabs.len()).then_some(self.active_tab_idx)
        else {
            return;
        };

        // Error Banner
        if let Some(err) = self.tabs[tab_idx].error.clone() {
            egui::Frame::NONE
                .fill(p.danger_soft)
                .stroke(Stroke::new(1.0_f32, p.danger.gamma_multiply(0.6)))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.label(RichText::new("Query Error").strong().color(p.danger));
                    ui.label(RichText::new(err).monospace().size(12.0).color(p.text_primary));
                });
            ui.add_space(6.0);
        }

        // Results View Mode Switcher + Export / Edit Controls
        let is_read_only = self
            .active_profile
            .as_ref()
            .is_some_and(|prof| prof.read_only);
        {
            let tab = &mut self.tabs[tab_idx];
            ui.horizontal_wrapped(|ui| {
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

                if tab.result_view == ResultViewTab::DataGrid && tab.result.is_some() {
                    ui.add(
                        egui::TextEdit::singleline(&mut tab.grid_filter)
                            .hint_text("Quick filter rows...")
                            .desired_width(155.0),
                    );

                    let editable = tab
                        .result
                        .as_ref()
                        .is_some_and(|r| r.source_table.is_some())
                        && !is_read_only;
                    if editable {
                        ui.checkbox(&mut tab.edit_mode, "Inline Edit");
                        if tab.edit_mode && ui.small_button("+ Row").clicked() {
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

                if tab.result.is_some() {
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
                            if ui.button("Save Markdown Table...").clicked() {
                                export_action = Some(("md", true));
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button("Copy as CSV").clicked() {
                                export_action = Some(("csv", false));
                                ui.close_menu();
                            }
                            if ui.button("Copy as JSON").clicked() {
                                export_action = Some(("json", false));
                                ui.close_menu();
                            }
                            if ui.button("Copy as Markdown").clicked() {
                                export_action = Some(("md", false));
                                ui.close_menu();
                            }
                        });
                    });
                }
            });
        }

        // Handle Staged SQL Commit Preview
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

        // Handle Export Action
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
                                self.status_toast = Some((
                                    format!("Exported to {}", path.display()),
                                    false,
                                ));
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

        ui.add_space(6.0);

        // Render active Result View Tab
        let mut cell_clicked: Option<(usize, usize)> = None;
        let view_mode = self.tabs[tab_idx].result_view;

        match view_mode {
            ResultViewTab::DataGrid => {
                let tab = &mut self.tabs[tab_idx];
                let Some(res) = &tab.result else {
                    card_frame(p).show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.add_space(24.0);
                            ui.label(
                                RichText::new("Press Ctrl+Enter or click Run Query to see results")
                                    .color(p.text_muted),
                            );
                            ui.add_space(24.0);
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
                        .column(Column::exact(if edit_mode { 56.0 } else { 40.0 })); // Row # / Delete

                    for _ in 0..col_count {
                        builder = builder.column(Column::initial(145.0).at_least(75.0));
                    }

                    builder
                        .header(26.0, |mut header| {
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
                                            .sense(egui::Sense::click()),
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
                            body.rows(26.0, total_display, |mut row| {
                                let idx = row.index();
                                // New staged insert rows at bottom
                                if idx >= visible_rows.len() {
                                    let ins_idx = idx - visible_rows.len();
                                    row.col(|ui| {
                                        pill_badge(ui, "NEW", p.success_soft, p.success);
                                    });
                                    for ci in 0..col_count {
                                        row.col(|ui| {
                                            let entry = tab.staged_inserts[ins_idx]
                                                .entry(ci)
                                                .or_default();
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
                                                        .sense(egui::Sense::click()),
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
                    ui.label(RichText::new("Run a query first to profile columns.").color(p.text_muted));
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
                            RichText::new("Click 'Explain Plan' above to inspect the database query plan.")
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

    // ==================== RIGHT DRAWER (INSPECTOR / HISTORY / SNIPPETS) ====================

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
                        (RightDrawerTab::CellInspector, "Inspector"),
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
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("Row {} — {}", row_idx + 1, col_name))
                                        .strong()
                                        .color(p.text_primary),
                                );
                            });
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

                            // Auto pretty-print JSON payloads!
                            let pretty_json = serde_json::from_str::<serde_json::Value>(&raw_text)
                                .ok()
                                .and_then(|v| serde_json::to_string_pretty(&v).ok());

                            if pretty_json.is_some() {
                                pill_badge(ui, "JSON DETECTED", p.accent_soft, p.accent);
                                ui.add_space(4.0);
                            }

                            let display_body = pretty_json.unwrap_or(raw_text);
                            card_frame(p).show(ui, |ui| {
                                ScrollArea::vertical().show(ui, |ui| {
                                    ui.label(
                                        RichText::new(display_body)
                                            .monospace()
                                            .size(12.0)
                                            .color(p.text_primary),
                                    );
                                });
                            });
                        } else {
                            ui.label(
                                RichText::new("Click any cell in the Data Grid to inspect long text, JSON documents, or copy row data.")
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
                                        load_sql = Some((
                                            "History.sql".into(),
                                            entry.sql.clone(),
                                            false,
                                        ));
                                    }
                                });
                                ui.add_space(5.0);
                            }
                        });
                    }
                }
            });

        if let Some((title, sql, run_now)) = load_sql {
            self.open_new_tab(title, sql, run_now);
        }
    }

    // ==================== MODALS (CONNECTION MANAGER & SQL COMMIT PREVIEW) ====================

    fn render_modals(&mut self, ctx: &Context, p: &StudioPalette) {
        // 1. Pro Connection Manager Modal
        if self.show_conn_modal {
            let mut open = self.show_conn_modal;
            let mut connect_now: Option<ConnectionProfile> = None;

            egui::Window::new("Pro Connection Manager")
                .open(&mut open)
                .collapsible(false)
                .resizable(true)
                .default_width(780.0)
                .default_height(560.0)
                .show(ctx, |ui| {
                    // Smart Connection URI Parser bar
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Paste URI:").strong().size(12.0));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.uri_input)
                                .hint_text("postgres://user:pass@host:5432/db?sslmode=require  |  mysql://...  |  mssql://...  |  sqlite:///...")
                                .desired_width((ui.available_width() - 105.0).max(200.0)),
                        );
                        if ui.button("Parse URI").clicked() {
                            match parse_connection_uri(&self.uri_input) {
                                Ok(parsed) => {
                                    self.editing_profile = parsed;
                                    self.test_result = Some((true, "Parsed URI into form fields.".into()));
                                }
                                Err(e) => {
                                    self.test_result = Some((false, e));
                                }
                            }
                        }
                    });
                    ui.separator();

                    ui.columns(2, |cols| {
                        // Left: Saved Profiles + New Engine Buttons + Import/Export
                        cols[0].vertical(|ui| {
                            ui.label(RichText::new("Create New Profile").strong().size(12.5));
                            ui.horizontal_wrapped(|ui| {
                                for eng in EngineKind::all() {
                                    if ui.small_button(format!("+ {}", eng.short_badge())).clicked() {
                                        self.editing_profile = ConnectionProfile::new_default(eng);
                                        self.test_result = None;
                                    }
                                }
                            });
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                if ui.small_button("Recreate Sample DB").clicked() {
                                    let sp = sample_db_path();
                                    if create_sample_database(&sp).is_ok() {
                                        let mut prof = ConnectionProfile::new_default(EngineKind::Sqlite);
                                        prof.name = "Sample E-Commerce (SQLite)".into();
                                        prof.environment = EnvironmentTag::Local;
                                        prof.file_path = sp.to_string_lossy().to_string();
                                        self.editing_profile = prof;
                                        self.test_result = Some((true, "Sample E-Commerce SQLite DB ready!".into()));
                                    }
                                }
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
                                                    format!("Exported profiles (passwords stripped) to {}", path.display()),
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
                                                    format!("Imported {} connection profile(s).", n),
                                                ));
                                            }
                                            Err(e) => self.test_result = Some((false, e)),
                                        }
                                    }
                                }
                            });

                            ui.add_space(8.0);
                            ui.label(RichText::new("Saved Connections").strong().size(12.5));
                            ScrollArea::vertical()
                                .id_salt("modal_saved_profiles")
                                .max_height(350.0)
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
                                            .interact(egui::Sense::click());
                                        if resp.clicked() {
                                            self.editing_profile = prof.clone();
                                            self.test_result = None;
                                        }
                                        ui.add_space(4.0);
                                    }
                                });
                        });

                        // Right: Selected Profile Form
                        cols[1].vertical(|ui| {
                            ScrollArea::vertical()
                                .id_salt("modal_profile_form")
                                .max_height(430.0)
                                .show(ui, |ui| {
                                    egui::Grid::new("conn_form_grid")
                                        .num_columns(2)
                                        .spacing([10.0, 6.0])
                                        .show(ui, |ui| {
                                            ui.label("Name:");
                                            ui.text_edit_singleline(&mut self.editing_profile.name);
                                            ui.end_row();

                                            ui.label("Engine:");
                                            egui::ComboBox::from_id_salt("form_engine")
                                                .selected_text(self.editing_profile.engine.label())
                                                .show_ui(ui, |ui| {
                                                    for eng in EngineKind::all() {
                                                        if ui
                                                            .selectable_value(
                                                                &mut self.editing_profile.engine,
                                                                eng,
                                                                eng.label(),
                                                            )
                                                            .changed()
                                                        {
                                                            self.editing_profile.port = eng.default_port();
                                                        }
                                                    }
                                                });
                                            ui.end_row();

                                            ui.label("Environment:");
                                            egui::ComboBox::from_id_salt("form_env")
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
                                            ui.end_row();

                                            ui.label("Safety Guard:");
                                            ui.checkbox(
                                                &mut self.editing_profile.read_only,
                                                "Read-Only Mode (block writes/DDL)",
                                            );
                                            ui.end_row();

                                            if self.editing_profile.engine == EngineKind::Sqlite {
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
                                                ui.text_edit_singleline(&mut self.editing_profile.host);
                                                ui.end_row();

                                                ui.label("Port:");
                                                let mut port_s = self.editing_profile.port.to_string();
                                                if ui.text_edit_singleline(&mut port_s).changed() {
                                                    if let Ok(v) = port_s.parse::<u16>() {
                                                        self.editing_profile.port = v;
                                                    }
                                                }
                                                ui.end_row();

                                                ui.label("Database:");
                                                ui.text_edit_singleline(&mut self.editing_profile.database);
                                                ui.end_row();

                                                ui.label("Username:");
                                                ui.text_edit_singleline(&mut self.editing_profile.username);
                                                ui.end_row();

                                                ui.label("Password:");
                                                ui.add(
                                                    egui::TextEdit::singleline(
                                                        &mut self.editing_profile.password,
                                                    )
                                                    .password(true),
                                                );
                                                ui.end_row();

                                                ui.label("SSL / TLS:");
                                                egui::ComboBox::from_id_salt("form_ssl")
                                                    .selected_text(self.editing_profile.ssl_mode.label())
                                                    .show_ui(ui, |ui| {
                                                        for mode in SslMode::all() {
                                                            ui.selectable_value(
                                                                &mut self.editing_profile.ssl_mode,
                                                                mode,
                                                                mode.label(),
                                                            );
                                                        }
                                                    });
                                                ui.end_row();

                                                ui.label("");
                                                ui.checkbox(
                                                    &mut self.editing_profile.trust_server_cert,
                                                    "Trust self-signed server certificate",
                                                );
                                                ui.end_row();
                                            }
                                        });

                                    // SSH Tunnel Accordion for network engines
                                    if self.editing_profile.engine != EngineKind::Sqlite {
                                        ui.add_space(8.0);
                                        egui::CollapsingHeader::new("SSH Tunnel (OpenSSH Port Forwarding)")
                                            .default_open(self.editing_profile.ssh_tunnel.enabled)
                                            .show(ui, |ui| {
                                                ui.checkbox(
                                                    &mut self.editing_profile.ssh_tunnel.enabled,
                                                    "Connect via SSH jump host (`ssh -N -L`)",
                                                );
                                                if self.editing_profile.ssh_tunnel.enabled {
                                                    egui::Grid::new("ssh_form_grid")
                                                        .num_columns(2)
                                                        .spacing([10.0, 5.0])
                                                        .show(ui, |ui| {
                                                            ui.label("SSH Host:");
                                                            ui.text_edit_singleline(
                                                                &mut self.editing_profile.ssh_tunnel.ssh_host,
                                                            );
                                                            ui.end_row();

                                                            ui.label("SSH Port:");
                                                            let mut sp = self
                                                                .editing_profile
                                                                .ssh_tunnel
                                                                .ssh_port
                                                                .to_string();
                                                            if ui.text_edit_singleline(&mut sp).changed() {
                                                                if let Ok(v) = sp.parse::<u16>() {
                                                                    self.editing_profile.ssh_tunnel.ssh_port = v;
                                                                }
                                                            }
                                                            ui.end_row();

                                                            ui.label("SSH User:");
                                                            ui.text_edit_singleline(
                                                                &mut self.editing_profile.ssh_tunnel.ssh_user,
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
                                                                        rfd::FileDialog::new().pick_file()
                                                                    {
                                                                        self.editing_profile
                                                                            .ssh_tunnel
                                                                            .identity_file =
                                                                            f.to_string_lossy().to_string();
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
                                                            if ui.text_edit_singleline(&mut lp).changed() {
                                                                if let Ok(v) = lp.parse::<u16>() {
                                                                    self.editing_profile
                                                                        .ssh_tunnel
                                                                        .local_port = v;
                                                                }
                                                            }
                                                            ui.end_row();
                                                        });
                                                }
                                            });
                                    }

                                    ui.add_space(10.0);
                                    if self.testing_conn {
                                        ui.horizontal(|ui| {
                                            ui.spinner();
                                            ui.label("Testing connection...");
                                        });
                                    } else if let Some((ok, msg)) = &self.test_result {
                                        let color = if *ok { p.success } else { p.danger };
                                        ui.label(RichText::new(msg).size(12.0).color(color));
                                    }
                                });

                            ui.add_space(10.0);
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
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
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
        self.render_object_explorer(ctx, &palette);
        self.render_right_drawer(ctx, &palette);

        let mut er_open_query: Option<(String, String)> = None;
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(palette.canvas_bg)
                    .inner_margin(Margin::same(12)),
            )
            .show(ctx, |ui| match self.workspace_mode {
                CenterWorkspaceMode::SqlWorkbench => {
                    self.render_sql_workbench(ctx, ui, &palette);
                }
                CenterWorkspaceMode::ErDiagram => {
                    if let ErDiagramAction::OpenTableQuery { schema, table } =
                        self.er_diagram.render(ui, &self.schema, &palette)
                    {
                        er_open_query = Some((schema, table));
                    }
                }
            });

        if let Some((schema, table)) = er_open_query {
            let engine = self
                .active_profile
                .as_ref()
                .map(|p| p.engine)
                .unwrap_or(EngineKind::Sqlite);
            let sql = engine.sample_select(&schema, &table, 100);
            self.open_new_tab(format!("{}.sql", table), sql, true);
        }

        self.render_modals(ctx, &palette);
    }
}
