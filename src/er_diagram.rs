// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::models::SchemaGraph;
use crate::theme::StudioPalette;
use egui::{Align2, Color32, CornerRadius, FontId, Margin, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};
use std::collections::{HashMap, HashSet};

/// Persistent interactive state for the high-contrast Visual ER Diagram canvas.
pub struct ErDiagramState {
    pub node_positions: HashMap<String, Pos2>,
    pub pan: Vec2,
    pub zoom: f32,
    pub selected_table: Option<String>,
    pub dragging_table: Option<String>,
    pub show_column_types: bool,
    pub show_views: bool,
    pub filter_text: String,
}

impl Default for ErDiagramState {
    fn default() -> Self {
        Self {
            node_positions: HashMap::new(),
            pan: Vec2::new(36.0, 48.0),
            zoom: 1.0,
            selected_table: None,
            dragging_table: None,
            show_column_types: true,
            show_views: true,
            filter_text: String::new(),
        }
    }
}

pub enum ErDiagramAction {
    None,
    OpenTableQuery { schema: String, table: String },
}

const HEADER_PALETTE: [Color32; 6] = [
    Color32::from_rgb(3, 105, 161),   // Deep Ocean Blue
    Color32::from_rgb(13, 148, 136),  // Rich Teal
    Color32::from_rgb(124, 58, 237),  // Crisp Violet
    Color32::from_rgb(79, 70, 229),   // Indigo
    Color32::from_rgb(180, 83, 9),    // Warm Amber
    Color32::from_rgb(5, 150, 105),   // Emerald
];

const EDGE_PALETTE: [Color32; 4] = [
    Color32::from_rgb(56, 189, 248),  // Bright Sky
    Color32::from_rgb(52, 211, 153),  // Bright Emerald
    Color32::from_rgb(167, 139, 250), // Bright Violet
    Color32::from_rgb(251, 191, 36),  // Bright Amber
];

impl ErDiagramState {
    pub fn auto_layout(&mut self, schema: &SchemaGraph) {
        self.node_positions.clear();
        let mut tables: Vec<_> = schema
            .tables
            .iter()
            .filter(|t| self.show_views || !t.is_view)
            .collect();

        let mut in_degree: HashMap<String, usize> = HashMap::new();
        for fk in &schema.foreign_keys {
            *in_degree.entry(fk.to_table.to_lowercase()).or_insert(0) += 1;
        }
        tables.sort_by(|a, b| {
            let da = in_degree.get(&a.name.to_lowercase()).copied().unwrap_or(0);
            let db = in_degree.get(&b.name.to_lowercase()).copied().unwrap_or(0);
            db.cmp(&da).then_with(|| a.name.cmp(&b.name))
        });

        let cols_per_row = (tables.len() as f32).sqrt().ceil().max(2.0) as usize;
        let x_step = 300.0;
        let y_step = 265.0;

        for (i, tbl) in tables.iter().enumerate() {
            let col = i % cols_per_row;
            let row = i / cols_per_row;
            let pos = Pos2::new(36.0 + col as f32 * x_step, 54.0 + row as f32 * y_step);
            self.node_positions.insert(tbl.qualified_key(), pos);
        }

        self.pan = Vec2::new(24.0, 20.0);
        self.zoom = 1.0;
    }

    pub fn focus_table(&mut self, key: &str, viewport_size: Vec2) {
        self.selected_table = Some(key.to_string());
        if let Some(&world_pos) = self.node_positions.get(key) {
            self.pan = Vec2::new(
                viewport_size.x * 0.5 - (world_pos.x + 120.0) * self.zoom,
                viewport_size.y * 0.45 - (world_pos.y + 80.0) * self.zoom,
            );
        }
    }

    pub fn render(
        &mut self,
        ui: &mut Ui,
        schema: &SchemaGraph,
        conn_label: &str,
        p: &StudioPalette,
    ) -> ErDiagramAction {
        let mut action = ErDiagramAction::None;

        let missing = schema
            .tables
            .iter()
            .any(|t| !self.node_positions.contains_key(&t.qualified_key()));
        if missing && !schema.tables.is_empty() {
            self.auto_layout(schema);
        }

        // Compact non-clipping top bar (search + counts)
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(format!(
                    "ER Diagram: {}  |  {} tables  |  {} FKs  |  {} indexes",
                    conn_label,
                    schema.tables.len(),
                    schema.foreign_keys.len(),
                    schema.indexes.len()
                ))
                .strong()
                .size(13.0)
                .color(p.text_primary),
            );
            ui.separator();
            ui.add(
                egui::TextEdit::singleline(&mut self.filter_text)
                    .hint_text("Highlight table...")
                    .desired_width(150.0),
            );
            ui.checkbox(&mut self.show_column_types, "Types");
            ui.checkbox(&mut self.show_views, "Views");
        });

        ui.add_space(6.0);

        // Full-bleed crisp bordered canvas
        let avail = ui.available_size().max(Vec2::new(320.0, 320.0));
        let (canvas_rect, canvas_resp) = ui.allocate_exact_size(avail, Sense::click_and_drag());
        let painter = ui.painter_at(canvas_rect);

        painter.rect_filled(canvas_rect, CornerRadius::same(10), p.canvas_bg);
        painter.rect_stroke(
            canvas_rect,
            CornerRadius::same(10),
            Stroke::new(1.5_f32, p.card_border_strong),
            egui::StrokeKind::Inside,
        );

        // Crisp subtle engineering dot grid
        let grid_step = (24.0 * self.zoom).max(12.0);
        let offset_x = self.pan.x.rem_euclid(grid_step);
        let offset_y = self.pan.y.rem_euclid(grid_step);
        let dot_color = p.card_border.gamma_multiply(0.65);
        let mut gx = canvas_rect.left() + offset_x;
        while gx < canvas_rect.right() {
            let mut gy = canvas_rect.top() + offset_y;
            while gy < canvas_rect.bottom() {
                painter.circle_filled(Pos2::new(gx, gy), 1.1, dot_color);
                gy += grid_step;
            }
            gx += grid_step;
        }

        if schema.tables.is_empty() {
            painter.text(
                canvas_rect.center(),
                Align2::CENTER_CENTER,
                "Connect to any database in the left panel to visualize its Entity-Relationship Diagram.",
                FontId::proportional(14.0),
                p.text_muted,
            );
            return action;
        }

        // Smooth scroll zoom centered on cursor
        if canvas_resp.hovered() {
            let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll_y.abs() > 0.1 {
                let old_zoom = self.zoom;
                let factor = if scroll_y > 0.0 { 1.08 } else { 0.92 };
                self.zoom = (self.zoom * factor).clamp(0.45, 2.0);
                if let Some(pointer) = ui.input(|i| i.pointer.hover_pos()) {
                    let rel = pointer - canvas_rect.min - self.pan;
                    self.pan += rel * (1.0 - self.zoom / old_zoom);
                }
            }
        }

        let to_screen = |world: Pos2, pan: Vec2, zoom: f32| -> Pos2 {
            Pos2::new(
                canvas_rect.left() + pan.x + world.x * zoom,
                canvas_rect.top() + pan.y + world.y * zoom,
            )
        };

        let visible_tables: Vec<_> = schema
            .tables
            .iter()
            .filter(|t| self.show_views || !t.is_view)
            .collect();

        let card_w_world = 242.0_f32;
        let header_h_world = 32.0_f32;
        let row_h_world = 22.0_f32;

        let mut table_rects: HashMap<String, Rect> = HashMap::new();
        let mut col_anchors: HashMap<(String, String), (Pos2, Pos2)> = HashMap::new();

        for tbl in &visible_tables {
            let key = tbl.qualified_key();
            let world_pos = self
                .node_positions
                .get(&key)
                .copied()
                .unwrap_or(Pos2::new(36.0, 54.0));
            let card_h_world =
                header_h_world + (tbl.columns.len().max(1) as f32 * row_h_world) + 8.0;
            let min = to_screen(world_pos, self.pan, self.zoom);
            let rect = Rect::from_min_size(
                min,
                Vec2::new(card_w_world * self.zoom, card_h_world * self.zoom),
            );
            table_rects.insert(key.clone(), rect);

            for (idx, col) in tbl.columns.iter().enumerate() {
                let y = min.y + (header_h_world + (idx as f32 + 0.5) * row_h_world) * self.zoom;
                col_anchors.insert(
                    (tbl.name.to_lowercase(), col.name.to_lowercase()),
                    (Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)),
                );
            }
        }

        // Reserve bottom-center floating dock zone so dragging over dock doesn't pan canvas
        let dock_rect = Rect::from_center_size(
            Pos2::new(canvas_rect.center().x, canvas_rect.bottom() - 28.0),
            Vec2::new(430.0_f32.min(canvas_rect.width() - 24.0), 38.0),
        );

        let pointer_pos = ui.input(|i| i.pointer.interact_pos());
        let primary_pressed = ui.input(|i| i.pointer.primary_pressed());
        let primary_down = ui.input(|i| i.pointer.primary_down());
        let drag_delta = ui.input(|i| i.pointer.delta());

        if primary_pressed {
            if let Some(pos) = pointer_pos {
                if canvas_rect.contains(pos) && !dock_rect.contains(pos) {
                    let mut hit_table = None;
                    for tbl in visible_tables.iter().rev() {
                        let key = tbl.qualified_key();
                        if let Some(r) = table_rects.get(&key) {
                            if r.contains(pos) {
                                hit_table = Some(key);
                                break;
                            }
                        }
                    }
                    self.dragging_table = hit_table.clone();
                    self.selected_table = hit_table;
                }
            }
        }

        if primary_down && drag_delta != Vec2::ZERO {
            if let Some(drag_key) = &self.dragging_table {
                if let Some(pos) = self.node_positions.get_mut(drag_key) {
                    *pos += drag_delta / self.zoom;
                }
            } else if canvas_resp.dragged() {
                self.pan += drag_delta;
            }
        } else if !primary_down {
            self.dragging_table = None;
        }

        // Compute related tables when a table is selected
        let mut related_tables: HashSet<String> = HashSet::new();
        if let Some(sel) = &self.selected_table {
            if let Some(sel_tbl) = schema.tables.iter().find(|t| &t.qualified_key() == sel) {
                let sel_low = sel_tbl.name.to_lowercase();
                related_tables.insert(sel_low.clone());
                for fk in &schema.foreign_keys {
                    if fk.from_table.eq_ignore_ascii_case(&sel_low) {
                        related_tables.insert(fk.to_table.to_lowercase());
                    } else if fk.to_table.eq_ignore_ascii_case(&sel_low) {
                        related_tables.insert(fk.from_table.to_lowercase());
                    }
                }
            }
        }

        // 1. High-Contrast Curved Bezier FK Connectors + `N : 1` pill labels
        for (edge_idx, fk) in schema.foreign_keys.iter().enumerate() {
            let from_key = (fk.from_table.to_lowercase(), fk.from_column.to_lowercase());
            let to_key = (fk.to_table.to_lowercase(), fk.to_column.to_lowercase());
            let (Some(&(from_l, from_r)), Some(&(to_l, to_r))) =
                (col_anchors.get(&from_key), col_anchors.get(&to_key))
            else {
                continue;
            };

            let (p0, p3, dir0, dir3) = if from_r.x + 20.0 < to_l.x {
                (from_r, to_l, 1.0_f32, -1.0_f32)
            } else if to_r.x + 20.0 < from_l.x {
                (from_l, to_r, -1.0_f32, 1.0_f32)
            } else {
                (from_r, to_r, 1.0_f32, 1.0_f32)
            };

            let ctrl_dist = ((p3.x - p0.x).abs() * 0.45).clamp(48.0 * self.zoom, 160.0 * self.zoom);
            let p1 = Pos2::new(p0.x + dir0 * ctrl_dist, p0.y);
            let p2 = Pos2::new(p3.x + dir3 * ctrl_dist, p3.y);

            let is_highlighted = self.selected_table.as_ref().is_none_or(|_| {
                related_tables.contains(&fk.from_table.to_lowercase())
                    && related_tables.contains(&fk.to_table.to_lowercase())
            });

            let base_edge_color = EDGE_PALETTE[edge_idx % EDGE_PALETTE.len()];
            let edge_color = if is_highlighted {
                base_edge_color
            } else {
                base_edge_color.gamma_multiply(0.32)
            };
            let stroke_w = if is_highlighted { 2.4_f32 } else { 1.4_f32 };

            let bezier = egui::epaint::CubicBezierShape::from_points_stroke(
                [p0, p1, p2, p3],
                false,
                Color32::TRANSPARENT,
                Stroke::new(stroke_w, edge_color),
            );
            painter.add(Shape::CubicBezier(bezier));

            // Source (FK / N) filled dot + Target (PK / 1) gold-ring dot
            painter.circle_filled(p0, 4.2 * self.zoom.sqrt(), edge_color);
            painter.circle_filled(p3, 4.5 * self.zoom.sqrt(), p.canvas_bg);
            painter.circle_stroke(
                p3,
                4.5 * self.zoom.sqrt(),
                Stroke::new(2.0_f32, p.gold),
            );

            // Midpoint `N:1` pill badge on highlighted edges
            if is_highlighted && self.zoom >= 0.7 {
                let mid = Pos2::new(
                    0.125 * p0.x + 0.375 * p1.x + 0.375 * p2.x + 0.125 * p3.x,
                    0.125 * p0.y + 0.375 * p1.y + 0.375 * p2.y + 0.125 * p3.y,
                );
                let pill_r = Rect::from_center_size(mid, Vec2::new(34.0, 16.0));
                painter.rect(
                    pill_r,
                    CornerRadius::same(4),
                    p.chrome_bg,
                    Stroke::new(1.0_f32, edge_color),
                    egui::StrokeKind::Inside,
                );
                painter.text(
                    mid,
                    Align2::CENTER_CENTER,
                    "N : 1",
                    FontId::monospace(9.5),
                    Color32::WHITE,
                );
            }
        }

        // 2. Crisp Bordered High-Contrast Table Cards (Bold White Header on Solid Accent!)
        let filter_low = self.filter_text.trim().to_lowercase();
        for (tbl_idx, tbl) in visible_tables.iter().enumerate() {
            let key = tbl.qualified_key();
            let Some(&rect) = table_rects.get(&key) else {
                continue;
            };
            if !rect.intersects(canvas_rect) {
                continue;
            }

            let is_selected = self.selected_table.as_deref() == Some(key.as_str());
            let matches_filter =
                !filter_low.is_empty() && tbl.name.to_lowercase().contains(&filter_low);
            let dimmed = !related_tables.is_empty()
                && !related_tables.contains(&tbl.name.to_lowercase())
                && !matches_filter;

            let border_color = if is_selected || matches_filter {
                p.accent
            } else {
                p.card_border_strong
            };
            let card_fill = if dimmed {
                p.card_bg.gamma_multiply(0.75)
            } else {
                p.card_bg
            };

            painter.rect(
                rect,
                CornerRadius::same(9),
                card_fill,
                Stroke::new(if is_selected { 2.2_f32 } else { 1.5_f32 }, border_color),
                egui::StrokeKind::Inside,
            );

            // Solid high-contrast colored header with PURE WHITE bold title!
            let header_rect =
                Rect::from_min_size(rect.min, Vec2::new(rect.width(), header_h_world * self.zoom));
            let solid_hdr = if tbl.is_view {
                Color32::from_rgb(109, 40, 217)
            } else {
                HEADER_PALETTE[tbl_idx % HEADER_PALETTE.len()]
            };
            let hdr_fill = if dimmed {
                solid_hdr.gamma_multiply(0.55)
            } else {
                solid_hdr
            };
            painter.rect_filled(
                header_rect,
                CornerRadius {
                    nw: 8,
                    ne: 8,
                    sw: 0,
                    se: 0,
                },
                hdr_fill,
            );

            let title_font = FontId::proportional((13.0 * self.zoom).clamp(9.5, 18.0));
            painter.text(
                Pos2::new(header_rect.left() + 10.0 * self.zoom, header_rect.center().y),
                Align2::LEFT_CENTER,
                &tbl.name,
                title_font,
                Color32::WHITE,
            );

            if let Some(rc) = tbl.row_count_estimate {
                let badge_txt = format!("{} rows", rc);
                painter.text(
                    Pos2::new(header_rect.right() - 8.0 * self.zoom, header_rect.center().y),
                    Align2::RIGHT_CENTER,
                    badge_txt,
                    FontId::proportional((10.5 * self.zoom).clamp(8.0, 13.0)),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 220),
                );
            }

            // Columns with crisp horizontal row dividers
            let col_font = FontId::proportional((11.5 * self.zoom).clamp(8.5, 15.0));
            let type_font = FontId::monospace((10.0 * self.zoom).clamp(7.5, 13.0));
            for (idx, col) in tbl.columns.iter().enumerate() {
                let row_top = rect.top() + (header_h_world + idx as f32 * row_h_world) * self.zoom;
                let y = row_top + (0.5 * row_h_world) * self.zoom;

                if idx > 0 {
                    painter.line_segment(
                        [
                            Pos2::new(rect.left() + 1.0, row_top),
                            Pos2::new(rect.right() - 1.0, row_top),
                        ],
                        Stroke::new(1.0_f32, p.grid_line),
                    );
                }

                let mut x = rect.left() + 10.0 * self.zoom;
                if col.is_primary_key {
                    painter.text(
                        Pos2::new(x, y),
                        Align2::LEFT_CENTER,
                        "PK",
                        FontId::monospace((9.5 * self.zoom).clamp(7.0, 12.0)),
                        p.gold,
                    );
                    x += 22.0 * self.zoom;
                } else if col.is_foreign_key {
                    painter.text(
                        Pos2::new(x, y),
                        Align2::LEFT_CENTER,
                        "FK",
                        FontId::monospace((9.5 * self.zoom).clamp(7.0, 12.0)),
                        p.accent,
                    );
                    x += 22.0 * self.zoom;
                }

                painter.text(
                    Pos2::new(x, y),
                    Align2::LEFT_CENTER,
                    &col.name,
                    col_font.clone(),
                    if dimmed {
                        p.text_muted
                    } else {
                        p.text_primary
                    },
                );

                if self.show_column_types {
                    let short_type = col.data_type.split('(').next().unwrap_or(&col.data_type);
                    painter.text(
                        Pos2::new(rect.right() - 8.0 * self.zoom, y),
                        Align2::RIGHT_CENTER,
                        short_type,
                        type_font.clone(),
                        p.text_muted,
                    );
                }
            }
        }

        // 3. Floating Bottom-Center Canvas Control Dock (NEVER Clips!)
        let dock_ui_builder = egui::UiBuilder::new().max_rect(dock_rect);
        ui.scope_builder(dock_ui_builder, |ui| {
            egui::Frame::NONE
                .fill(p.chrome_bg)
                .stroke(Stroke::new(1.5_f32, p.card_border_strong))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if ui.small_button("Auto Layout").clicked() {
                            self.auto_layout(schema);
                        }
                        if ui.small_button("Reset").clicked() {
                            self.pan = Vec2::new(24.0, 20.0);
                            self.zoom = 1.0;
                            self.selected_table = None;
                        }
                        if ui.small_button("-").clicked() {
                            self.zoom = (self.zoom - 0.12).clamp(0.45, 2.0);
                        }
                        ui.label(
                            egui::RichText::new(format!("{:.0}%", self.zoom * 100.0))
                                .monospace()
                                .size(11.5)
                                .color(p.text_primary),
                        );
                        if ui.small_button("+").clicked() {
                            self.zoom = (self.zoom + 0.12).clamp(0.45, 2.0);
                        }

                        if let Some(sel_key) = &self.selected_table {
                            if let Some(tbl) =
                                schema.tables.iter().find(|t| &t.qualified_key() == sel_key)
                            {
                                ui.separator();
                                if crate::theme::accent_button(
                                    ui,
                                    p,
                                    &format!("Open {}", tbl.name),
                                )
                                .clicked()
                                {
                                    action = ErDiagramAction::OpenTableQuery {
                                        schema: tbl.schema.clone(),
                                        table: tbl.name.clone(),
                                    };
                                }
                            }
                        }
                    });
                });
        });

        action
    }
}
