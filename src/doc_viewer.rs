// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::icons::paint_chevron;
use crate::models::{CellValue, QueryResult};
use crate::theme::{card_frame, pill_badge, segmented_pill, StudioPalette};
use egui::{Align, Color32, Layout, Margin, RichText, ScrollArea, Sense, Ui, Vec2};
use egui_extras::{Column, TableBuilder};
use serde_json::{Map, Value};
use std::collections::HashSet;

/// Studio 3T / DBeaver 4-view data display switcher (`Table | Tree | JSON | Record`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DataDisplayMode {
    #[default]
    Table,
    Tree,
    Json,
    Record,
}

/// Persistent UI state for the Studio 3T-style Document & Tree Explorer + DBeaver Record View.
#[derive(Debug, Clone)]
pub struct DocViewerState {
    pub raw_json_mode: bool,
    pub filter: String,
    pub default_expanded: bool,
    /// Paths whose open/closed state has been toggled away from `default_expanded`.
    pub toggled_paths: HashSet<String>,
    /// Currently inspected row index in DBeaver-style Vertical Record View.
    pub record_row_idx: usize,
}

impl Default for DocViewerState {
    fn default() -> Self {
        Self {
            raw_json_mode: false,
            filter: String::new(),
            default_expanded: true,
            toggled_paths: HashSet::new(),
            record_row_idx: 0,
        }
    }
}

impl DocViewerState {
    pub fn is_open(&self, path: &str, depth: usize, child_len: usize) -> bool {
        let base_default = if depth == 0 {
            self.default_expanded
        } else if depth == 1 {
            self.default_expanded && child_len <= 16
        } else {
            false
        };
        if self.toggled_paths.contains(path) {
            !base_default
        } else {
            base_default
        }
    }

    pub fn toggle(&mut self, path: &str) {
        if !self.toggled_paths.remove(path) {
            self.toggled_paths.insert(path.to_string());
        }
    }
}

/// Converts a `QueryResult` row into a rich nested JSON `Value` (automatically parsing
/// embedded JSON objects/arrays stored in string cells so nested MongoDB/DocumentDB/ES docs
/// expand interactively!).
pub fn row_to_json_document(columns: &[String], row: &[CellValue]) -> Value {
    let mut map = Map::new();
    for (i, col) in columns.iter().enumerate() {
        let val = match row.get(i).unwrap_or(&CellValue::Null) {
            CellValue::Null => Value::Null,
            CellValue::Bool(b) => Value::Bool(*b),
            CellValue::Int(n) => Value::Number((*n).into()),
            CellValue::Float(f) => serde_json::Number::from_f64(*f)
                .map(Value::Number)
                .unwrap_or(Value::Null),
            CellValue::Text(s) => {
                let t = s.trim();
                if (t.starts_with('{') && t.ends_with('}'))
                    || (t.starts_with('[') && t.ends_with(']'))
                {
                    serde_json::from_str::<Value>(t).unwrap_or_else(|_| Value::String(s.clone()))
                } else {
                    Value::String(s.clone())
                }
            }
            CellValue::Bytes(b) => Value::String(format!("<{} bytes>", b.len())),
        };
        map.insert(col.clone(), val);
    }
    Value::Object(map)
}

struct FlatTreeRow {
    depth: usize,
    path_id: String,
    key_label: String,
    has_children: bool,
    is_expanded: bool,
    value_preview: String,
    value_color: Color32,
    bson_type: &'static str,
    type_color: Color32,
    copy_payload: String,
    is_doc_root: bool,
}

fn classify_json_scalar(val: &Value, p: &StudioPalette) -> (String, Color32, &'static str, Color32) {
    match val {
        Value::Null => ("null".into(), p.text_muted, "Null", p.text_muted),
        Value::Bool(b) => (b.to_string(), p.purple, "Boolean", p.purple),
        Value::Number(n) => {
            if n.is_i64() || n.is_u64() {
                (n.to_string(), p.warning, "Int64", p.warning)
            } else {
                (n.to_string(), p.warning, "Double", p.gold)
            }
        }
        Value::String(s) => {
            if s.len() == 24 && s.chars().all(|c| c.is_ascii_hexdigit()) {
                (format!("ObjectId(\"{}\")", s), p.teal, "ObjectId", p.teal)
            } else if looks_like_iso_date(s) {
                (s.clone(), p.accent, "Date", p.accent)
            } else {
                let one_line = s.replace(['\r', '\n'], " ↵ ");
                let disp = if one_line.chars().count() > 140 {
                    let short: String = one_line.chars().take(140).collect();
                    format!("\"{}…\"", short)
                } else {
                    format!("\"{}\"", one_line)
                };
                (disp, p.success, "String", p.success)
            }
        }
        Value::Object(m) => (
            format!("{{ {} fields }}", m.len()),
            p.text_muted,
            "Object",
            p.accent,
        ),
        Value::Array(a) => (
            format!("[ {} elements ]", a.len()),
            p.text_muted,
            "Array",
            p.purple,
        ),
    }
}

fn looks_like_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 19
        && b.len() <= 35
        && b[4] == b'-'
        && b[7] == b'-'
        && (b[10] == b'T' || b[10] == b' ')
        && b[13] == b':'
}

#[allow(clippy::too_many_arguments)]
fn flatten_json_node(
    rows: &mut Vec<FlatTreeRow>,
    state: &DocViewerState,
    p: &StudioPalette,
    depth: usize,
    path_id: String,
    key_label: String,
    val: &Value,
    is_doc_root: bool,
) {
    match val {
        Value::Object(map) => {
            let open = state.is_open(&path_id, depth, map.len());
            let preview = if is_doc_root {
                let id_hint = map
                    .get("_id")
                    .or_else(|| map.get("id"))
                    .map(|v| match v {
                        Value::String(s) => format!("_id: {}", s),
                        other => format!("_id: {}", other),
                    })
                    .unwrap_or_default();
                if id_hint.is_empty() {
                    format!("{{ {} fields }}", map.len())
                } else {
                    format!("{{ {} fields }}  ·  {}", map.len(), id_hint)
                }
            } else {
                format!("{{ {} fields }}", map.len())
            };
            let copy_payload =
                serde_json::to_string_pretty(val).unwrap_or_else(|_| val.to_string());
            rows.push(FlatTreeRow {
                depth,
                path_id: path_id.clone(),
                key_label,
                has_children: !map.is_empty(),
                is_expanded: open,
                value_preview: preview,
                value_color: if is_doc_root { p.teal } else { p.text_muted },
                bson_type: if is_doc_root { "Document" } else { "Object" },
                type_color: p.accent,
                copy_payload,
                is_doc_root,
            });
            if open {
                for (ck, cv) in map {
                    let child_path = format!("{}.{}", path_id, ck);
                    flatten_json_node(
                        rows,
                        state,
                        p,
                        depth + 1,
                        child_path,
                        ck.clone(),
                        cv,
                        false,
                    );
                }
            }
        }
        Value::Array(arr) => {
            let open = state.is_open(&path_id, depth, arr.len());
            let copy_payload =
                serde_json::to_string_pretty(val).unwrap_or_else(|_| val.to_string());
            rows.push(FlatTreeRow {
                depth,
                path_id: path_id.clone(),
                key_label,
                has_children: !arr.is_empty(),
                is_expanded: open,
                value_preview: format!("[ {} items ]", arr.len()),
                value_color: p.text_muted,
                bson_type: "Array",
                type_color: p.purple,
                copy_payload,
                is_doc_root: false,
            });
            if open {
                for (i, item) in arr.iter().enumerate() {
                    let child_path = format!("{}[{}]", path_id, i);
                    flatten_json_node(
                        rows,
                        state,
                        p,
                        depth + 1,
                        child_path,
                        format!("[{}]", i),
                        item,
                        false,
                    );
                }
            }
        }
        scalar => {
            let (preview, vcol, btype, tcol) = classify_json_scalar(scalar, p);
            let copy_payload = match scalar {
                Value::String(s) => s.clone(),
                Value::Null => "null".into(),
                other => other.to_string(),
            };
            rows.push(FlatTreeRow {
                depth,
                path_id,
                key_label,
                has_children: false,
                is_expanded: false,
                value_preview: preview,
                value_color: vcol,
                bson_type: btype,
                type_color: tcol,
                copy_payload,
                is_doc_root: false,
            });
        }
    }
}

/// Renders the Studio 3T 3-Column Tree View or Pretty JSON View.
/// When `forced_mode` is `Some(true)` -> Pretty JSON; `Some(false)` -> Studio 3T Tree Table;
/// `None` -> shows internal `Tree | Pretty JSON` segmented switcher using `state.raw_json_mode`.
pub fn render_document_explorer_with_mode(
    ui: &mut Ui,
    res: &QueryResult,
    state: &mut DocViewerState,
    forced_raw_json: Option<bool>,
    p: &StudioPalette,
) {
    let raw_json = forced_raw_json.unwrap_or(state.raw_json_mode);

    // Compact non-overlapping Studio 3T toolbar (scales smoothly in both full-width and split panes!)
    let toolbar_w = ui.available_width();
    let filter_w = (toolbar_w * 0.28).clamp(115.0, 220.0);
    let show_msg_pill = toolbar_w >= 760.0 && !res.message.is_empty();
    ui.horizontal(|ui| {
        if forced_raw_json.is_none() {
            let mut is_json = state.raw_json_mode;
            if segmented_pill(
                ui,
                p,
                &mut is_json,
                &[(false, "Tree View"), (true, "Pretty JSON")],
            ) {
                state.raw_json_mode = is_json;
            }
            ui.separator();
        }
        ui.add(
            egui::TextEdit::singleline(&mut state.filter)
                .hint_text("Filter keys or values...")
                .desired_width(filter_w),
        );
        if !raw_json {
            if ui.small_button("Expand All").clicked() {
                state.default_expanded = true;
                state.toggled_paths.clear();
            }
            if ui.small_button("Collapse All").clicked() {
                state.default_expanded = false;
                state.toggled_paths.clear();
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.small_button("Copy All JSON").clicked() {
                let all_docs: Vec<Value> = res
                    .rows
                    .iter()
                    .take(250)
                    .map(|r| row_to_json_document(&res.columns, r))
                    .collect();
                if let Ok(pretty) = serde_json::to_string_pretty(&all_docs) {
                    ui.ctx().copy_text(pretty);
                }
            }
            pill_badge(
                ui,
                &format!("{} docs", res.rows.len()),
                p.subtle_bg,
                p.text_secondary,
            );
            if show_msg_pill {
                pill_badge(ui, &res.message, p.accent_soft, p.accent);
            }
        });
    });

    ui.add_space(5.0);

    let q = state.filter.trim().to_lowercase();
    let docs: Vec<(usize, Value)> = res
        .rows
        .iter()
        .take(250)
        .enumerate()
        .map(|(idx, r)| (idx, row_to_json_document(&res.columns, r)))
        .filter(|(_, d)| q.is_empty() || d.to_string().to_lowercase().contains(&q))
        .collect();

    let avail = ui.available_size();
    let inner_w = (avail.x - 4.0).max(220.0);
    let inner_h = (avail.y - 6.0).max(140.0);

    if docs.is_empty() {
        card_frame(p).inner_margin(Margin::same(10)).show(ui, |ui| {
            ui.set_min_size(Vec2::new(inner_w - 20.0, inner_h - 20.0));
            ui.vertical_centered(|ui| {
                ui.add_space(36.0);
                ui.label(
                    RichText::new("No matching documents or rows to display.")
                        .size(12.5)
                        .color(p.text_muted),
                );
            });
        });
        return;
    }

    if raw_json {
        let only_vals: Vec<&Value> = docs.iter().map(|(_, v)| v).collect();
        let pretty = serde_json::to_string_pretty(&only_vals).unwrap_or_else(|_| "[]".into());
        card_frame(p).inner_margin(Margin::same(10)).show(ui, |ui| {
            ui.allocate_ui_with_layout(
                Vec2::new((inner_w - 22.0).max(180.0), (inner_h - 22.0).max(120.0)),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ScrollArea::both()
                        .id_salt("pretty_json_scroll_v2")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(pretty)
                                        .monospace()
                                        .size(12.0)
                                        .color(p.text_primary),
                                )
                                .selectable(true)
                                .wrap_mode(egui::TextWrapMode::Extend),
                            );
                        });
                },
            );
        });
        return;
    }

    // Build flattened visible rows for virtualized Studio 3T 3-column Tree Table
    let mut flat_rows = Vec::with_capacity(docs.len() * 8);
    for (idx, doc) in &docs {
        let root_path = format!("doc_{}", idx);
        let root_label = format!("({}) Document #{}", idx + 1, idx + 1);
        flatten_json_node(
            &mut flat_rows,
            state,
            p,
            0,
            root_path,
            root_label,
            doc,
            true,
        );
    }

    let mut path_to_toggle: Option<String> = None;

    card_frame(p).inner_margin(Margin::same(6)).show(ui, |ui| {
        let tbl_w = (inner_w - 16.0).max(200.0);
        let key_w = (tbl_w * 0.30).clamp(135.0, 260.0);
        ui.allocate_ui_with_layout(
            Vec2::new(tbl_w, (inner_h - 14.0).max(120.0)),
            Layout::top_down(Align::LEFT),
            |ui| {
                TableBuilder::new(ui)
                    .id_salt("studio3t_tree_table")
                    .striped(true)
                    .resizable(true)
                    .cell_layout(Layout::left_to_right(Align::Center))
                    .min_scrolled_height(100.0)
                    .max_scroll_height((inner_h - 22.0).max(110.0))
                    .column(Column::initial(key_w).at_least(120.0).clip(true)) // Key / Hierarchy
                    .column(Column::remainder().at_least(120.0).clip(true)) // Value
                    .column(Column::initial(88.0).at_least(72.0).clip(true)) // Type
                    .column(Column::exact(60.0).clip(true)) // Copy (+ scrollbar clearance)
                    .header(24.0, |mut header| {
                        for h in ["Key / Hierarchy", "Value", "Type", ""] {
                            header.col(|ui| {
                                ui.label(
                                    RichText::new(h)
                                        .strong()
                                        .size(11.5)
                                        .color(p.text_secondary),
                                );
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(25.0, flat_rows.len(), |mut row| {
                            let r = &flat_rows[row.index()];
                            if r.is_doc_root {
                                row.set_selected(true);
                            }

                            // 1. Key / Hierarchy with indentation & clickable chevron
                            row.col(|ui| {
                                let indent = (r.depth as f32) * 16.0;
                                if indent > 0.0 {
                                    ui.add_space(indent);
                                }
                                if r.has_children {
                                    let (chev_rect, chev_resp) =
                                        ui.allocate_exact_size(Vec2::splat(16.0), Sense::click());
                                    paint_chevron(
                                        ui.painter(),
                                        chev_rect,
                                        if r.is_expanded { 1.0 } else { 0.0 },
                                        if chev_resp.hovered() {
                                            p.accent
                                        } else {
                                            p.text_secondary
                                        },
                                    );
                                    if chev_resp.clicked() {
                                        path_to_toggle = Some(r.path_id.clone());
                                    }
                                    let key_resp = ui.add(
                                        egui::Label::new(
                                            RichText::new(&r.key_label)
                                                .monospace()
                                                .size(11.8)
                                                .strong()
                                                .color(if r.is_doc_root {
                                                    p.accent
                                                } else {
                                                    p.text_primary
                                                }),
                                        )
                                        .sense(Sense::click())
                                        .wrap_mode(egui::TextWrapMode::Truncate),
                                    );
                                    if key_resp.clicked() {
                                        path_to_toggle = Some(r.path_id.clone());
                                    }
                                } else {
                                    ui.add_space(18.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&r.key_label)
                                                .monospace()
                                                .size(11.8)
                                                .color(p.text_secondary),
                                        )
                                        .wrap_mode(egui::TextWrapMode::Truncate),
                                    );
                                }
                            });

                            // 2. Value
                            row.col(|ui| {
                                let val_resp = ui.add(
                                    egui::Label::new(
                                        RichText::new(&r.value_preview)
                                            .monospace()
                                            .size(11.6)
                                            .color(r.value_color),
                                    )
                                    .selectable(true)
                                    .wrap_mode(egui::TextWrapMode::Truncate),
                                );
                                if r.value_preview.len() > 48 {
                                    val_resp.on_hover_text(&r.copy_payload);
                                }
                            });

                            // 3. BSON / JSON Type Pill
                            row.col(|ui| {
                                pill_badge(
                                    ui,
                                    r.bson_type,
                                    r.type_color.gamma_multiply(0.16),
                                    r.type_color,
                                );
                            });

                            // 4. Quick Copy button
                            row.col(|ui| {
                                if ui
                                    .small_button("Copy")
                                    .on_hover_text(if r.is_doc_root {
                                        "Copy full document JSON"
                                    } else {
                                        "Copy field value"
                                    })
                                    .clicked()
                                {
                                    ui.ctx().copy_text(r.copy_payload.clone());
                                }
                            });
                        });
                    });
            },
        );
    });

    if let Some(path) = path_to_toggle {
        state.toggle(&path);
    }
}

/// Renders the standalone Document Explorer (with internal Tree / Pretty JSON switcher).
pub fn render_document_explorer(
    ui: &mut Ui,
    res: &QueryResult,
    state: &mut DocViewerState,
    p: &StudioPalette,
) {
    render_document_explorer_with_mode(ui, res, state, None, p);
}

/// DBeaver-style Vertical Record View: pivots columns vertically for inspecting wide records
/// without horizontal scrolling. Returns `Some((row_idx, col_idx))` if a cell is double-clicked
/// to open the Multi-Line Cell / JSON Popup Editor.
pub fn render_record_view(
    ui: &mut Ui,
    res: &QueryResult,
    state: &mut DocViewerState,
    p: &StudioPalette,
) -> Option<(usize, usize)> {
    let mut dbl_clicked_cell: Option<(usize, usize)> = None;

    if res.rows.is_empty() {
        let avail = ui.available_size();
        card_frame(p).show(ui, |ui| {
            ui.set_min_size(Vec2::new((avail.x - 20.0).max(180.0), 120.0));
            ui.vertical_centered(|ui| {
                ui.add_space(32.0);
                ui.label(RichText::new("No rows to inspect in Record View.").color(p.text_muted));
            });
        });
        return None;
    }

    let total_rows = res.rows.len();
    if state.record_row_idx >= total_rows {
        state.record_row_idx = total_rows - 1;
    }
    let row_idx = state.record_row_idx;

    // Record navigation + field filter toolbar
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(row_idx > 0, egui::Button::new("⏮ First"))
            .clicked()
        {
            state.record_row_idx = 0;
        }
        if ui
            .add_enabled(row_idx > 0, egui::Button::new("◀ Prev"))
            .clicked()
        {
            state.record_row_idx = row_idx.saturating_sub(1);
        }
        pill_badge(
            ui,
            &format!("Record #{} of {}", row_idx + 1, total_rows),
            p.accent_soft,
            p.accent,
        );
        if ui
            .add_enabled(row_idx + 1 < total_rows, egui::Button::new("Next ▶"))
            .clicked()
        {
            state.record_row_idx = (row_idx + 1).min(total_rows - 1);
        }
        if ui
            .add_enabled(row_idx + 1 < total_rows, egui::Button::new("Last ⏭"))
            .clicked()
        {
            state.record_row_idx = total_rows - 1;
        }
        ui.separator();
        ui.add(
            egui::TextEdit::singleline(&mut state.filter)
                .hint_text("Filter columns / fields...")
                .desired_width(210.0),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.small_button("Copy Record JSON").clicked() {
                let doc = row_to_json_document(&res.columns, &res.rows[row_idx]);
                if let Ok(pretty) = serde_json::to_string_pretty(&doc) {
                    ui.ctx().copy_text(pretty);
                }
            }
        });
    });

    ui.add_space(5.0);

    let q = state.filter.trim().to_lowercase();
    let row_data = &res.rows[row_idx];
    let matching_cols: Vec<(usize, &String, &CellValue)> = res
        .columns
        .iter()
        .enumerate()
        .map(|(ci, cn)| (ci, cn, row_data.get(ci).unwrap_or(&CellValue::Null)))
        .filter(|(_, cn, cv)| {
            q.is_empty()
                || cn.to_lowercase().contains(&q)
                || cv.display_text().to_lowercase().contains(&q)
        })
        .collect();

    let avail = ui.available_size();
    let inner_w = (avail.x - 4.0).max(220.0);
    let inner_h = (avail.y - 6.0).max(140.0);

    card_frame(p).inner_margin(Margin::same(6)).show(ui, |ui| {
        ui.allocate_ui_with_layout(
            Vec2::new((inner_w - 14.0).max(200.0), (inner_h - 14.0).max(120.0)),
            Layout::top_down(Align::LEFT),
            |ui| {
                TableBuilder::new(ui)
                    .id_salt("dbeaver_record_transpose_table")
                    .striped(true)
                    .resizable(true)
                    .cell_layout(Layout::left_to_right(Align::Center))
                    .min_scrolled_height(100.0)
                    .max_scroll_height((inner_h - 22.0).max(110.0))
                    .column(Column::exact(42.0).clip(true)) // #
                    .column(Column::initial(220.0).at_least(130.0).clip(true)) // Column / Field
                    .column(Column::initial(96.0).at_least(76.0).clip(true)) // Type
                    .column(Column::remainder().at_least(180.0).clip(true)) // Value
                    .column(Column::exact(56.0).clip(true)) // Copy
                    .header(26.0, |mut h| {
                        for title in ["#", "Field / Column", "Type", "Value (Double-click to expand)", ""] {
                            h.col(|ui| {
                                ui.label(
                                    RichText::new(title)
                                        .strong()
                                        .color(p.text_secondary),
                                );
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(27.0, matching_cols.len(), |mut row| {
                            let (ci, col_name, cell) = matching_cols[row.index()];
                            let raw_txt = cell.display_text();
                            let (type_lbl, type_col, val_col) = match cell {
                                CellValue::Null => ("NULL", p.text_muted, p.text_muted),
                                CellValue::Bool(_) => ("Bool", p.purple, p.purple),
                                CellValue::Int(_) => ("Int64", p.warning, p.accent),
                                CellValue::Float(_) => ("Float", p.gold, p.accent),
                                CellValue::Bytes(_) => ("Bytes", p.teal, p.teal),
                                CellValue::Text(s) => {
                                    let t = s.trim();
                                    if t.starts_with('{') && t.ends_with('}') {
                                        ("Object", p.accent, p.success)
                                    } else if t.starts_with('[') && t.ends_with(']') {
                                        ("Array", p.purple, p.success)
                                    } else if s.len() == 24
                                        && s.chars().all(|c| c.is_ascii_hexdigit())
                                    {
                                        ("ObjectId", p.teal, p.teal)
                                    } else if looks_like_iso_date(s) {
                                        ("Date", p.accent, p.accent)
                                    } else {
                                        ("Text", p.success, p.text_primary)
                                    }
                                }
                            };
                            let single_line = raw_txt.replace(['\r', '\n'], " ↵ ");

                            row.col(|ui| {
                                ui.label(
                                    RichText::new(format!("{}", ci + 1))
                                        .monospace()
                                        .color(p.text_muted),
                                );
                            });
                            row.col(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(col_name)
                                            .monospace()
                                            .strong()
                                            .color(p.text_primary),
                                    )
                                    .wrap_mode(egui::TextWrapMode::Truncate),
                                );
                            });
                            row.col(|ui| {
                                pill_badge(
                                    ui,
                                    type_lbl,
                                    type_col.gamma_multiply(0.16),
                                    type_col,
                                );
                            });
                            row.col(|ui| {
                                let resp = ui.add(
                                    egui::Label::new(
                                        RichText::new(&single_line)
                                            .monospace()
                                            .color(val_col),
                                    )
                                    .sense(Sense::click())
                                    .wrap_mode(egui::TextWrapMode::Truncate),
                                );
                                if resp.double_clicked() {
                                    dbl_clicked_cell = Some((row_idx, ci));
                                }
                                if single_line.len() > 50 {
                                    resp.on_hover_text(&raw_txt);
                                }
                            });
                            row.col(|ui| {
                                if ui.small_button("Copy").clicked() {
                                    ui.ctx().copy_text(raw_txt);
                                }
                            });
                        });
                    });
            },
        );
    });

    dbl_clicked_cell
}
