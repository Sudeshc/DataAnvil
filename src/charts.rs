// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::models::QueryResult;
use crate::theme::{card_frame, pill_badge, segmented_pill, StudioPalette};
use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Layout, Margin, Pos2, Rect, RichText, ScrollArea,
    Sense, Stroke, Ui, Vec2,
};
use egui_extras::{Column, TableBuilder};
use std::collections::BTreeMap;
use std::f32::consts::TAU;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartKind {
    VerticalBar,
    HorizontalBar,
    LineArea,
    DonutShare,
}

impl ChartKind {
    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            ChartKind::VerticalBar => "Bar Chart",
            ChartKind::HorizontalBar => "Horizontal Bar",
            ChartKind::LineArea => "Line / Trend",
            ChartKind::DonutShare => "Donut Share",
        }
    }
}

/// Interactive chart configuration stored per query tab.
#[derive(Debug, Clone)]
pub struct ChartConfig {
    pub kind: ChartKind,
    pub label_col: usize,
    pub value_col: usize,
    pub max_items: usize,
    pub auto_initialized: bool,
}

impl Default for ChartConfig {
    fn default() -> Self {
        Self {
            kind: ChartKind::VerticalBar,
            label_col: 0,
            value_col: 1,
            max_items: 15,
            auto_initialized: false,
        }
    }
}

impl ChartConfig {
    /// Auto-detects the best label column and numeric value column for a freshly loaded result set.
    pub fn auto_detect(&mut self, result: &QueryResult) {
        if result.columns.is_empty() || result.rows.is_empty() {
            return;
        }
        let mut numeric_cols = Vec::new();
        let mut text_cols = Vec::new();
        for col_idx in 0..result.columns.len() {
            let mut num_hits = 0usize;
            let mut non_null = 0usize;
            for row in result.rows.iter().take(50) {
                if let Some(cell) = row.get(col_idx) {
                    if !cell.is_null() {
                        non_null += 1;
                        if cell.as_f64().is_some() {
                            num_hits += 1;
                        }
                    }
                }
            }
            if non_null > 0 && num_hits * 2 >= non_null {
                numeric_cols.push(col_idx);
            } else {
                text_cols.push(col_idx);
            }
        }

        self.label_col = text_cols.first().copied().unwrap_or(0);
        // Prefer the last numeric column (often `total`, `revenue`, `count`, `amount`)
        self.value_col = numeric_cols
            .iter()
            .rev()
            .copied()
            .find(|&c| c != self.label_col)
            .or_else(|| numeric_cols.first().copied())
            .unwrap_or(0);

        // If the label column looks like dates/months, pick Line/Trend automatically
        let lbl_name = result
            .columns
            .get(self.label_col)
            .map(|s| s.to_lowercase())
            .unwrap_or_default();
        if lbl_name.contains("date") || lbl_name.contains("month") || lbl_name.contains("day") || lbl_name.contains("year") {
            self.kind = ChartKind::LineArea;
        } else {
            self.kind = ChartKind::VerticalBar;
        }
        self.auto_initialized = true;
    }
}

/// Renders instant interactive visualizations directly from a `QueryResult`.
pub fn render_result_charts(
    ui: &mut Ui,
    result: &QueryResult,
    cfg: &mut ChartConfig,
    p: &StudioPalette,
) {
    if result.columns.is_empty() || result.rows.is_empty() {
        ui.label(
            RichText::new("Run a query returning rows to generate instant visualizations.")
                .color(p.text_muted),
        );
        return;
    }

    if !cfg.auto_initialized
        || cfg.label_col >= result.columns.len()
        || cfg.value_col >= result.columns.len()
    {
        cfg.auto_detect(result);
    }

    // Chart Controls Bar
    ui.horizontal_wrapped(|ui| {
        segmented_pill(
            ui,
            p,
            &mut cfg.kind,
            &[
                (ChartKind::VerticalBar, "Bar"),
                (ChartKind::HorizontalBar, "H-Bar"),
                (ChartKind::LineArea, "Line / Trend"),
                (ChartKind::DonutShare, "Donut"),
            ],
        );
        ui.separator();
        ui.label(RichText::new("Label (X):").size(12.0).color(p.text_muted));
        egui::ComboBox::from_id_salt("chart_x_col")
            .selected_text(&result.columns[cfg.label_col])
            .show_ui(ui, |ui| {
                for (i, name) in result.columns.iter().enumerate() {
                    ui.selectable_value(&mut cfg.label_col, i, name);
                }
            });

        ui.label(RichText::new("Metric (Y):").size(12.0).color(p.text_muted));
        egui::ComboBox::from_id_salt("chart_y_col")
            .selected_text(&result.columns[cfg.value_col])
            .show_ui(ui, |ui| {
                for (i, name) in result.columns.iter().enumerate() {
                    ui.selectable_value(&mut cfg.value_col, i, name);
                }
            });

        ui.label(RichText::new("Limit:").size(12.0).color(p.text_muted));
        egui::ComboBox::from_id_salt("chart_limit")
            .selected_text(format!("Top {}", cfg.max_items))
            .width(80.0)
            .show_ui(ui, |ui| {
                for n in [8usize, 15, 25, 50] {
                    ui.selectable_value(&mut cfg.max_items, n, format!("Top {}", n));
                }
            });
    });

    ui.add_space(6.0);

    // Extract `(label, numeric_value)` series
    let mut series: Vec<(String, f64)> = Vec::new();
    for row in result.rows.iter().take(cfg.max_items) {
        let lbl = row
            .get(cfg.label_col)
            .map(|c| c.display_text())
            .unwrap_or_else(|| "NULL".into());
        if let Some(val) = row.get(cfg.value_col).and_then(|c| c.as_f64()) {
            series.push((lbl, val));
        }
    }

    let avail = ui.available_size();
    let inner_w = (avail.x - 24.0).max(240.0);
    let inner_h = (avail.y - 24.0).max(160.0);

    if series.is_empty() {
        card_frame(p).show(ui, |ui| {
            ui.set_min_size(Vec2::new(inner_w, inner_h));
            ui.vertical_centered(|ui| {
                ui.add_space(36.0);
                ui.label(
                    RichText::new(format!(
                        "Column '{}' does not contain numeric values. Pick a numeric Metric (Y) column above.",
                        result.columns[cfg.value_col]
                    ))
                    .color(p.warning),
                );
            });
        });
        return;
    }

    let palette = [p.accent, p.teal, p.purple, p.success, p.warning, p.danger];

    card_frame(p).show(ui, |ui| {
        ui.set_min_size(Vec2::new(inner_w, inner_h));
        let title = format!(
            "{} by {}",
            result.columns[cfg.value_col], result.columns[cfg.label_col]
        );
        ui.label(RichText::new(title).strong().size(14.0).color(p.text_primary));
        ui.add_space(6.0);

        match cfg.kind {
            ChartKind::VerticalBar => paint_vertical_bars(ui, &series, p, &palette),
            ChartKind::HorizontalBar => paint_horizontal_bars(ui, &series, p, &palette),
            ChartKind::LineArea => paint_line_chart(ui, &series, p),
            ChartKind::DonutShare => paint_donut_chart(ui, &series, p, &palette),
        }
    });
}

fn format_compact_num(v: f64) -> String {
    let abs = v.abs();
    if abs >= 1_000_000.0 {
        format!("{:.2}M", v / 1_000_000.0)
    } else if abs >= 10_000.0 {
        format!("{:.1}k", v / 1_000.0)
    } else if v.fract().abs() < 1e-6 {
        format!("{:.0}", v)
    } else {
        format!("{:.2}", v)
    }
}

fn paint_vertical_bars(ui: &mut Ui, series: &[(String, f64)], p: &StudioPalette, colors: &[Color32]) {
    let desired = Vec2::new(
        ui.available_width().max(300.0),
        (ui.available_height() - 12.0).max(200.0),
    );
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);

    let plot = Rect::from_min_max(
        Pos2::new(rect.left() + 56.0, rect.top() + 18.0),
        Pos2::new(rect.right() - 16.0, rect.bottom() - 34.0),
    );
    let max_val = series
        .iter()
        .map(|(_, v)| v.max(0.0))
        .fold(0.0_f64, f64::max)
        .max(1.0);

    // Horizontal grid lines
    for step in 0..=4 {
        let frac = step as f32 / 4.0;
        let y = plot.bottom() - frac * plot.height();
        painter.line_segment(
            [Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)],
            Stroke::new(1.0_f32, p.card_border.gamma_multiply(0.5)),
        );
        painter.text(
            Pos2::new(plot.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            format_compact_num(max_val * frac as f64),
            FontId::monospace(10.0),
            p.text_muted,
        );
    }

    let n = series.len() as f32;
    let slot_w = plot.width() / n.max(1.0);
    let bar_w = (slot_w * 0.62).clamp(10.0, 56.0);
    let hover_pos = resp.hover_pos();

    for (i, (label, val)) in series.iter().enumerate() {
        let cx = plot.left() + (i as f32 + 0.5) * slot_w;
        let h = ((*val).max(0.0) / max_val) as f32 * plot.height();
        let bar_rect = Rect::from_min_max(
            Pos2::new(cx - bar_w * 0.5, plot.bottom() - h.max(2.0)),
            Pos2::new(cx + bar_w * 0.5, plot.bottom()),
        );
        let hovered = hover_pos.is_some_and(|hp| bar_rect.expand(4.0).contains(hp));
        let color = colors[i % colors.len()];
        painter.rect_filled(
            bar_rect,
            CornerRadius { nw: 4, ne: 4, sw: 0, se: 0 },
            if hovered { color } else { color.gamma_multiply(0.88) },
        );

        // Value atop bar
        if hovered || series.len() <= 12 {
            painter.text(
                Pos2::new(cx, bar_rect.top() - 4.0),
                Align2::CENTER_BOTTOM,
                format_compact_num(*val),
                FontId::monospace(10.5),
                if hovered { p.text_primary } else { p.text_secondary },
            );
        }

        // Truncated X label
        let short_lbl: String = if label.chars().count() > 12 {
            format!("{}..", label.chars().take(10).collect::<String>())
        } else {
            label.clone()
        };
        painter.text(
            Pos2::new(cx, plot.bottom() + 8.0),
            Align2::CENTER_TOP,
            short_lbl,
            FontId::proportional(10.5),
            if hovered { p.text_primary } else { p.text_muted },
        );
    }
}

fn paint_horizontal_bars(ui: &mut Ui, series: &[(String, f64)], p: &StudioPalette, colors: &[Color32]) {
    let max_val = series
        .iter()
        .map(|(_, v)| v.max(0.0))
        .fold(0.0_f64, f64::max)
        .max(1.0);
    ScrollArea::vertical()
        .id_salt("chart_hbars_scroll")
        .auto_shrink([false, false])
        .max_height((ui.available_height() - 8.0).max(160.0))
        .show(ui, |ui| {
        for (i, (label, val)) in series.iter().enumerate() {
            let color = colors[i % colors.len()];
            ui.horizontal(|ui| {
                ui.label(RichText::new(label).size(12.0).color(p.text_primary));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format_compact_num(*val))
                            .monospace()
                            .size(11.5)
                            .strong()
                            .color(p.text_secondary),
                    );
                });
            });
            let w = ui.available_width().max(80.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 10.0), Sense::hover());
            ui.painter()
                .rect_filled(rect, CornerRadius::same(4), p.subtle_bg);
            let fw = (((*val).max(0.0) / max_val) as f32 * w).max(4.0);
            ui.painter().rect_filled(
                Rect::from_min_size(rect.min, Vec2::new(fw, 10.0)),
                CornerRadius::same(4),
                color,
            );
            ui.add_space(4.0);
        }
    });
}

fn paint_line_chart(ui: &mut Ui, series: &[(String, f64)], p: &StudioPalette) {
    let desired = Vec2::new(
        ui.available_width().max(300.0),
        (ui.available_height() - 12.0).max(200.0),
    );
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);

    let plot = Rect::from_min_max(
        Pos2::new(rect.left() + 56.0, rect.top() + 18.0),
        Pos2::new(rect.right() - 18.0, rect.bottom() - 32.0),
    );
    let max_val = series
        .iter()
        .map(|(_, v)| *v)
        .fold(f64::NEG_INFINITY, f64::max)
        .max(1.0);
    let min_val = series
        .iter()
        .map(|(_, v)| *v)
        .fold(0.0_f64, f64::min)
        .min(0.0);
    let span = (max_val - min_val).max(1e-6);

    for step in 0..=4 {
        let frac = step as f32 / 4.0;
        let y = plot.bottom() - frac * plot.height();
        painter.line_segment(
            [Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)],
            Stroke::new(1.0_f32, p.card_border.gamma_multiply(0.5)),
        );
        painter.text(
            Pos2::new(plot.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            format_compact_num(min_val + span * frac as f64),
            FontId::monospace(10.0),
            p.text_muted,
        );
    }

    let n = series.len();
    let mut pts = Vec::with_capacity(n);
    for (i, (_, val)) in series.iter().enumerate() {
        let t = if n <= 1 {
            0.5
        } else {
            i as f32 / (n - 1) as f32
        };
        let x = plot.left() + t * plot.width();
        let y = plot.bottom() - ((*val - min_val) / span) as f32 * plot.height();
        pts.push(Pos2::new(x, y));
    }

    if pts.len() >= 2 {
        painter.add(egui::Shape::line(
            pts.clone(),
            Stroke::new(2.4_f32, p.accent),
        ));
    }

    let hover_pos = resp.hover_pos();
    for (i, &pt) in pts.iter().enumerate() {
        let hovered = hover_pos.is_some_and(|hp| hp.distance(pt) < 18.0);
        painter.circle_filled(pt, if hovered { 5.5 } else { 3.5 }, p.accent);
        if hovered || n <= 10 {
            painter.text(
                Pos2::new(pt.x, pt.y - 8.0),
                Align2::CENTER_BOTTOM,
                format_compact_num(series[i].1),
                FontId::monospace(10.5),
                if hovered { p.text_primary } else { p.text_secondary },
            );
        }
        if n <= 12 || i % ((n / 8).max(1)) == 0 {
            let lbl = &series[i].0;
            let short_lbl: String = if lbl.chars().count() > 10 {
                lbl.chars().take(10).collect()
            } else {
                lbl.clone()
            };
            painter.text(
                Pos2::new(pt.x, plot.bottom() + 8.0),
                Align2::CENTER_TOP,
                short_lbl,
                FontId::proportional(10.5),
                p.text_muted,
            );
        }
    }
}

fn paint_donut_chart(ui: &mut Ui, series: &[(String, f64)], p: &StudioPalette, colors: &[Color32]) {
    let total: f64 = series.iter().map(|(_, v)| v.max(0.0)).sum::<f64>().max(1e-6);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(170.0), Sense::hover());
        let painter = ui.painter();
        let center = rect.center();
        let radius = 64.0_f32;
        let stroke_w = 20.0_f32;

        let mut angle = -TAU / 4.0;
        for (i, (_, val)) in series.iter().enumerate() {
            let v = val.max(0.0);
            if v <= 0.0 {
                continue;
            }
            let sweep = (v / total) as f32 * TAU;
            let steps = (sweep * 24.0).ceil().max(4.0) as usize;
            let mut pts = Vec::with_capacity(steps + 1);
            for s in 0..=steps {
                let a = angle + (s as f32 / steps as f32) * sweep;
                pts.push(Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin()));
            }
            painter.add(egui::Shape::line(
                pts,
                Stroke::new(stroke_w, colors[i % colors.len()]),
            ));
            angle += sweep;
        }
        painter.text(
            center,
            Align2::CENTER_CENTER,
            format_compact_num(total),
            FontId::proportional(16.0),
            p.text_primary,
        );

        ui.add_space(14.0);
        ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
            for (i, (label, val)) in series.iter().enumerate() {
                let pct = (val.max(0.0) / total) * 100.0;
                ui.horizontal(|ui| {
                    let (dot, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                    ui.painter()
                        .circle_filled(dot.center(), 4.5, colors[i % colors.len()]);
                    ui.label(RichText::new(label).size(12.0).color(p.text_primary));
                    ui.label(
                        RichText::new(format!("{} ({:.1}%)", format_compact_num(*val), pct))
                            .monospace()
                            .size(11.5)
                            .color(p.text_secondary),
                    );
                });
            }
        });
    });
}

#[derive(Debug, Clone)]
struct ColumnProfileStats {
    col_idx: usize,
    name: String,
    kind_label: &'static str,
    total_rows: usize,
    non_null: usize,
    nulls: usize,
    completeness: f32,
    distinct: usize,
    is_numeric: bool,
    min_str: String,
    avg_str: String,
    max_str: String,
    top_vals: Vec<(String, usize)>,
}

#[derive(Debug, Clone)]
struct ProfilerUiState {
    filter: String,
    selected_col: usize,
    sort_col: usize,
    sort_asc: bool,
    card_mode: bool,
}

impl Default for ProfilerUiState {
    fn default() -> Self {
        Self {
            filter: String::new(),
            selected_col: 0,
            sort_col: 0,
            sort_asc: true,
            card_mode: false,
        }
    }
}

fn compute_column_profiles(result: &QueryResult) -> Vec<ColumnProfileStats> {
    let total_rows = result.rows.len();
    let mut out = Vec::with_capacity(result.columns.len());

    for (col_idx, col_name) in result.columns.iter().enumerate() {
        let mut nulls = 0usize;
        let mut freq: BTreeMap<String, usize> = BTreeMap::new();
        let mut num_count = 0usize;
        let mut bool_count = 0usize;
        let mut obj_count = 0usize;
        let mut arr_count = 0usize;
        let mut oid_count = 0usize;
        let mut date_count = 0usize;
        let mut num_min = f64::INFINITY;
        let mut num_max = f64::NEG_INFINITY;
        let mut num_sum = 0.0_f64;
        let mut min_len = usize::MAX;
        let mut max_len = 0usize;

        for row in &result.rows {
            match row.get(col_idx) {
                None => nulls += 1,
                Some(cell) if cell.is_null() => nulls += 1,
                Some(cell) => {
                    let txt = cell.display_text();
                    let trimmed = txt.trim();
                    let clen = txt.chars().count();
                    min_len = min_len.min(clen);
                    max_len = max_len.max(clen);
                    if trimmed.starts_with('{') && trimmed.ends_with('}') {
                        obj_count += 1;
                    } else if trimmed.starts_with('[') && trimmed.ends_with(']') {
                        arr_count += 1;
                    } else if trimmed.len() == 24 && trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
                        oid_count += 1;
                    } else if trimmed.len() >= 19
                        && trimmed.as_bytes().get(4) == Some(&b'-')
                        && trimmed.as_bytes().get(7) == Some(&b'-')
                        && matches!(trimmed.as_bytes().get(10), Some(&b'T') | Some(&b' '))
                    {
                        date_count += 1;
                    }
                    *freq.entry(txt).or_insert(0) += 1;
                    if matches!(cell, crate::models::CellValue::Bool(_)) {
                        bool_count += 1;
                    }
                    if let Some(v) = cell.as_f64() {
                        num_count += 1;
                        num_min = num_min.min(v);
                        num_max = num_max.max(v);
                        num_sum += v;
                    }
                }
            }
        }

        let non_null = total_rows.saturating_sub(nulls);
        let completeness = if total_rows == 0 {
            0.0
        } else {
            (non_null as f32 / total_rows as f32) * 100.0
        };
        let distinct = freq.len();
        let mut top_vals: Vec<(String, usize)> = freq.into_iter().collect();
        top_vals.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        top_vals.truncate(12);

        let half = non_null.max(1);
        let is_numeric = num_count > 0 && num_count * 2 >= half;
        let kind_label = if non_null == 0 {
            "Empty"
        } else if bool_count * 2 >= half {
            "Bool"
        } else if is_numeric {
            "Numeric"
        } else if obj_count * 2 >= half {
            "Object"
        } else if arr_count * 2 >= half {
            "Array"
        } else if oid_count * 2 >= half {
            "ObjectId"
        } else if date_count * 2 >= half {
            "Date"
        } else {
            "Text"
        };

        let (min_str, avg_str, max_str) = if is_numeric {
            let avg = num_sum / num_count as f64;
            (
                format_compact_num(num_min),
                format_compact_num(avg),
                format_compact_num(num_max),
            )
        } else if non_null > 0 {
            (
                format!("len {}", min_len),
                "—".into(),
                format!("len {}", max_len),
            )
        } else {
            ("—".into(), "—".into(), "—".into())
        };

        out.push(ColumnProfileStats {
            col_idx,
            name: col_name.clone(),
            kind_label,
            total_rows,
            non_null,
            nulls,
            completeness,
            distinct,
            is_numeric,
            min_str,
            avg_str,
            max_str,
            top_vals,
        });
    }

    out
}

/// Renders an instant, scalable Column Data Profiler across all columns in a `QueryResult`.
/// Defaults to a full-bleed sortable Grid + Top-Value Distribution Inspector that handles
/// 5 or 100+ columns effortlessly, with an optional Cards toggle.
pub fn render_column_profiler(ui: &mut Ui, result: &QueryResult, p: &StudioPalette) {
    if result.columns.is_empty() || result.rows.is_empty() {
        let avail = ui.available_size();
        card_frame(p).show(ui, |ui| {
            ui.set_min_size(Vec2::new(
                (avail.x - 24.0).max(200.0),
                (avail.y - 24.0).max(120.0),
            ));
            ui.vertical_centered(|ui| {
                ui.add_space(36.0);
                ui.label(
                    RichText::new(
                        "Run a query returning rows to profile column distributions and nulls.",
                    )
                    .color(p.text_muted),
                );
            });
        });
        return;
    }

    let state_id = ui.make_persistent_id(("col_profiler_state", result.columns.len()));
    let mut state: ProfilerUiState = ui
        .ctx()
        .data(|d| d.get_temp::<ProfilerUiState>(state_id))
        .unwrap_or_default();

    let all_profiles = compute_column_profiles(result);
    if state.selected_col >= all_profiles.len() {
        state.selected_col = 0;
    }

    let total_cells = result.columns.len() * result.rows.len();
    let total_nulls: usize = all_profiles.iter().map(|c| c.nulls).sum();
    let overall_filled = if total_cells > 0 {
        ((total_cells - total_nulls) as f32 / total_cells as f32) * 100.0
    } else {
        100.0
    };

    // Compact Profiler Toolbar (Search columns + Summary + Grid/Cards Switcher)
    ui.horizontal_wrapped(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.filter)
                .hint_text("Filter columns...")
                .desired_width(210.0),
        );
        pill_badge(
            ui,
            &format!("{} columns · {} rows", result.columns.len(), result.rows.len()),
            p.subtle_bg,
            p.text_primary,
        );
        pill_badge(
            ui,
            &format!("{:.1}% non-null", overall_filled),
            if total_nulls == 0 {
                p.success_soft
            } else {
                p.warning_soft
            },
            if total_nulls == 0 {
                p.success
            } else {
                p.warning
            },
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let cards_btn = egui::Button::new(
                RichText::new("Cards")
                    .size(11.5)
                    .color(if state.card_mode {
                        Color32::WHITE
                    } else {
                        p.text_primary
                    }),
            )
            .fill(if state.card_mode {
                p.accent_solid
            } else {
                p.btn_bg
            })
            .stroke(Stroke::new(1.0_f32, p.btn_border))
            .corner_radius(CornerRadius::same(5));
            if ui.add(cards_btn).clicked() {
                state.card_mode = true;
            }

            let grid_btn = egui::Button::new(
                RichText::new("Grid")
                    .size(11.5)
                    .color(if !state.card_mode {
                        Color32::WHITE
                    } else {
                        p.text_primary
                    }),
            )
            .fill(if !state.card_mode {
                p.accent_solid
            } else {
                p.btn_bg
            })
            .stroke(Stroke::new(1.0_f32, p.btn_border))
            .corner_radius(CornerRadius::same(5));
            if ui.add(grid_btn).clicked() {
                state.card_mode = false;
            }
        });
    });
    ui.add_space(6.0);

    let q = state.filter.trim().to_lowercase();
    let mut visible: Vec<&ColumnProfileStats> = all_profiles
        .iter()
        .filter(|c| q.is_empty() || c.name.to_lowercase().contains(&q))
        .collect();

    visible.sort_by(|a, b| {
        let ord = match state.sort_col {
            1 => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            2 => a.kind_label.cmp(b.kind_label),
            3 => a
                .completeness
                .partial_cmp(&b.completeness)
                .unwrap_or(std::cmp::Ordering::Equal),
            4 => a.nulls.cmp(&b.nulls),
            5 => a.distinct.cmp(&b.distinct),
            _ => a.col_idx.cmp(&b.col_idx),
        };
        if state.sort_asc { ord } else { ord.reverse() }
    });

    let avail = ui.available_size();
    let total_w = avail.x.max(280.0);
    let total_h = avail.y.max(160.0);

    if state.card_mode {
        // Optional Compact Cards View (fills full width & height with vertical scrolling)
        card_frame(p).inner_margin(Margin::same(8)).show(ui, |ui| {
            ui.set_min_size(Vec2::new(
                (total_w - 20.0).max(220.0),
                (total_h - 20.0).max(130.0),
            ));
            ScrollArea::vertical()
                .id_salt("profiler_cards_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let cols_per_row = if total_w > 1100.0 {
                        4
                    } else if total_w > 760.0 {
                        3
                    } else {
                        2
                    };
                    for chunk_start in (0..visible.len()).step_by(cols_per_row) {
                        ui.columns(cols_per_row, |cols| {
                            for (offset, col_ui) in cols.iter_mut().enumerate().take(cols_per_row) {
                                let Some(prof) = visible.get(chunk_start + offset) else {
                                    continue;
                                };
                                card_frame(p).show(col_ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(&prof.name)
                                                .strong()
                                                .size(13.0)
                                                .color(p.text_primary),
                                        );
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "{:.0}%",
                                                        prof.completeness
                                                    ))
                                                    .size(11.0)
                                                    .color(if prof.nulls == 0 {
                                                        p.success
                                                    } else {
                                                        p.warning
                                                    }),
                                                );
                                            },
                                        );
                                    });
                                    let bar_w = ui.available_width().max(40.0);
                                    let (bar_rect, _) = ui
                                        .allocate_exact_size(Vec2::new(bar_w, 5.0), Sense::hover());
                                    ui.painter().rect_filled(
                                        bar_rect,
                                        CornerRadius::same(2),
                                        p.subtle_bg,
                                    );
                                    ui.painter().rect_filled(
                                        Rect::from_min_size(
                                            bar_rect.min,
                                            Vec2::new(bar_w * (prof.completeness / 100.0), 5.0),
                                        ),
                                        CornerRadius::same(2),
                                        if prof.nulls == 0 { p.success } else { p.accent },
                                    );
                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new(format!(
                                            "Distinct: {}  |  Nulls: {}  |  {}",
                                            prof.distinct, prof.nulls, prof.kind_label
                                        ))
                                        .size(11.0)
                                        .color(p.text_secondary),
                                    );
                                    if prof.is_numeric {
                                        ui.label(
                                            RichText::new(format!(
                                                "Min: {} | Avg: {} | Max: {}",
                                                prof.min_str, prof.avg_str, prof.max_str
                                            ))
                                            .monospace()
                                            .size(10.5)
                                            .color(p.accent),
                                        );
                                    }
                                    for (val_str, cnt) in prof.top_vals.iter().take(4) {
                                        let short: String = if val_str.chars().count() > 24 {
                                            format!(
                                                "{}..",
                                                val_str.chars().take(22).collect::<String>()
                                            )
                                        } else {
                                            val_str.clone()
                                        };
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(short)
                                                    .size(10.5)
                                                    .color(p.text_secondary),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    ui.label(
                                                        RichText::new(format!("{}", cnt))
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
                        ui.add_space(6.0);
                    }
                });
        });
    } else {
        // Default Scalable Grid + Right Top-Values Distribution Panel (handles 100+ columns cleanly!)
        let show_detail = total_w >= 680.0;
        let detail_w = if show_detail {
            (total_w * 0.27).clamp(240.0, 320.0)
        } else {
            0.0
        };
        let grid_card_w = if show_detail {
            (total_w - detail_w - 8.0).max(340.0)
        } else {
            total_w
        };

        ui.horizontal_top(|ui| {
            // Left: Full-Height Sortable Profiling Grid (vertical layout inside card so TableBuilder headers & rows align cleanly!)
            card_frame(p).inner_margin(Margin::same(6)).show(ui, |ui| {
                let inner_w = (grid_card_w - 16.0).max(240.0);
                let inner_h = (total_h - 16.0).max(120.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(inner_w, inner_h),
                    Layout::top_down(Align::LEFT),
                    |ui| {
                        let table_h = (inner_h - 4.0).max(80.0);
                        let compact = inner_w < 780.0;
                        let mut builder = TableBuilder::new(ui)
                            .id_salt("profiler_summary_table")
                            .striped(true)
                            .resizable(true)
                            .vscroll(true)
                            .auto_shrink([false, false])
                            .cell_layout(Layout::left_to_right(Align::Center))
                            .min_scrolled_height(table_h)
                            .max_scroll_height(table_h)
                            .column(Column::exact(30.0).clip(true)) // #
                            .column(Column::initial(155.0).at_least(90.0).clip(true)) // Column
                            .column(Column::initial(72.0).at_least(58.0).clip(true)) // Type
                            .column(Column::initial(114.0).at_least(96.0).clip(true)) // Completeness
                            .column(Column::initial(50.0).at_least(42.0).clip(true)) // Nulls
                            .column(Column::initial(88.0).at_least(68.0).clip(true)); // Distinct
                        if !compact {
                            builder = builder
                                .column(Column::initial(68.0).at_least(52.0).clip(true)) // Min
                                .column(Column::initial(62.0).at_least(48.0).clip(true)) // Avg
                                .column(Column::initial(68.0).at_least(52.0).clip(true)); // Max
                        }
                        builder = builder.column(Column::remainder().at_least(110.0).clip(true)); // Top Value

                        builder
                            .header(26.0, |mut h| {
                                let headers: &[(usize, &str)] = if compact {
                                    &[
                                        (0, "#"),
                                        (1, "Field / Column"),
                                        (2, "Type"),
                                        (3, "Completeness"),
                                        (4, "Nulls"),
                                        (5, "Distinct"),
                                        (9, "Top Value"),
                                    ]
                                } else {
                                    &[
                                        (0, "#"),
                                        (1, "Field / Column"),
                                        (2, "Type"),
                                        (3, "Completeness"),
                                        (4, "Nulls"),
                                        (5, "Distinct"),
                                        (6, "Min"),
                                        (7, "Avg"),
                                        (8, "Max"),
                                        (9, "Top Value"),
                                    ]
                                };
                                for &(idx, title) in headers {
                                    h.col(|ui| {
                                        let arrow = if state.sort_col == idx && idx <= 5 {
                                            if state.sort_asc { " ^" } else { " v" }
                                        } else {
                                            ""
                                        };
                                        let lbl = egui::Label::new(
                                            RichText::new(format!("{}{}", title, arrow))
                                                .strong()
                                                .size(11.5)
                                                .color(p.text_secondary),
                                        )
                                        .truncate()
                                        .sense(Sense::click());
                                        if ui.add(lbl).clicked() && idx <= 5 {
                                            if state.sort_col == idx {
                                                state.sort_asc = !state.sort_asc;
                                            } else {
                                                state.sort_col = idx;
                                                state.sort_asc = true;
                                            }
                                        }
                                    });
                                }
                            })
                            .body(|body| {
                                body.rows(27.0, visible.len(), |mut row| {
                                    let prof = visible[row.index()];
                                    let is_sel = state.selected_col == prof.col_idx;
                                    row.set_selected(is_sel);

                                    row.col(|ui| {
                                        ui.label(
                                            RichText::new(format!("{}", prof.col_idx + 1))
                                                .monospace()
                                                .size(11.0)
                                                .color(p.text_muted),
                                        );
                                    });
                                    row.col(|ui| {
                                        if ui
                                            .add(
                                                egui::Label::new(
                                                    RichText::new(&prof.name)
                                                        .strong()
                                                        .size(12.0)
                                                        .color(if is_sel {
                                                            p.accent
                                                        } else {
                                                            p.text_primary
                                                        }),
                                                )
                                                .truncate()
                                                .sense(Sense::click()),
                                            )
                                            .clicked()
                                        {
                                            state.selected_col = prof.col_idx;
                                        }
                                    });
                                    row.col(|ui| {
                                        let (bg, fg) = match prof.kind_label {
                                            "Numeric" | "ObjectId" => (p.accent_soft, p.accent),
                                            "Bool" | "Object" => (p.purple_soft, p.purple),
                                            "Array" => (p.warning_soft, p.warning),
                                            "Date" => (p.success_soft, p.success),
                                            "Empty" => (p.danger_soft, p.danger),
                                            _ => (p.subtle_bg, p.text_secondary),
                                        };
                                        pill_badge(ui, prof.kind_label, bg, fg);
                                    });
                                    row.col(|ui| {
                                        ui.horizontal(|ui| {
                                            let bar_w = 50.0;
                                            let (bar_rect, _) = ui.allocate_exact_size(
                                                Vec2::new(bar_w, 7.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().rect_filled(
                                                bar_rect,
                                                CornerRadius::same(3),
                                                p.subtle_bg,
                                            );
                                            ui.painter().rect_filled(
                                                Rect::from_min_size(
                                                    bar_rect.min,
                                                    Vec2::new(
                                                        bar_w * (prof.completeness / 100.0),
                                                        7.0,
                                                    ),
                                                ),
                                                CornerRadius::same(3),
                                                if prof.nulls == 0 {
                                                    p.success
                                                } else if prof.completeness >= 75.0 {
                                                    p.accent
                                                } else {
                                                    p.warning
                                                },
                                            );
                                            ui.label(
                                                RichText::new(format!("{:.0}%", prof.completeness))
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(if prof.nulls == 0 {
                                                        p.success
                                                    } else {
                                                        p.warning
                                                    }),
                                            );
                                        });
                                    });
                                    row.col(|ui| {
                                        ui.label(
                                            RichText::new(format!("{}", prof.nulls))
                                                .monospace()
                                                .size(11.5)
                                                .color(if prof.nulls == 0 {
                                                    p.text_muted
                                                } else {
                                                    p.warning
                                                }),
                                        );
                                    });
                                    row.col(|ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(format!("{}", prof.distinct))
                                                    .monospace()
                                                    .size(11.5)
                                                    .color(p.text_primary),
                                            );
                                            if prof.non_null > 1 && prof.distinct == prof.non_null {
                                                pill_badge(ui, "UNIQ", p.success_soft, p.success);
                                            }
                                        });
                                    });
                                    if !compact {
                                        row.col(|ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&prof.min_str)
                                                        .monospace()
                                                        .size(11.0)
                                                        .color(if prof.is_numeric {
                                                            p.accent
                                                        } else {
                                                            p.text_muted
                                                        }),
                                                )
                                                .truncate(),
                                            );
                                        });
                                        row.col(|ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&prof.avg_str)
                                                        .monospace()
                                                        .size(11.0)
                                                        .color(if prof.is_numeric {
                                                            p.accent
                                                        } else {
                                                            p.text_muted
                                                        }),
                                                )
                                                .truncate(),
                                            );
                                        });
                                        row.col(|ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&prof.max_str)
                                                        .monospace()
                                                        .size(11.0)
                                                        .color(if prof.is_numeric {
                                                            p.accent
                                                        } else {
                                                            p.text_muted
                                                        }),
                                                )
                                                .truncate(),
                                            );
                                        });
                                    }
                                    row.col(|ui| {
                                        if let Some((val, cnt)) = prof.top_vals.first() {
                                            let pct = (*cnt as f32 / prof.total_rows.max(1) as f32)
                                                * 100.0;
                                            let preview = single_line_preview(val, 44);
                                            let txt = format!("{} ({:.0}%)", preview, pct);
                                            if ui
                                                .add(
                                                    egui::Label::new(
                                                        RichText::new(txt)
                                                            .size(11.5)
                                                            .color(p.text_secondary),
                                                    )
                                                    .truncate()
                                                    .sense(Sense::click()),
                                                )
                                                .on_hover_text(val)
                                                .clicked()
                                            {
                                                state.selected_col = prof.col_idx;
                                            }
                                        } else {
                                            ui.label(RichText::new("—").color(p.text_muted));
                                        }
                                    });
                                });
                            });
                    },
                );
            });

            // Right: Selected Column Top-Value Frequency Distribution Inspector (explicit top-down layout!)
            if show_detail {
                if let Some(sel_prof) = all_profiles.get(state.selected_col) {
                    card_frame(p).inner_margin(Margin::same(10)).show(ui, |ui| {
                        let inner_w = (detail_w - 24.0).max(190.0);
                        let inner_h = (total_h - 24.0).max(120.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(inner_w, inner_h),
                            Layout::top_down(Align::LEFT),
                            |ui| {
                                ui.label(
                                    RichText::new("TOP VALUES DISTRIBUTION")
                                        .size(10.0)
                                        .strong()
                                        .color(p.text_muted),
                                );
                                ui.add_space(2.0);
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&sel_prof.name)
                                                .strong()
                                                .size(14.0)
                                                .color(p.text_primary),
                                        )
                                        .truncate(),
                                    );
                                    pill_badge(ui, sel_prof.kind_label, p.accent_soft, p.accent);
                                });
                                ui.label(
                                    RichText::new(format!(
                                        "Distinct: {} · Nulls: {} · {:.1}% filled",
                                        sel_prof.distinct, sel_prof.nulls, sel_prof.completeness
                                    ))
                                    .size(11.0)
                                    .color(p.text_secondary),
                                );
                                if sel_prof.is_numeric {
                                    ui.label(
                                        RichText::new(format!(
                                            "Min {} · Avg {} · Max {}",
                                            sel_prof.min_str, sel_prof.avg_str, sel_prof.max_str
                                        ))
                                        .monospace()
                                        .size(11.0)
                                        .color(p.accent),
                                    );
                                }
                                ui.separator();

                                let max_cnt = sel_prof
                                    .top_vals
                                    .first()
                                    .map(|(_, c)| *c)
                                    .unwrap_or(1)
                                    .max(1) as f32;

                                ScrollArea::vertical()
                                    .id_salt("profiler_dist_scroll")
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        if sel_prof.top_vals.is_empty() {
                                            ui.label(
                                                RichText::new("All values are NULL.")
                                                    .color(p.text_muted),
                                            );
                                        }
                                        for (val_str, cnt) in &sel_prof.top_vals {
                                            let share = (*cnt as f32
                                                / sel_prof.total_rows.max(1) as f32)
                                                * 100.0;
                                            let short_val = single_line_preview(val_str, 38);
                                            ui.horizontal(|ui| {
                                                if ui
                                                    .add(
                                                        egui::Label::new(
                                                            RichText::new(&short_val)
                                                                .size(11.5)
                                                                .color(p.text_primary),
                                                        )
                                                        .truncate()
                                                        .sense(Sense::click()),
                                                    )
                                                    .on_hover_text(format!(
                                                        "{}\n(Click to copy)",
                                                        val_str
                                                    ))
                                                    .clicked()
                                                {
                                                    ui.ctx().copy_text(val_str.clone());
                                                }
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        ui.label(
                                                            RichText::new(format!(
                                                                "{} ({:.0}%)",
                                                                cnt, share
                                                            ))
                                                            .monospace()
                                                            .size(10.5)
                                                            .color(p.text_muted),
                                                        );
                                                    },
                                                );
                                            });
                                            let bar_w = ui.available_width().max(40.0);
                                            let (rect, _) = ui.allocate_exact_size(
                                                Vec2::new(bar_w, 5.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().rect_filled(
                                                rect,
                                                CornerRadius::same(2),
                                                p.subtle_bg,
                                            );
                                            ui.painter().rect_filled(
                                                Rect::from_min_size(
                                                    rect.min,
                                                    Vec2::new(
                                                        bar_w
                                                            * (*cnt as f32 / max_cnt)
                                                                .clamp(0.04, 1.0),
                                                        5.0,
                                                    ),
                                                ),
                                                CornerRadius::same(2),
                                                p.accent_solid,
                                            );
                                            ui.add_space(5.0);
                                        }
                                    });
                            },
                        );
                    });
                }
            }
        });
    }

    ui.ctx().data_mut(|d| d.insert_temp(state_id, state));
}

fn single_line_preview(s: &str, max_chars: usize) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| if c == '\n' || c == '\r' || c == '\t' { ' ' } else { c })
        .take(max_chars + 1)
        .collect();
    if cleaned.chars().count() > max_chars {
        let mut out: String = cleaned.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    } else {
        cleaned
    }
}
