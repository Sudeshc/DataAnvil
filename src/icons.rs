// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::models::EngineKind;
use egui::{pos2, Color32, CornerRadius, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineIconKind {
    Postgres,
    MySql,
    MariaDb,
    MsSql,
    Sqlite,
}

impl From<EngineKind> for EngineIconKind {
    fn from(value: EngineKind) -> Self {
        match value {
            EngineKind::Postgres => Self::Postgres,
            EngineKind::MySql => Self::MySql,
            EngineKind::MsSql => Self::MsSql,
            EngineKind::Sqlite => Self::Sqlite,
        }
    }
}

fn pt(r: Rect, x: f32, y: f32) -> Pos2 {
    pos2(r.left() + r.width() * x, r.top() + r.height() * y)
}

/// Allocates and paints a crisp vector database engine icon (Postgres elephant,
/// MySQL dolphin, MariaDB seal, SQL Server drums, SQLite feather) with an optional
/// DBeaver-style green checkmark badge when connected.
pub fn ui_engine_icon(ui: &mut Ui, kind: EngineIconKind, size: f32, connected_badge: bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint_engine_icon(ui.painter(), rect, kind, connected_badge);
}

pub fn paint_engine_icon(
    painter: &egui::Painter,
    rect: Rect,
    kind: EngineIconKind,
    connected_badge: bool,
) {
    let radius = (rect.width() * 0.22).clamp(3.0, 9.0) as u8;
    let sw = (rect.width() * 0.065).clamp(1.0, 2.4);

    match kind {
        EngineIconKind::Postgres => {
            // PostgreSQL Royal Blue tile + Slonik Elephant silhouette
            let bg = Color32::from_rgb(51, 103, 145);
            painter.rect_filled(rect, CornerRadius::same(radius), bg);
            painter.rect_stroke(
                rect,
                CornerRadius::same(radius),
                Stroke::new(1.0_f32, Color32::from_rgb(96, 152, 198)),
                egui::StrokeKind::Inside,
            );

            // Floppy left ear
            let ear = vec![
                pt(rect, 0.22, 0.28),
                pt(rect, 0.44, 0.20),
                pt(rect, 0.42, 0.62),
                pt(rect, 0.20, 0.56),
            ];
            painter.add(Shape::convex_polygon(
                ear,
                Color32::from_rgb(220, 236, 250),
                Stroke::NONE,
            ));

            // Head dome
            painter.circle_filled(pt(rect, 0.56, 0.39), rect.width() * 0.23, Color32::WHITE);

            // Sweeping trunk curving down and right
            let trunk = vec![
                pt(rect, 0.64, 0.46),
                pt(rect, 0.72, 0.63),
                pt(rect, 0.66, 0.79),
                pt(rect, 0.78, 0.80),
            ];
            painter.add(Shape::line(
                trunk,
                Stroke::new((rect.width() * 0.13).clamp(1.8, 5.2), Color32::WHITE),
            ));

            // Ivory tusk
            painter.line_segment(
                [pt(rect, 0.56, 0.57), pt(rect, 0.44, 0.72)],
                Stroke::new(sw, Color32::from_rgb(200, 232, 255)),
            );

            // Eye dot
            painter.circle_filled(
                pt(rect, 0.62, 0.36),
                (rect.width() * 0.048).clamp(0.9, 2.2),
                bg,
            );
        }

        EngineIconKind::MySql => {
            // MySQL Deep Ocean Teal tile + Leaping Dolphin + Orange Accent Wave
            let bg = Color32::from_rgb(0, 108, 143);
            let orange = Color32::from_rgb(242, 145, 17);
            painter.rect_filled(rect, CornerRadius::same(radius), bg);
            painter.rect_stroke(
                rect,
                CornerRadius::same(radius),
                Stroke::new(1.0_f32, Color32::from_rgb(56, 165, 198)),
                egui::StrokeKind::Inside,
            );

            // Arched leaping dolphin body
            let body = vec![
                pt(rect, 0.18, 0.66),
                pt(rect, 0.30, 0.40),
                pt(rect, 0.52, 0.26),
                pt(rect, 0.74, 0.33),
                pt(rect, 0.84, 0.45),
            ];
            painter.add(Shape::line(
                body,
                Stroke::new((rect.width() * 0.14).clamp(1.8, 5.5), Color32::WHITE),
            ));

            // Dorsal fin
            let fin = vec![
                pt(rect, 0.46, 0.28),
                pt(rect, 0.57, 0.14),
                pt(rect, 0.60, 0.30),
            ];
            painter.add(Shape::convex_polygon(fin, Color32::WHITE, Stroke::NONE));

            // Tail fluke
            let tail = vec![
                pt(rect, 0.14, 0.60),
                pt(rect, 0.26, 0.73),
                pt(rect, 0.14, 0.76),
            ];
            painter.add(Shape::convex_polygon(tail, Color32::WHITE, Stroke::NONE));

            // Warm MySQL orange wave bar
            let wave = vec![
                pt(rect, 0.20, 0.81),
                pt(rect, 0.48, 0.73),
                pt(rect, 0.80, 0.81),
            ];
            painter.add(Shape::line(
                wave,
                Stroke::new((rect.width() * 0.095).clamp(1.4, 3.6), orange),
            ));
        }

        EngineIconKind::MariaDb => {
            // MariaDB Deep Navy tile + Stylized Seal silhouette
            let bg = Color32::from_rgb(28, 48, 92);
            let seal = Color32::from_rgb(232, 162, 122);
            painter.rect_filled(rect, CornerRadius::same(radius), bg);
            painter.rect_stroke(
                rect,
                CornerRadius::same(radius),
                Stroke::new(1.0_f32, Color32::from_rgb(100, 130, 190)),
                egui::StrokeKind::Inside,
            );

            // Arched seal torso + head
            let arc = vec![
                pt(rect, 0.18, 0.72),
                pt(rect, 0.36, 0.58),
                pt(rect, 0.58, 0.42),
                pt(rect, 0.72, 0.27),
                pt(rect, 0.82, 0.31),
            ];
            painter.add(Shape::line(
                arc,
                Stroke::new((rect.width() * 0.15).clamp(2.0, 5.8), seal),
            ));
            // Flipper
            let flip = vec![
                pt(rect, 0.44, 0.56),
                pt(rect, 0.62, 0.74),
                pt(rect, 0.42, 0.72),
            ];
            painter.add(Shape::convex_polygon(flip, Color32::WHITE, Stroke::NONE));
        }

        EngineIconKind::MsSql => {
            // Microsoft SQL Server Crimson Red tile + 3D Stacked Database Drums
            let bg = Color32::from_rgb(198, 38, 38);
            painter.rect_filled(rect, CornerRadius::same(radius), bg);
            painter.rect_stroke(
                rect,
                CornerRadius::same(radius),
                Stroke::new(1.0_f32, Color32::from_rgb(240, 108, 108)),
                egui::StrokeKind::Inside,
            );

            let left = rect.left() + rect.width() * 0.22;
            let right = rect.left() + rect.width() * 0.78;
            let stroke = Stroke::new(sw, Color32::WHITE);

            // Top oval cap
            let top_cap = Rect::from_min_max(pt(rect, 0.22, 0.18), pt(rect, 0.78, 0.34));
            painter.rect_filled(
                top_cap,
                CornerRadius::same((top_cap.height() * 0.5) as u8),
                Color32::from_rgb(255, 224, 224),
            );
            painter.rect_stroke(
                top_cap,
                CornerRadius::same((top_cap.height() * 0.5) as u8),
                stroke,
                egui::StrokeKind::Inside,
            );

            // Vertical walls
            painter.line_segment(
                [pos2(left, rect.top() + rect.height() * 0.26), pos2(left, rect.top() + rect.height() * 0.77)],
                stroke,
            );
            painter.line_segment(
                [pos2(right, rect.top() + rect.height() * 0.26), pos2(right, rect.top() + rect.height() * 0.77)],
                stroke,
            );

            // Middle & bottom curved drum ribs
            for y in [0.50_f32, 0.65, 0.79] {
                let rib = vec![
                    pt(rect, 0.22, y - 0.03),
                    pt(rect, 0.50, y + 0.04),
                    pt(rect, 0.78, y - 0.03),
                ];
                painter.add(Shape::line(rib, stroke));
            }
        }

        EngineIconKind::Sqlite => {
            // SQLite Cobalt-Sky Blue tile + Diagonal White Feather Quill (like DBeaver!)
            let bg = Color32::from_rgb(15, 128, 204);
            let light_blue = Color32::from_rgb(138, 212, 255);
            painter.rect_filled(rect, CornerRadius::same(radius), bg);
            painter.rect_stroke(
                rect,
                CornerRadius::same(radius),
                Stroke::new(1.0_f32, Color32::from_rgb(92, 190, 252)),
                egui::StrokeKind::Inside,
            );

            // Subtle top-left blue highlight panel
            let inner = Rect::from_min_max(pt(rect, 0.10, 0.10), pt(rect, 0.64, 0.68));
            painter.rect_filled(
                inner,
                CornerRadius::same((radius / 2).max(2)),
                Color32::from_rgb(48, 162, 232),
            );

            // Diagonal feather plume body
            let feather = vec![
                pt(rect, 0.22, 0.80),
                pt(rect, 0.36, 0.44),
                pt(rect, 0.66, 0.18),
                pt(rect, 0.82, 0.18),
                pt(rect, 0.70, 0.46),
                pt(rect, 0.46, 0.68),
            ];
            painter.add(Shape::convex_polygon(feather, Color32::WHITE, Stroke::NONE));

            // Central quill shaft line
            painter.line_segment(
                [pt(rect, 0.19, 0.84), pt(rect, 0.77, 0.23)],
                Stroke::new(sw, light_blue),
            );
        }
    }

    // DBeaver-style crisp live green checkmark badge in bottom-right corner when connected
    if connected_badge {
        let br = (rect.width() * 0.25).clamp(3.6, 8.5);
        let center = pos2(rect.right() - br * 0.55, rect.bottom() - br * 0.55);
        painter.circle_filled(center, br + 1.1, Color32::from_rgb(18, 24, 34));
        painter.circle_filled(center, br, Color32::from_rgb(34, 197, 94));
        let ck = vec![
            pos2(center.x - br * 0.45, center.y + br * 0.02),
            pos2(center.x - br * 0.10, center.y + br * 0.40),
            pos2(center.x + br * 0.48, center.y - br * 0.34),
        ];
        painter.add(Shape::line(
            ck,
            Stroke::new((br * 0.34).clamp(1.2, 2.2), Color32::WHITE),
        ));
    }
}

/// DBeaver-style warm amber folder icon for tree groups (Tables, Views, Indexes, Triggers).
pub fn ui_folder_icon(ui: &mut Ui, size: f32, tint: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let p = ui.painter();
    let tab = Rect::from_min_max(pt(r, 0.08, 0.18), pt(r, 0.46, 0.36));
    let body = Rect::from_min_max(pt(r, 0.08, 0.30), pt(r, 0.92, 0.84));
    p.rect_filled(tab, CornerRadius::same(2), tint.gamma_multiply(0.85));
    p.rect_filled(body, CornerRadius::same(2), tint);
    p.line_segment(
        [pt(r, 0.14, 0.42), pt(r, 0.86, 0.42)],
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 70)),
    );
}

/// DBeaver-style steel-blue table grid icon.
pub fn ui_table_icon(ui: &mut Ui, size: f32, tint: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let p = ui.painter();
    let box_r = Rect::from_min_max(pt(r, 0.10, 0.14), pt(r, 0.90, 0.86));
    let hdr_r = Rect::from_min_max(pt(r, 0.10, 0.14), pt(r, 0.90, 0.36));
    p.rect_filled(box_r, CornerRadius::same(2), tint.gamma_multiply(0.18));
    p.rect_filled(hdr_r, CornerRadius::same(2), tint);
    p.rect_stroke(
        box_r,
        CornerRadius::same(2),
        Stroke::new(1.1_f32, tint),
        egui::StrokeKind::Inside,
    );
    p.line_segment([pt(r, 0.48, 0.36), pt(r, 0.48, 0.86)], Stroke::new(1.0_f32, tint));
    p.line_segment([pt(r, 0.10, 0.61), pt(r, 0.90, 0.61)], Stroke::new(1.0_f32, tint));
}

/// DBeaver-style purple view (eye/lens) icon.
pub fn ui_view_icon(ui: &mut Ui, size: f32, tint: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let p = ui.painter();
    let top = vec![pt(r, 0.10, 0.50), pt(r, 0.50, 0.22), pt(r, 0.90, 0.50)];
    let bot = vec![pt(r, 0.10, 0.50), pt(r, 0.50, 0.78), pt(r, 0.90, 0.50)];
    p.add(Shape::line(top, Stroke::new(1.3_f32, tint)));
    p.add(Shape::line(bot, Stroke::new(1.3_f32, tint)));
    p.circle_filled(r.center(), (size * 0.16).max(2.0), tint);
}
