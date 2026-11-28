// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::models::QueryResult;
use crate::theme::{card_frame, StudioPalette};
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, Ui, Vec2};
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
        for kind in [
            ChartKind::VerticalBar,
            ChartKind::HorizontalBar,
            ChartKind::LineArea,
            ChartKind::DonutShare,
        ] {
            if ui.selectable_label(cfg.kind == kind, kind.label()).clicked() {
                cfg.kind = kind;
            }
        }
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

    if series.is_empty() {
        card_frame(p).show(ui, |ui| {
            ui.label(
                RichText::new(format!(
                    "Column '{}' does not contain numeric values. Pick a numeric Metric (Y) column above.",
                    result.columns[cfg.value_col]
                ))
                .color(p.warning),
            );
        });
        return;
    }

    let palette = [p.accent, p.teal, p.purple, p.success, p.warning, p.danger];

    card_frame(p).show(ui, |ui| {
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
    let desired = Vec2::new(ui.available_width().max(300.0), (ui.available_height() - 12.0).clamp(170.0, 320.0));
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
    ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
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
    let desired = Vec2::new(ui.available_width().max(300.0), (ui.available_height() - 12.0).clamp(170.0, 320.0));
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

/// Renders an instant Column Data Profiler across all columns in a `QueryResult`.
pub fn render_column_profiler(ui: &mut Ui, result: &QueryResult, p: &StudioPalette) {
    if result.columns.is_empty() || result.rows.is_empty() {
        ui.label(
            RichText::new("Run a query returning rows to profile column distributions and nulls.")
                .color(p.text_muted),
        );
        return;
    }

    let total_rows = result.rows.len();
    ScrollArea::vertical().show(ui, |ui| {
        let cols_per_row = if ui.available_width() > 900.0 { 3 } else { 2 };
        for chunk_start in (0..result.columns.len()).step_by(cols_per_row) {
            ui.columns(cols_per_row, |cols| {
                for (offset, col_ui) in cols.iter_mut().enumerate().take(cols_per_row) {
                    let col_idx = chunk_start + offset;
                    if col_idx >= result.columns.len() {
                        continue;
                    }
                    let col_name = &result.columns[col_idx];
                    let mut nulls = 0usize;
                    let mut freq: BTreeMap<String, usize> = BTreeMap::new();
                    let mut num_count = 0usize;
                    let mut num_min = f64::INFINITY;
                    let mut num_max = f64::NEG_INFINITY;
                    let mut num_sum = 0.0_f64;

                    for row in &result.rows {
                        match row.get(col_idx) {
                            None => nulls += 1,
                            Some(cell) if cell.is_null() => nulls += 1,
                            Some(cell) => {
                                *freq.entry(cell.display_text()).or_insert(0) += 1;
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
                    let completeness = (non_null as f32 / total_rows as f32) * 100.0;
                    let distinct = freq.len();
                    let mut top_vals: Vec<(String, usize)> = freq.into_iter().collect();
                    top_vals.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                    top_vals.truncate(4);

                    card_frame(p).show(col_ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(col_name)
                                    .strong()
                                    .size(13.5)
                                    .color(p.text_primary),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("{:.0}% filled", completeness))
                                        .size(11.0)
                                        .color(if nulls == 0 { p.success } else { p.warning }),
                                );
                            });
                        });

                        // Completeness bar
                        let bar_w = ui.available_width().max(40.0);
                        let (bar_rect, _) =
                            ui.allocate_exact_size(Vec2::new(bar_w, 5.0), Sense::hover());
                        ui.painter()
                            .rect_filled(bar_rect, CornerRadius::same(2), p.subtle_bg);
                        ui.painter().rect_filled(
                            Rect::from_min_size(
                                bar_rect.min,
                                Vec2::new(bar_w * (completeness / 100.0), 5.0),
                            ),
                            CornerRadius::same(2),
                            if nulls == 0 { p.success } else { p.accent },
                        );

                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!(
                                "Distinct: {}  |  Nulls: {}  |  Rows: {}",
                                distinct, nulls, total_rows
                            ))
                            .size(11.5)
                            .color(p.text_secondary),
                        );

                        if num_count > 0 && num_count * 2 >= non_null.max(1) {
                            let avg = num_sum / num_count as f64;
                            ui.label(
                                RichText::new(format!(
                                    "Min: {}  |  Avg: {}  |  Max: {}",
                                    format_compact_num(num_min),
                                    format_compact_num(avg),
                                    format_compact_num(num_max)
                                ))
                                .monospace()
                                .size(11.0)
                                .color(p.accent),
                            );
                        }

                        if !top_vals.is_empty() {
                            ui.add_space(4.0);
                            for (val_str, cnt) in &top_vals {
                                let short: String = if val_str.chars().count() > 24 {
                                    format!("{}..", val_str.chars().take(22).collect::<String>())
                                } else {
                                    val_str.clone()
                                };
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(short)
                                            .size(11.0)
                                            .color(p.text_secondary),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new(format!("{}", cnt))
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(p.text_muted),
                                            );
                                        },
                                    );
                                });
                            }
                        }
                    });
                }
            });
            ui.add_space(8.0);
        }
    });
}
