// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

//! Studio 3T-Style Stage-by-Stage MongoDB / AWS DocumentDB Aggregation Pipeline Builder.
//!
//! Lets users assemble `$match`, `$project`, `$group`, `$sort`, `$limit`, `$skip`,
//! `$unwind`, `$addFields`, `$lookup`, and `$count` stages interactively, toggle stages
//! on/off without deleting them, preview live output up to any stage, and export to
//! `mongosh` or application driver code (`</> Code`).

use crate::doc_viewer::{
    render_document_explorer_with_mode, render_record_view, DataDisplayMode, DocViewerState,
};
use crate::models::QueryResult;
use crate::theme::{
    accent_button, card_frame, ghost_button, pill_badge, segmented_pill, tile_frame, StudioPalette,
};
use egui::{Align, CornerRadius, Layout, Margin, RichText, ScrollArea, Stroke, Ui, Vec2};
use serde_json::{Map, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AggStageOp {
    Match,
    Project,
    Group,
    Sort,
    Limit,
    Skip,
    Unwind,
    AddFields,
    Lookup,
    Count,
}

impl AggStageOp {
    pub fn all() -> [Self; 10] {
        [
            Self::Match,
            Self::Project,
            Self::Group,
            Self::Sort,
            Self::Limit,
            Self::Skip,
            Self::Unwind,
            Self::AddFields,
            Self::Lookup,
            Self::Count,
        ]
    }

    pub fn operator_name(self) -> &'static str {
        match self {
            Self::Match => "$match",
            Self::Project => "$project",
            Self::Group => "$group",
            Self::Sort => "$sort",
            Self::Limit => "$limit",
            Self::Skip => "$skip",
            Self::Unwind => "$unwind",
            Self::AddFields => "$addFields",
            Self::Lookup => "$lookup",
            Self::Count => "$count",
        }
    }

    pub fn default_body(self) -> &'static str {
        match self {
            Self::Match => "{\n  \"status\": \"active\"\n}",
            Self::Project => "{\n  \"_id\": 1,\n  \"status\": 1\n}",
            Self::Group => "{\n  \"_id\": \"$status\",\n  \"count\": { \"$sum\": 1 }\n}",
            Self::Sort => "{\n  \"_id\": -1\n}",
            Self::Limit => "50",
            Self::Skip => "0",
            Self::Unwind => "\"$tags\"",
            Self::AddFields => "{\n  \"inspected\": true\n}",
            Self::Lookup => "{\n  \"from\": \"other_collection\",\n  \"localField\": \"_id\",\n  \"foreignField\": \"parent_id\",\n  \"as\": \"joined\"\n}",
            Self::Count => "\"total_matching\"",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AggStage {
    pub enabled: bool,
    pub op: AggStageOp,
    pub body: String,
}

impl AggStage {
    pub fn new(op: AggStageOp) -> Self {
        Self {
            enabled: true,
            op,
            body: op.default_body().to_string(),
        }
    }

    pub fn to_stage_json(&self) -> Result<Value, String> {
        let trimmed = self.body.trim();
        let parsed: Value = match self.op {
            AggStageOp::Limit | AggStageOp::Skip => {
                let n = trimmed.parse::<i64>().map_err(|_| {
                    format!("{} expects an integer (got `{}`)", self.op.operator_name(), trimmed)
                })?;
                Value::Number(n.into())
            }
            AggStageOp::Count | AggStageOp::Unwind => {
                if trimmed.starts_with('{') || trimmed.starts_with('"') {
                    serde_json::from_str(trimmed).map_err(|e| {
                        format!("Invalid JSON in {}: {}", self.op.operator_name(), e)
                    })?
                } else {
                    Value::String(trimmed.to_string())
                }
            }
            _ => {
                let v: Value = serde_json::from_str(trimmed).map_err(|e| {
                    format!("Invalid JSON object in {}: {}", self.op.operator_name(), e)
                })?;
                if !v.is_object() {
                    return Err(format!(
                        "{} body must be a JSON object {{ ... }}",
                        self.op.operator_name()
                    ));
                }
                v
            }
        };
        let mut wrapper = Map::new();
        wrapper.insert(self.op.operator_name().to_string(), parsed);
        Ok(Value::Object(wrapper))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AggPipelineState {
    pub schema: String,
    pub collection: String,
    pub stages: Vec<AggStage>,
    /// `None` = run full pipeline; `Some(i)` = preview output up through stage `i` (inclusive).
    pub preview_upto_stage: Option<usize>,
    pub view_mode: DataDisplayMode,
}

impl AggPipelineState {
    pub fn new_default(schema: String, collection: String) -> Self {
        Self {
            schema,
            collection,
            stages: vec![
                AggStage {
                    enabled: true,
                    op: AggStageOp::Match,
                    body: "{\n  \n}".into(),
                },
                AggStage {
                    enabled: true,
                    op: AggStageOp::Limit,
                    body: "100".into(),
                },
            ],
            preview_upto_stage: None,
            view_mode: DataDisplayMode::Tree,
        }
    }

    /// Builds a cross-DB raw MongoDB `{ "$db": ..., "aggregate": ..., "pipeline": [...], "cursor": {} }` command.
    pub fn build_command_json(&self, max_stage_inclusive: Option<usize>) -> Result<String, String> {
        let cap = max_stage_inclusive
            .map(|i| (i + 1).min(self.stages.len()))
            .unwrap_or(self.stages.len());
        let mut pipeline = Vec::new();
        for (idx, st) in self.stages.iter().take(cap).enumerate() {
            if !st.enabled {
                continue;
            }
            let val = st
                .to_stage_json()
                .map_err(|e| format!("Stage #{} ({}): {}", idx + 1, st.op.operator_name(), e))?;
            pipeline.push(val);
        }
        let mut cmd = Map::new();
        if !self.schema.trim().is_empty() {
            cmd.insert("$db".into(), Value::String(self.schema.trim().to_string()));
        }
        cmd.insert("aggregate".into(), Value::String(self.collection.clone()));
        cmd.insert("pipeline".into(), Value::Array(pipeline));
        cmd.insert("cursor".into(), serde_json::json!({}));
        serde_json::to_string(&Value::Object(cmd)).map_err(|e| e.to_string())
    }

    pub fn build_mongosh_script(&self) -> Result<String, String> {
        let mut pipeline = Vec::new();
        for st in &self.stages {
            if st.enabled {
                pipeline.push(st.to_stage_json()?);
            }
        }
        let pretty = serde_json::to_string_pretty(&pipeline).unwrap_or_else(|_| "[]".into());
        if self.schema.trim().is_empty() {
            Ok(format!("db.getCollection(\"{}\").aggregate({});", self.collection, pretty))
        } else {
            Ok(format!(
                "db.getSiblingDB(\"{}\").getCollection(\"{}\").aggregate({});",
                self.schema, self.collection, pretty
            ))
        }
    }
}

pub enum AggUiAction {
    None,
    RunCommand(String),
    OpenInShell(String),
    OpenCodeGen(String),
    EditCell(usize, usize),
}

/// Renders the Studio 3T Stage-by-Stage Aggregation Editor (left stage cards + right live output).
#[allow(clippy::too_many_arguments)]
pub fn render_aggregation_builder(
    ui: &mut Ui,
    state: &mut AggPipelineState,
    available_collections: &[String],
    running: bool,
    result: Option<&QueryResult>,
    error: Option<&str>,
    doc_viewer: &mut DocViewerState,
    p: &StudioPalette,
) -> AggUiAction {
    let mut action = AggUiAction::None;
    let mut local_parse_err: Option<String> = None;

    // Top Header Toolbar (2 crisp non-overlapping rows: Pipeline controls on row 1, View & Export on row 2)
    tile_frame(p, Some(p.teal))
        .fill(p.chrome_bg)
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 5.0;
                ui.horizontal(|ui| {
                    pill_badge(ui, "AGGREGATION PIPELINE", p.success_soft, p.teal);
                    if !state.schema.is_empty() {
                        ui.label(
                            RichText::new(format!("{}.", state.schema))
                                .monospace()
                                .color(p.text_muted),
                        );
                    }
                    egui::ComboBox::from_id_salt("agg_coll_picker")
                        .width(180.0)
                        .selected_text(if state.collection.is_empty() {
                            "Select collection..."
                        } else {
                            &state.collection
                        })
                        .show_ui(ui, |ui| {
                            for c in available_collections {
                                ui.selectable_value(&mut state.collection, c.clone(), c);
                            }
                        });

                    if ui.button("+ Add Stage").clicked() {
                        state.stages.push(AggStage::new(AggStageOp::Match));
                    }

                    if running {
                        ui.spinner();
                        ui.label(RichText::new("Running pipeline...").color(p.accent));
                    } else if accent_button(ui, p, "▶ Run Full Pipeline").clicked() {
                        state.preview_upto_stage = None;
                        match state.build_command_json(None) {
                            Ok(cmd) => action = AggUiAction::RunCommand(cmd),
                            Err(e) => local_parse_err = Some(e),
                        }
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ghost_button(ui, p, "</> Code", false)
                            .on_hover_text(
                                "Generate Python, Node.js, Rust, Go, Java, or C# driver code",
                            )
                            .clicked()
                        {
                            match state.build_command_json(None) {
                                Ok(cmd) => action = AggUiAction::OpenCodeGen(cmd),
                                Err(e) => local_parse_err = Some(e),
                            }
                        }
                        if ghost_button(ui, p, "Open in Shell", false).clicked() {
                            match state.build_mongosh_script() {
                                Ok(sc) => action = AggUiAction::OpenInShell(sc),
                                Err(e) => local_parse_err = Some(e),
                            }
                        }
                    });
                });

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Output View:")
                            .size(11.5)
                            .color(p.text_muted),
                    );
                    segmented_pill(
                        ui,
                        p,
                        &mut state.view_mode,
                        &[
                            (DataDisplayMode::Tree, "Tree"),
                            (DataDisplayMode::Table, "Table"),
                            (DataDisplayMode::Json, "JSON"),
                            (DataDisplayMode::Record, "Record"),
                        ],
                    );
                    if let Some(upto) = state.preview_upto_stage {
                        pill_badge(
                            ui,
                            &format!("Previewing through Stage #{}", upto + 1),
                            p.warning_soft,
                            p.warning,
                        );
                    }
                });
            });
        });

    if let Some(err_s) = local_parse_err.as_deref().or(error) {
        ui.add_space(5.0);
        egui::Frame::NONE
            .fill(p.danger_soft)
            .stroke(Stroke::new(1.0_f32, p.danger))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.label(RichText::new(err_s).monospace().color(p.danger));
            });
    }

    ui.add_space(6.0);

    // Split Workspace: Left = Stage Cards (42% width), Right = Live Stage/Pipeline Output (58% width)
    let avail = ui.available_size();
    let total_w = avail.x.max(420.0);
    let body_h = (avail.y - 4.0).max(200.0);
    let left_w = (total_w * 0.40).clamp(280.0, 520.0);
    let right_w = (total_w - left_w - 10.0).max(220.0);

    let mut remove_idx: Option<usize> = None;
    let mut move_up_idx: Option<usize> = None;
    let mut move_down_idx: Option<usize> = None;
    let mut preview_stage_click: Option<usize> = None;

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;

        // LEFT: Stage-by-Stage Pipeline Builder
        ui.allocate_ui_with_layout(
            Vec2::new(left_w, body_h),
            Layout::top_down(Align::LEFT),
            |ui| {
                card_frame(p).inner_margin(Margin::same(8)).show(ui, |ui| {
                    ui.set_min_size(Vec2::new(left_w - 18.0, body_h - 18.0));
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("Pipeline Stages ({})", state.stages.len()))
                                .strong()
                                .color(p.text_primary),
                        );
                        if let Some(upto) = state.preview_upto_stage {
                            pill_badge(
                                ui,
                                &format!("Previewing up to #{}", upto + 1),
                                p.warning_soft,
                                p.warning,
                            );
                        }
                    });
                    ui.add_space(6.0);

                    ScrollArea::vertical()
                        .id_salt("agg_stages_vscroll")
                        .max_height((body_h - 56.0).max(120.0))
                        .show(ui, |ui| {
                            let stage_count = state.stages.len();
                            for (idx, st) in state.stages.iter_mut().enumerate() {
                                let is_preview_target = state.preview_upto_stage == Some(idx);
                                let border_col = if !st.enabled {
                                    p.card_border
                                } else if is_preview_target {
                                    p.warning
                                } else {
                                    p.teal.gamma_multiply(0.75)
                                };
                                tile_frame(p, Some(border_col))
                                    .fill(if st.enabled { p.subtle_bg } else { p.canvas_bg })
                                    .inner_margin(Margin::same(8))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.checkbox(&mut st.enabled, "");
                                            pill_badge(
                                                ui,
                                                &format!("#{}", idx + 1),
                                                p.accent_soft,
                                                p.accent,
                                            );
                                            let prev_op = st.op;
                                            egui::ComboBox::from_id_salt(("agg_op", idx))
                                                .width(115.0)
                                                .selected_text(
                                                    RichText::new(st.op.operator_name())
                                                        .monospace()
                                                        .strong(),
                                                )
                                                .show_ui(ui, |ui| {
                                                    for op in AggStageOp::all() {
                                                        ui.selectable_value(
                                                            &mut st.op,
                                                            op,
                                                            op.operator_name(),
                                                        );
                                                    }
                                                });
                                            if st.op != prev_op {
                                                st.body = st.op.default_body().to_string();
                                            }

                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if ui
                                                        .small_button(
                                                            RichText::new("×").color(p.danger),
                                                        )
                                                        .on_hover_text("Remove stage")
                                                        .clicked()
                                                    {
                                                        remove_idx = Some(idx);
                                                    }
                                                    if idx + 1 < stage_count
                                                        && ui
                                                            .small_button("↓")
                                                            .on_hover_text("Move stage down")
                                                            .clicked()
                                                    {
                                                        move_down_idx = Some(idx);
                                                    }
                                                    if idx > 0
                                                        && ui
                                                            .small_button("↑")
                                                            .on_hover_text("Move stage up")
                                                            .clicked()
                                                    {
                                                        move_up_idx = Some(idx);
                                                    }
                                                    if ui
                                                        .small_button("▶ Preview")
                                                        .on_hover_text(
                                                            "Run pipeline up through this stage",
                                                        )
                                                        .clicked()
                                                    {
                                                        preview_stage_click = Some(idx);
                                                    }
                                                },
                                            );
                                        });
                                        ui.add_space(4.0);
                                        ui.add(
                                            egui::TextEdit::multiline(&mut st.body)
                                                .code_editor()
                                                .desired_rows(
                                                    if matches!(
                                                        st.op,
                                                        AggStageOp::Limit
                                                            | AggStageOp::Skip
                                                            | AggStageOp::Count
                                                            | AggStageOp::Unwind
                                                    ) {
                                                        1
                                                    } else {
                                                        3
                                                    },
                                                )
                                                .desired_width(ui.available_width()),
                                        );
                                    });
                                ui.add_space(6.0);
                            }
                        });
                });
            },
        );

        // RIGHT: Output Preview (Tree | Table | JSON | Record)
        ui.allocate_ui_with_layout(
            Vec2::new(right_w, body_h),
            Layout::top_down(Align::LEFT),
            |ui| {
                if let Some(res) = result {
                    match state.view_mode {
                        DataDisplayMode::Tree => {
                            render_document_explorer_with_mode(
                                ui,
                                res,
                                doc_viewer,
                                Some(false),
                                p,
                            );
                        }
                        DataDisplayMode::Json => {
                            render_document_explorer_with_mode(
                                ui,
                                res,
                                doc_viewer,
                                Some(true),
                                p,
                            );
                        }
                        DataDisplayMode::Record => {
                            if let Some((r, c)) = render_record_view(ui, res, doc_viewer, p) {
                                action = AggUiAction::EditCell(r, c);
                            }
                        }
                        DataDisplayMode::Table => {
                            card_frame(p).inner_margin(Margin::same(8)).show(ui, |ui| {
                                ui.set_min_size(Vec2::new(right_w - 18.0, body_h - 18.0));
                                ScrollArea::both()
                                    .id_salt("agg_table_scroll")
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        egui::Grid::new("agg_flat_tbl")
                                            .striped(true)
                                            .spacing([14.0, 6.0])
                                            .show(ui, |ui| {
                                                for col in &res.columns {
                                                    ui.label(
                                                        RichText::new(col)
                                                            .strong()
                                                            .color(p.accent),
                                                    );
                                                }
                                                ui.end_row();
                                                for row in res.rows.iter().take(200) {
                                                    for cell in row {
                                                        ui.label(
                                                            RichText::new(cell.display_text())
                                                                .monospace(),
                                                        );
                                                    }
                                                    ui.end_row();
                                                }
                                            });
                                    });
                            });
                        }
                    }
                } else {
                    card_frame(p).show(ui, |ui| {
                        ui.set_min_size(Vec2::new(right_w - 22.0, body_h - 22.0));
                        ui.vertical_centered(|ui| {
                            ui.add_space(60.0);
                            ui.label(
                                RichText::new(
                                    "Click '▶ Run Full Pipeline' or '▶ Preview' on any stage card to inspect live output.",
                                )
                                .color(p.text_muted),
                            );
                        });
                    });
                }
            },
        );
    });

    if let Some(ri) = remove_idx {
        if state.stages.len() > 1 {
            state.stages.remove(ri);
        }
    }
    if let Some(ui_idx) = move_up_idx {
        state.stages.swap(ui_idx - 1, ui_idx);
    }
    if let Some(di_idx) = move_down_idx {
        state.stages.swap(di_idx, di_idx + 1);
    }
    if let Some(stage_idx) = preview_stage_click {
        state.preview_upto_stage = Some(stage_idx);
        if let Ok(cmd) = state.build_command_json(Some(stage_idx)) {
            action = AggUiAction::RunCommand(cmd);
        }
    }

    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_full_and_partial_stage_aggregation_commands() {
        let mut st = AggPipelineState::new_default("analytics_db".into(), "events".into());
        st.stages = vec![
            AggStage {
                enabled: true,
                op: AggStageOp::Match,
                body: r#"{"engine": "DocumentDB"}"#.into(),
            },
            AggStage {
                enabled: false,
                op: AggStageOp::Skip,
                body: "10".into(),
            },
            AggStage {
                enabled: true,
                op: AggStageOp::Group,
                body: r#"{"_id": "$engine", "total": {"$sum": 1}}"#.into(),
            },
            AggStage {
                enabled: true,
                op: AggStageOp::Limit,
                body: "25".into(),
            },
        ];

        let full = st.build_command_json(None).expect("full pipeline");
        let parsed: Value = serde_json::from_str(&full).unwrap();
        assert_eq!(parsed["$db"], "analytics_db");
        assert_eq!(parsed["aggregate"], "events");
        // Disabled $skip stage is omitted -> 3 stages
        assert_eq!(parsed["pipeline"].as_array().unwrap().len(), 3);

        // Partial preview up through stage 0 ($match only)
        let partial = st.build_command_json(Some(0)).expect("stage 0 preview");
        let parsed_p: Value = serde_json::from_str(&partial).unwrap();
        assert_eq!(parsed_p["pipeline"].as_array().unwrap().len(), 1);
    }
}
