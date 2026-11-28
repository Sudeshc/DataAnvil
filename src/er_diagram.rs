// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::models::SchemaGraph;
use crate::theme::StudioPalette;
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};
use std::collections::{HashMap, HashSet};

/// Persistent interactive state for the visual ER Diagram canvas.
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
            pan: Vec2::new(40.0, 40.0),
            zoom: 1.0,
            selected_table: None,
            dragging_table: None,
            show_column_types: true,
            show_views: true,
            filter_text: String::new(),
        }
    }
}

/// Actions emitted by clicking table controls inside the ER Diagram.
pub enum ErDiagramAction {
    None,
    OpenTableQuery { schema: String, table: String },
}

impl ErDiagramState {
    /// Arranges all tables into a clean relationship-aware layered grid layout.
    pub fn auto_layout(&mut self, schema: &SchemaGraph) {
        self.node_positions.clear();
        let mut tables: Vec<_> = schema
            .tables
            .iter()
            .filter(|t| self.show_views || !t.is_view)
            .collect();

        // Sort parent/referenced tables first so FK arrows flow smoothly left-to-right / top-to-bottom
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
        let y_step = 260.0;

        for (i, tbl) in tables.iter().enumerate() {
            let col = i % cols_per_row;
            let row = i / cols_per_row;
            let pos = Pos2::new(40.0 + col as f32 * x_step, 40.0 + row as f32 * y_step);
            self.node_positions.insert(tbl.qualified_key(), pos);
        }

        self.pan = Vec2::new(24.0, 24.0);
        self.zoom = 1.0;
    }

    pub fn focus_table(&mut self, key: &str, viewport_size: Vec2) {
        self.selected_table = Some(key.to_string());
        if let Some(&world_pos) = self.node_positions.get(key) {
            self.pan = Vec2::new(
                viewport_size.x * 0.5 - (world_pos.x + 115.0) * self.zoom,
                viewport_size.y * 0.45 - (world_pos.y + 80.0) * self.zoom,
            );
        }
    }

    pub fn render(
        &mut self,
        ui: &mut Ui,
        schema: &SchemaGraph,
        p: &StudioPalette,
    ) -> ErDiagramAction {
        let mut action = ErDiagramAction::None;

        // Ensure all current tables have coordinates
        let missing = schema
            .tables
            .iter()
            .any(|t| !self.node_positions.contains_key(&t.qualified_key()));
        if missing && !schema.tables.is_empty() {
            self.auto_layout(schema);
        }

        // Toolbar strip
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(format!(
                    "Visual ER Diagram  |  {} tables  |  {} foreign keys",
                    schema.tables.len(),
                    schema.foreign_keys.len()
                ))
                .strong()
                .color(p.text_primary),
            );
            ui.separator();
            if ui.small_button("Auto Layout").clicked() {
                self.auto_layout(schema);
            }
            if ui.small_button("Reset View").clicked() {
                self.pan = Vec2::new(24.0, 24.0);
                self.zoom = 1.0;
            }
            if ui.small_button("-").clicked() {
                self.zoom = (self.zoom - 0.12).clamp(0.4, 2.0);
            }
            ui.label(
                egui::RichText::new(format!("{:.0}%", self.zoom * 100.0))
                    .monospace()
                    .size(11.5)
                    .color(p.text_secondary),
            );
            if ui.small_button("+").clicked() {
                self.zoom = (self.zoom + 0.12).clamp(0.4, 2.0);
            }
            ui.separator();
            ui.checkbox(&mut self.show_column_types, "Types");
            ui.checkbox(&mut self.show_views, "Views");
            ui.add(
                egui::TextEdit::singleline(&mut self.filter_text)
                    .hint_text("Highlight table...")
                    .desired_width(140.0),
            );

            if let Some(sel_key) = &self.selected_table {
                if let Some(tbl) = schema.tables.iter().find(|t| &t.qualified_key() == sel_key) {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button(format!("Query {}", tbl.name)).clicked() {
                            action = ErDiagramAction::OpenTableQuery {
                                schema: tbl.schema.clone(),
                                table: tbl.name.clone(),
                            };
                        }
                    });
                }
            }
        });

        ui.add_space(6.0);

        // Interactive canvas area
        let avail = ui.available_size().max(Vec2::new(300.0, 300.0));
        let (canvas_rect, canvas_resp) = ui.allocate_exact_size(avail, Sense::click_and_drag());
        let painter = ui.painter_at(canvas_rect);

        // Background + subtle engineering dot grid
        painter.rect_filled(canvas_rect, CornerRadius::same(8), p.editor_bg);
        painter.rect_stroke(
            canvas_rect,
            CornerRadius::same(8),
            Stroke::new(1.0_f32, p.card_border),
            egui::StrokeKind::Inside,
        );

        let grid_step = (26.0 * self.zoom).max(12.0);
        let offset_x = self.pan.x.rem_euclid(grid_step);
        let offset_y = self.pan.y.rem_euclid(grid_step);
        let dot_color = p.card_border.gamma_multiply(0.55);
        let mut gx = canvas_rect.left() + offset_x;
        while gx < canvas_rect.right() {
            let mut gy = canvas_rect.top() + offset_y;
            while gy < canvas_rect.bottom() {
                painter.circle_filled(Pos2::new(gx, gy), 1.0, dot_color);
                gy += grid_step;
            }
            gx += grid_step;
        }

        if schema.tables.is_empty() {
            painter.text(
                canvas_rect.center(),
                Align2::CENTER_CENTER,
                "Connect to a database (or open the Sample E-Commerce SQLite DB) to visualize its ER Diagram.",
                FontId::proportional(14.0),
                p.text_muted,
            );
            return action;
        }

        // Handle scroll zoom centered on cursor
        if canvas_resp.hovered() {
            let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll_y.abs() > 0.1 {
                let old_zoom = self.zoom;
                let factor = if scroll_y > 0.0 { 1.08 } else { 0.92 };
                self.zoom = (self.zoom * factor).clamp(0.4, 2.0);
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

        let card_w_world = 236.0_f32;
        let header_h_world = 32.0_f32;
        let row_h_world = 21.0_f32;

        // Compute screen rects & column anchor points
        let mut table_rects: HashMap<String, Rect> = HashMap::new();
        let mut col_anchors: HashMap<(String, String), (Pos2, Pos2)> = HashMap::new();

        for tbl in &visible_tables {
            let key = tbl.qualified_key();
            let world_pos = self
                .node_positions
                .get(&key)
                .copied()
                .unwrap_or(Pos2::new(40.0, 40.0));
            let card_h_world =
                header_h_world + (tbl.columns.len().max(1) as f32 * row_h_world) + 10.0;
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

        // Interaction: drag table cards or pan background
        let pointer_pos = ui.input(|i| i.pointer.interact_pos());
        let primary_pressed = ui.input(|i| i.pointer.primary_pressed());
        let primary_down = ui.input(|i| i.pointer.primary_down());
        let drag_delta = ui.input(|i| i.pointer.delta());

        if primary_pressed {
            if let Some(pos) = pointer_pos {
                if canvas_rect.contains(pos) {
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
                    if hit_table.is_some() {
                        self.selected_table = hit_table;
                    }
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

        // Compute related tables for active highlight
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

        // 1. Draw Curved Cubic Bezier Foreign Key Relationships
        for fk in &schema.foreign_keys {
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

            let edge_color = if is_highlighted {
                p.accent
            } else {
                p.card_border.gamma_multiply(0.6)
            };
            let stroke_w = if is_highlighted { 2.0_f32 } else { 1.1_f32 };

            let bezier = egui::epaint::CubicBezierShape::from_points_stroke(
                [p0, p1, p2, p3],
                false,
                Color32::TRANSPARENT,
                Stroke::new(stroke_w, edge_color),
            );
            painter.add(Shape::CubicBezier(bezier));

            // Source (many / FK) dot + Target (one / PK) ring marker
            painter.circle_filled(p0, 3.8 * self.zoom.sqrt(), edge_color);
            painter.circle_stroke(
                p3,
                4.2 * self.zoom.sqrt(),
                Stroke::new(1.8_f32, p.gold),
            );
        }

        // 2. Draw Table Cards
        let filter_low = self.filter_text.trim().to_lowercase();
        for tbl in &visible_tables {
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
            } else if tbl.is_view {
                p.purple.gamma_multiply(0.6)
            } else {
                p.card_border
            };

            let card_fill = if dimmed {
                p.card_bg.gamma_multiply(0.65)
            } else {
                p.card_bg
            };

            painter.rect(
                rect,
                CornerRadius::same(7),
                card_fill,
                Stroke::new(if is_selected { 2.0_f32 } else { 1.0_f32 }, border_color),
                egui::StrokeKind::Inside,
            );

            // Header bar
            let header_rect =
                Rect::from_min_size(rect.min, Vec2::new(rect.width(), header_h_world * self.zoom));
            let header_fill = if tbl.is_view {
                p.purple_soft
            } else {
                p.accent_soft
            };
            painter.rect_filled(
                header_rect,
                CornerRadius {
                    nw: 7,
                    ne: 7,
                    sw: 0,
                    se: 0,
                },
                header_fill,
            );

            let title_font = FontId::proportional((12.5 * self.zoom).clamp(9.0, 18.0));
            let header_text_color = if tbl.is_view { p.purple } else { p.accent };
            painter.text(
                Pos2::new(header_rect.left() + 10.0 * self.zoom, header_rect.center().y),
                Align2::LEFT_CENTER,
                &tbl.name,
                title_font,
                header_text_color,
            );

            if let Some(rc) = tbl.row_count_estimate {
                painter.text(
                    Pos2::new(
                        header_rect.right() - 8.0 * self.zoom,
                        header_rect.center().y,
                    ),
                    Align2::RIGHT_CENTER,
                    format!("{} rows", rc),
                    FontId::proportional((10.0 * self.zoom).clamp(8.0, 13.0)),
                    p.text_muted,
                );
            }

            // Columns
            let col_font = FontId::proportional((11.5 * self.zoom).clamp(8.0, 15.0));
            let type_font = FontId::monospace((10.0 * self.zoom).clamp(7.5, 13.0));
            for (idx, col) in tbl.columns.iter().enumerate() {
                let y = rect.top()
                    + (header_h_world + (idx as f32 + 0.5) * row_h_world) * self.zoom;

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
                    let short_type = col
                        .data_type
                        .split('(')
                        .next()
                        .unwrap_or(&col.data_type);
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

        action
    }
}
