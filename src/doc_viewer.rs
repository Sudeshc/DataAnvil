// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::icons::paint_chevron;
use crate::models::{CellValue, QueryResult};
use crate::theme::{card_frame, pill_badge, StudioPalette};
use egui::{Align, CornerRadius, Layout, Margin, RichText, ScrollArea, Stroke, Ui, Vec2};
use serde_json::{Map, Value};

/// Persistent UI state for the MongoDB Compass / Studio 3T-style Document Explorer.
#[derive(Debug, Clone)]
pub struct DocViewerState {
    pub raw_json_mode: bool,
    pub filter: String,
    pub expand_epoch: u64,
    pub default_expanded: bool,
}

impl Default for DocViewerState {
    fn default() -> Self {
        Self {
            raw_json_mode: false,
            filter: String::new(),
            expand_epoch: 0,
            default_expanded: true,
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

/// Renders an interactive collapsible Document Tree Explorer (or Pretty Raw JSON)
/// for MongoDB, AWS DocumentDB, Elasticsearch, CouchDB, DynamoDB, and SQL results.
pub fn render_document_explorer(
    ui: &mut Ui,
    res: &QueryResult,
    state: &mut DocViewerState,
    p: &StudioPalette,
) {
    // Toolbar: Tree / Raw JSON toggle, search filter, Expand All / Collapse All, Copy All
    ui.horizontal_wrapped(|ui| {
        if ui
            .selectable_label(!state.raw_json_mode, "Document Tree")
            .clicked()
        {
            state.raw_json_mode = false;
        }
        if ui
            .selectable_label(state.raw_json_mode, "Pretty JSON")
            .clicked()
        {
            state.raw_json_mode = true;
        }
        ui.separator();
        ui.add(
            egui::TextEdit::singleline(&mut state.filter)
                .hint_text("Search inside documents...")
                .desired_width(210.0),
        );
        if !state.raw_json_mode {
            if ui.small_button("Expand All").clicked() {
                state.default_expanded = true;
                state.expand_epoch = state.expand_epoch.wrapping_add(1);
            }
            if ui.small_button("Collapse All").clicked() {
                state.default_expanded = false;
                state.expand_epoch = state.expand_epoch.wrapping_add(1);
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.small_button("Copy All JSON").clicked() {
                let all_docs: Vec<Value> = res
                    .rows
                    .iter()
                    .take(200)
                    .map(|r| row_to_json_document(&res.columns, r))
                    .collect();
                if let Ok(pretty) = serde_json::to_string_pretty(&all_docs) {
                    ui.ctx().copy_text(pretty);
                }
            }
            if !res.message.is_empty() {
                pill_badge(ui, &res.message, p.accent_soft, p.accent);
            }
        });
    });

    ui.add_space(6.0);

    let q = state.filter.trim().to_lowercase();
    let docs: Vec<(usize, Value)> = res
        .rows
        .iter()
        .take(200)
        .enumerate()
        .map(|(idx, r)| (idx, row_to_json_document(&res.columns, r)))
        .filter(|(_, d)| q.is_empty() || d.to_string().to_lowercase().contains(&q))
        .collect();

    let avail = ui.available_size();
    let inner_w = (avail.x - 24.0).max(200.0);
    let inner_h = (avail.y - 24.0).max(140.0);

    if state.raw_json_mode {
        let only_vals: Vec<&Value> = docs.iter().map(|(_, v)| v).collect();
        let pretty = serde_json::to_string_pretty(&only_vals).unwrap_or_else(|_| "[]".into());
        card_frame(p).inner_margin(Margin::same(10)).show(ui, |ui| {
            ui.set_min_size(Vec2::new(inner_w, inner_h));
            ui.set_max_size(Vec2::new(inner_w, inner_h));
            ScrollArea::both()
                .id_salt("pretty_json_scroll")
                .auto_shrink([false, false])
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                .show(ui, |ui| {
                    ui.set_min_size(Vec2::new(
                        (inner_w - 18.0).max(160.0),
                        (inner_h - 18.0).max(100.0),
                    ));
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
        });
        return;
    }

    if docs.is_empty() {
        card_frame(p).inner_margin(Margin::same(10)).show(ui, |ui| {
            ui.set_min_size(Vec2::new(inner_w, inner_h));
            ui.vertical_centered(|ui| {
                ui.add_space(36.0);
                ui.label(
                    RichText::new("No matching documents to display.")
                        .size(12.5)
                        .color(p.text_muted),
                );
            });
        });
        return;
    }

    card_frame(p).inner_margin(Margin::same(8)).show(ui, |ui| {
        ui.set_min_size(Vec2::new(inner_w + 4.0, inner_h + 4.0));
        ui.set_max_size(Vec2::new(inner_w + 4.0, inner_h + 4.0));
        ScrollArea::both()
            .id_salt("doc_tree_scroll")
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
            .show(ui, |ui| {
                let card_w = (inner_w - 20.0).max(200.0);
                for (idx, doc) in &docs {
                    let id_preview = doc
                        .get("_id")
                        .or_else(|| doc.get("id"))
                        .map(|v| match v {
                            Value::String(s) => s.clone(),
                            other => other.to_string(),
                        })
                        .unwrap_or_default();
                    let field_count = doc.as_object().map(|m| m.len()).unwrap_or(0);

                    egui::Frame::NONE
                        .fill(p.subtle_bg)
                        .stroke(Stroke::new(1.1_f32, p.card_border))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::symmetric(10, 7))
                        .show(ui, |ui| {
                            ui.set_min_width(card_w);
                            ui.horizontal(|ui| {
                                pill_badge(ui, &format!("#{}", idx + 1), p.accent_soft, p.accent);
                                if !id_preview.is_empty() {
                                    ui.label(
                                        RichText::new(format!("_id: {}", id_preview))
                                            .monospace()
                                            .size(11.5)
                                            .strong()
                                            .color(p.teal),
                                    );
                                }
                                ui.label(
                                    RichText::new(format!("{{ {} fields }}", field_count))
                                        .monospace()
                                        .size(10.5)
                                        .color(p.text_muted),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.small_button("Copy JSON").clicked() {
                                        if let Ok(pretty) = serde_json::to_string_pretty(doc) {
                                            ui.ctx().copy_text(pretty);
                                        }
                                    }
                                });
                            });
                            ui.add_space(4.0);
                            if let Value::Object(map) = doc {
                                for (k, v) in map {
                                    render_json_node(
                                        ui,
                                        k,
                                        v,
                                        (*idx, k.as_str(), state.expand_epoch),
                                        state.default_expanded,
                                        p,
                                    );
                                }
                            }
                        });
                    ui.add_space(6.0);
                }
            });
    });
}

fn render_json_node(
    ui: &mut Ui,
    key: &str,
    val: &Value,
    salt: (usize, &str, u64),
    default_open: bool,
    p: &StudioPalette,
) {
    let chev_col = p.text_secondary;
    let chev_accent = p.accent;
    match val {
        Value::Object(map) => {
            egui::CollapsingHeader::new(
                RichText::new(format!("{}:  {{ {} fields }}", key, map.len()))
                    .monospace()
                    .size(11.5)
                    .color(p.accent),
            )
            .icon(move |ui, openness, resp| {
                paint_chevron(
                    ui.painter(),
                    resp.rect,
                    openness,
                    if resp.hovered() { chev_accent } else { chev_col },
                );
            })
            .id_salt(("doc_obj", salt.0, salt.1, salt.2))
            .default_open(default_open)
            .show(ui, |ui| {
                for (ck, cv) in map {
                    render_json_node(
                        ui,
                        ck,
                        cv,
                        (salt.0, ck.as_str(), salt.2),
                        default_open,
                        p,
                    );
                }
            });
        }
        Value::Array(arr) => {
            egui::CollapsingHeader::new(
                RichText::new(format!("{}:  [ {} items ]", key, arr.len()))
                    .monospace()
                    .size(11.5)
                    .color(p.purple),
            )
            .icon(move |ui, openness, resp| {
                paint_chevron(
                    ui.painter(),
                    resp.rect,
                    openness,
                    if resp.hovered() { chev_accent } else { chev_col },
                );
            })
            .id_salt(("doc_arr", salt.0, salt.1, salt.2))
            .default_open(default_open && arr.len() <= 8)
            .show(ui, |ui| {
                for (i, item) in arr.iter().enumerate() {
                    let lbl = format!("[{}]", i);
                    render_json_node(
                        ui,
                        &lbl,
                        item,
                        (salt.0, &format!("{}_{}", salt.1, i), salt.2),
                        default_open,
                        p,
                    );
                }
            });
        }
        scalar => {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{}:", key))
                        .monospace()
                        .size(11.5)
                        .strong()
                        .color(p.text_secondary),
                );
                let (text, col) = match scalar {
                    Value::Null => ("null".to_string(), p.text_muted),
                    Value::Bool(b) => (b.to_string(), p.purple),
                    Value::Number(n) => (n.to_string(), p.warning),
                    Value::String(s) => {
                        if s.len() == 24 && s.chars().all(|c| c.is_ascii_hexdigit()) {
                            (format!("ObjectId(\"{}\")", s), p.teal)
                        } else {
                            (format!("\"{}\"", s), p.success)
                        }
                    }
                    other => (other.to_string(), p.text_primary),
                };
                ui.add(
                    egui::Label::new(RichText::new(text).monospace().size(11.5).color(col))
                        .selectable(true)
                        .wrap(),
                );
            });
        }
    }
}
