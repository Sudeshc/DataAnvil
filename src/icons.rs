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
    AzureSql,
    Sqlite,
    CockroachDb,
    TiDb,
    ClickHouse,
    Redshift,
    TimescaleDb,
    MongoDb,
    DocumentDb,
    Redis,
    Elasticsearch,
    CouchDb,
    Cassandra,
    DynamoDb,
}

impl From<EngineKind> for EngineIconKind {
    fn from(value: EngineKind) -> Self {
        match value {
            EngineKind::Postgres => Self::Postgres,
            EngineKind::MySql => Self::MySql,
            EngineKind::MariaDb => Self::MariaDb,
            EngineKind::MsSql => Self::MsSql,
            EngineKind::AzureSql => Self::AzureSql,
            EngineKind::Sqlite => Self::Sqlite,
            EngineKind::CockroachDb => Self::CockroachDb,
            EngineKind::TiDb => Self::TiDb,
            EngineKind::ClickHouse => Self::ClickHouse,
            EngineKind::Redshift => Self::Redshift,
            EngineKind::TimescaleDb => Self::TimescaleDb,
            EngineKind::MongoDb => Self::MongoDb,
            EngineKind::DocumentDb => Self::DocumentDb,
            EngineKind::Redis => Self::Redis,
            EngineKind::Elasticsearch => Self::Elasticsearch,
            EngineKind::CouchDb => Self::CouchDb,
            EngineKind::Cassandra => Self::Cassandra,
            EngineKind::DynamoDb => Self::DynamoDb,
        }
    }
}

fn pt(r: Rect, x: f32, y: f32) -> Pos2 {
    pos2(r.left() + r.width() * x, r.top() + r.height() * y)
}

/// Allocates and paints a crisp vector database engine icon faithful to each
/// official database brand, with an optional live green checkmark badge.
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

            let ear = vec![
                pt(rect, 0.21, 0.28),
                pt(rect, 0.44, 0.19),
                pt(rect, 0.42, 0.62),
                pt(rect, 0.20, 0.56),
            ];
            painter.add(Shape::convex_polygon(
                ear,
                Color32::from_rgb(220, 236, 250),
                Stroke::NONE,
            ));
            painter.circle_filled(pt(rect, 0.56, 0.39), rect.width() * 0.23, Color32::WHITE);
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
            painter.line_segment(
                [pt(rect, 0.56, 0.57), pt(rect, 0.44, 0.72)],
                Stroke::new(sw, Color32::from_rgb(200, 232, 255)),
            );
            painter.circle_filled(
                pt(rect, 0.62, 0.36),
                (rect.width() * 0.048).clamp(0.9, 2.2),
                bg,
            );
        }

        EngineIconKind::MySql => {
            // MySQL Deep Ocean Teal tile + Leaping Sakila Dolphin + Orange Wave
            let bg = Color32::from_rgb(0, 108, 143);
            let orange = Color32::from_rgb(242, 145, 17);
            painter.rect_filled(rect, CornerRadius::same(radius), bg);
            painter.rect_stroke(
                rect,
                CornerRadius::same(radius),
                Stroke::new(1.0_f32, Color32::from_rgb(56, 165, 198)),
                egui::StrokeKind::Inside,
            );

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
            let fin = vec![
                pt(rect, 0.46, 0.28),
                pt(rect, 0.57, 0.14),
                pt(rect, 0.60, 0.30),
            ];
            painter.add(Shape::convex_polygon(fin, Color32::WHITE, Stroke::NONE));
            let tail = vec![
                pt(rect, 0.14, 0.60),
                pt(rect, 0.26, 0.73),
                pt(rect, 0.14, 0.76),
            ];
            painter.add(Shape::convex_polygon(tail, Color32::WHITE, Stroke::NONE));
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
            // MariaDB Deep Navy tile + Stylized Sea Lion silhouette
            let bg = Color32::from_rgb(28, 48, 92);
            let seal = Color32::from_rgb(228, 152, 112);
            painter.rect_filled(rect, CornerRadius::same(radius), bg);
            painter.rect_stroke(
                rect,
                CornerRadius::same(radius),
                Stroke::new(1.0_f32, Color32::from_rgb(104, 136, 198)),
                egui::StrokeKind::Inside,
            );

            let arc = vec![
                pt(rect, 0.16, 0.74),
                pt(rect, 0.36, 0.60),
                pt(rect, 0.58, 0.43),
                pt(rect, 0.71, 0.25),
                pt(rect, 0.84, 0.30),
            ];
            painter.add(Shape::line(
                arc,
                Stroke::new((rect.width() * 0.15).clamp(2.0, 5.8), seal),
            ));
            let flip = vec![
                pt(rect, 0.42, 0.56),
                pt(rect, 0.64, 0.76),
                pt(rect, 0.40, 0.74),
            ];
            painter.add(Shape::convex_polygon(flip, Color32::WHITE, Stroke::NONE));
            painter.circle_filled(
                pt(rect, 0.73, 0.27),
                (rect.width() * 0.04).clamp(0.8, 1.8),
                bg,
            );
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
            painter.line_segment(
                [
                    pos2(left, rect.top() + rect.height() * 0.26),
                    pos2(left, rect.top() + rect.height() * 0.77),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(right, rect.top() + rect.height() * 0.26),
                    pos2(right, rect.top() + rect.height() * 0.77),
                ],
                stroke,
            );
            for y in [0.50_f32, 0.65, 0.79] {
                let rib = vec![
                    pt(rect, 0.22, y - 0.03),
                    pt(rect, 0.50, y + 0.04),
                    pt(rect, 0.78, y - 0.03),
                ];
                painter.add(Shape::line(rib, stroke));
            }
        }

        EngineIconKind::AzureSql => {
            // Microsoft Azure Blue tile + Cloud + Database Cylinder
            let bg = Color32::from_rgb(0, 120, 212);
            painter.rect_filled(rect, CornerRadius::same(radius), bg);
            painter.rect_stroke(
                rect,
                CornerRadius::same(radius),
                Stroke::new(1.0_f32, Color32::from_rgb(80, 190, 255)),
                egui::StrokeKind::Inside,
            );

            // Stylized Azure cloud behind cylinder
            let cloud_col = Color32::from_rgb(162, 224, 255);
            painter.circle_filled(pt(rect, 0.34, 0.44), rect.width() * 0.16, cloud_col);
            painter.circle_filled(pt(rect, 0.52, 0.34), rect.width() * 0.19, cloud_col);
            painter.circle_filled(pt(rect, 0.70, 0.45), rect.width() * 0.14, cloud_col);

            // Crisp white SQL cylinder foreground
            let cyl_bg = Rect::from_min_max(pt(rect, 0.31, 0.44), pt(rect, 0.69, 0.82));
            painter.rect_filled(cyl_bg, CornerRadius::same(3), Color32::WHITE);
            let stroke = Stroke::new(sw, bg);
            painter.line_segment([pt(rect, 0.33, 0.57), pt(rect, 0.67, 0.57)], stroke);
            painter.line_segment([pt(rect, 0.33, 0.70), pt(rect, 0.67, 0.70)], stroke);
        }

        EngineIconKind::Sqlite => {
            // SQLite Cobalt-Sky Blue tile + Diagonal White Feather Quill (DBeaver style)
            let bg = Color32::from_rgb(15, 128, 204);
            let light_blue = Color32::from_rgb(138, 212, 255);
            painter.rect_filled(rect, CornerRadius::same(radius), bg);
            painter.rect_stroke(
                rect,
                CornerRadius::same(radius),
                Stroke::new(1.0_f32, Color32::from_rgb(92, 190, 252)),
                egui::StrokeKind::Inside,
            );

            let inner = Rect::from_min_max(pt(rect, 0.10, 0.10), pt(rect, 0.64, 0.68));
            painter.rect_filled(
                inner,
                CornerRadius::same((radius / 2).max(2)),
                Color32::from_rgb(48, 162, 232),
            );
            let feather = vec![
                pt(rect, 0.22, 0.80),
                pt(rect, 0.36, 0.44),
                pt(rect, 0.66, 0.18),
                pt(rect, 0.82, 0.18),
                pt(rect, 0.70, 0.46),
                pt(rect, 0.46, 0.68),
            ];
            painter.add(Shape::convex_polygon(feather, Color32::WHITE, Stroke::NONE));
            painter.line_segment(
                [pt(rect, 0.19, 0.84), pt(rect, 0.77, 0.23)],
                Stroke::new(sw, light_blue),
            );
        }

        EngineIconKind::CockroachDb => {
            // CockroachDB Dark Slate tile + Iconic Bright Green/Purple Winged Emblem
            let bg = Color32::from_rgb(28, 36, 52);
            let green = Color32::from_rgb(46, 213, 115);
            let violet = Color32::from_rgb(122, 76, 255);
            painter.rect_filled(rect, CornerRadius::same(radius), bg);
            painter.rect_stroke(
                rect,
                CornerRadius::same(radius),
                Stroke::new(1.0_f32, violet),
                egui::StrokeKind::Inside,
            );

            // Left & right symmetric angular wings
            let left_wing = vec![
                pt(rect, 0.47, 0.30),
                pt(rect, 0.17, 0.22),
                pt(rect, 0.22, 0.62),
                pt(rect, 0.47, 0.80),
            ];
            let right_wing = vec![
                pt(rect, 0.53, 0.30),
                pt(rect, 0.83, 0.22),
                pt(rect, 0.78, 0.62),
                pt(rect, 0.53, 0.80),
            ];
            painter.add(Shape::convex_polygon(left_wing, green, Stroke::NONE));
            painter.add(Shape::convex_polygon(right_wing, violet, Stroke::NONE));
            // Antennae V
            painter.line_segment([pt(rect, 0.50, 0.32), pt(rect, 0.36, 0.15)], Stroke::new(sw, Color32::WHITE));
            painter.line_segment([pt(rect, 0.50, 0.32), pt(rect, 0.64, 0.15)], Stroke::new(sw, Color32::WHITE));
        }

        EngineIconKind::TiDb => {
            // TiDB Crimson Red tile + White Isometric Hexagon Cube with Inner Cutout
            let bg = Color32::from_rgb(227, 12, 52);
            painter.rect_filled(rect, CornerRadius::same(radius), bg);
            painter.rect_stroke(
                rect,
                CornerRadius::same(radius),
                Stroke::new(1.0_f32, Color32::from_rgb(255, 108, 132)),
                egui::StrokeKind::Inside,
            );

            // Outer hexagon
            let hex = vec![
                pt(rect, 0.50, 0.14),
                pt(rect, 0.82, 0.32),
                pt(rect, 0.82, 0.68),
                pt(rect, 0.50, 0.86),
                pt(rect, 0.18, 0.68),
                pt(rect, 0.18, 0.32),
            ];
            painter.add(Shape::convex_polygon(hex, Color32::WHITE, Stroke::NONE));

            // Inner cube "T" + right facet cutout in crimson
            let inner_top = vec![
                pt(rect, 0.50, 0.30),
                pt(rect, 0.68, 0.40),
                pt(rect, 0.50, 0.50),
                pt(rect, 0.32, 0.40),
            ];
            painter.add(Shape::convex_polygon(inner_top, bg, Stroke::NONE));
            painter.line_segment(
                [pt(rect, 0.50, 0.50), pt(rect, 0.50, 0.78)],
                Stroke::new((rect.width() * 0.11).clamp(1.6, 4.0), bg),
            );
        }

        EngineIconKind::ClickHouse => {
            // ClickHouse Charcoal tile + Iconic 5 Vertical Yellow & Red Bars
            let bg = Color32::from_rgb(26, 26, 30);
            let yellow = Color32::from_rgb(255, 204, 1);
            let red = Color32::from_rgb(255, 34, 34);
            painter.rect_filled(rect, CornerRadius::same(radius), bg);
            painter.rect_stroke(
                rect,
                CornerRadius::same(radius),
                Stroke::new(1.0_f32, Color32::from_rgb(95, 86, 32)),
                egui::StrokeKind::Inside,
            );

            let xs = [0.16_f32, 0.31, 0.46, 0.61, 0.76];
            let bw = 0.09_f32;
            // Bar 1: Yellow top + Red bottom signature tip
            painter.rect_filled(
                Rect::from_min_max(pt(rect, xs[0], 0.18), pt(rect, xs[0] + bw, 0.66)),
                CornerRadius::same(1),
                yellow,
            );
            painter.rect_filled(
                Rect::from_min_max(pt(rect, xs[0], 0.67), pt(rect, xs[0] + bw, 0.82)),
                CornerRadius::same(1),
                red,
            );
            // Bars 2, 3, 4: Full yellow bars
            for x in &xs[1..4] {
                painter.rect_filled(
                    Rect::from_min_max(pt(rect, *x, 0.18), pt(rect, *x + bw, 0.82)),
                    CornerRadius::same(1),
                    yellow,
                );
            }
            // Bar 5: Shorter centered yellow bar
            painter.rect_filled(
                Rect::from_min_max(pt(rect, xs[4], 0.38), pt(rect, xs[4] + bw, 0.62)),
                CornerRadius::same(1),
                yellow,
            );
        }

        EngineIconKind::Redshift => {
            // Amazon Redshift AWS Purple tile + Split Cylindrical Prism & Wings
            let bg = Color32::from_rgb(112, 58, 186);
            painter.rect_filled(rect, CornerRadius::same(radius), bg);
            painter.rect_stroke(
                rect,
                CornerRadius::same(radius),
                Stroke::new(1.0_f32, Color32::from_rgb(174, 130, 240)),
                egui::StrokeKind::Inside,
            );

            // Central tall prism
            let center = Rect::from_min_max(pt(rect, 0.38, 0.18), pt(rect, 0.62, 0.82));
            painter.rect_filled(center, CornerRadius::same(2), Color32::WHITE);

            // Left & right angled warehouse wing cylinders
            let lw = vec![
                pt(rect, 0.32, 0.28),
                pt(rect, 0.18, 0.34),
                pt(rect, 0.18, 0.66),
                pt(rect, 0.32, 0.72),
            ];
            let rw = vec![
                pt(rect, 0.68, 0.28),
                pt(rect, 0.82, 0.34),
                pt(rect, 0.82, 0.66),
                pt(rect, 0.68, 0.72),
            ];
            let wing_col = Color32::from_rgb(225, 206, 255);
            painter.add(Shape::convex_polygon(lw, wing_col, Stroke::NONE));
            painter.add(Shape::convex_polygon(rw, wing_col, Stroke::NONE));
        }

        EngineIconKind::TimescaleDb => {
            // TimescaleDB Dark Slate tile + Iconic Amber-Gold Ascending Time Bars
            let bg = Color32::from_rgb(24, 26, 32);
            let gold = Color32::from_rgb(253, 181, 21);
            painter.rect_filled(rect, CornerRadius::same(radius), bg);
            painter.rect_stroke(
                rect,
                CornerRadius::same(radius),
                Stroke::new(1.0_f32, Color32::from_rgb(156, 120, 26)),
                egui::StrokeKind::Inside,
            );

            let bars = [
                (0.18_f32, 0.60_f32, 0.80_f32),
                (0.36, 0.46, 0.80),
                (0.54, 0.32, 0.80),
                (0.72, 0.18, 0.80),
            ];
            for (x, top, bot) in bars {
                painter.rect_filled(
                    Rect::from_min_max(pt(rect, x, top), pt(rect, x + 0.11, bot)),
                    CornerRadius::same(2),
                    gold,
                );
            }
        }

        EngineIconKind::MongoDb => {
            // MongoDB Deep Forest Green tile + Iconic Bright Two-Tone Leaf & Stem
            let bg = Color32::from_rgb(0, 104, 74);
            let leaf_bright = Color32::from_rgb(0, 237, 100);
            let leaf_mid = Color32::from_rgb(19, 170, 82);
            painter.rect_filled(rect, CornerRadius::same(radius), bg);
            painter.rect_stroke(
                rect,
                CornerRadius::same(radius),
                Stroke::new(1.0_f32, leaf_bright),
                egui::StrokeKind::Inside,
            );

            // Left half of MongoDB leaf (bright emerald)
            let left_leaf = vec![
                pt(rect, 0.50, 0.14),
                pt(rect, 0.28, 0.42),
                pt(rect, 0.32, 0.68),
                pt(rect, 0.50, 0.78),
            ];
            // Right half of MongoDB leaf (rich green)
            let right_leaf = vec![
                pt(rect, 0.50, 0.14),
                pt(rect, 0.72, 0.42),
                pt(rect, 0.68, 0.68),
                pt(rect, 0.50, 0.78),
            ];
            painter.add(Shape::convex_polygon(left_leaf, leaf_bright, Stroke::NONE));
            painter.add(Shape::convex_polygon(right_leaf, leaf_mid, Stroke::NONE));
            // Crisp white center vein + bottom stem
            painter.line_segment(
                [pt(rect, 0.50, 0.26), pt(rect, 0.50, 0.88)],
                Stroke::new(sw, Color32::WHITE),
            );
        }

        EngineIconKind::DocumentDb => {
            // AWS DocumentDB Indigo-Purple tile + Folded JSON Document Sheet + DB Cylinder
            let bg = Color32::from_rgb(82, 56, 168);
            let accent = Color32::from_rgb(176, 152, 255);
            painter.rect_filled(rect, CornerRadius::same(radius), bg);
            painter.rect_stroke(
                rect,
                CornerRadius::same(radius),
                Stroke::new(1.0_f32, accent),
                egui::StrokeKind::Inside,
            );

            // White document page with folded top-right corner
            let page = vec![
                pt(rect, 0.22, 0.16),
                pt(rect, 0.62, 0.16),
                pt(rect, 0.78, 0.32),
                pt(rect, 0.78, 0.84),
                pt(rect, 0.22, 0.84),
            ];
            painter.add(Shape::convex_polygon(page, Color32::WHITE, Stroke::NONE));
            // Document JSON lines `{ }`
            let lstroke = Stroke::new(sw, bg);
            painter.line_segment([pt(rect, 0.32, 0.42), pt(rect, 0.68, 0.42)], lstroke);
            painter.line_segment([pt(rect, 0.32, 0.56), pt(rect, 0.62, 0.56)], lstroke);
            painter.line_segment([pt(rect, 0.32, 0.70), pt(rect, 0.56, 0.70)], lstroke);
        }

        EngineIconKind::Elasticsearch => {
            // Elasticsearch Dark Slate tile + Iconic Tricolor Curved Bands (Teal / Gold / Magenta)
            let bg = Color32::from_rgb(24, 30, 44);
            let teal = Color32::from_rgb(0, 191, 179);
            let gold = Color32::from_rgb(254, 197, 20);
            let pink = Color32::from_rgb(240, 78, 152);
            painter.rect_filled(rect, CornerRadius::same(radius), bg);
            painter.rect_stroke(
                rect,
                CornerRadius::same(radius),
                Stroke::new(1.0_f32, teal),
                egui::StrokeKind::Inside,
            );

            // Top gold arc band
            painter.rect_filled(
                Rect::from_min_max(pt(rect, 0.20, 0.18), pt(rect, 0.78, 0.35)),
                CornerRadius::same(4),
                gold,
            );
            // Middle cyan-teal band
            painter.rect_filled(
                Rect::from_min_max(pt(rect, 0.14, 0.41), pt(rect, 0.86, 0.59)),
                CornerRadius::same(4),
                teal,
            );
            // Bottom magenta-pink band
            painter.rect_filled(
                Rect::from_min_max(pt(rect, 0.20, 0.65), pt(rect, 0.78, 0.82)),
                CornerRadius::same(4),
                pink,
            );
        }

        EngineIconKind::CouchDb => {
            // Apache CouchDB Dark/Crimson tile + Iconic Red Sofa Silhouette
            let bg = Color32::from_rgb(34, 24, 28);
            let red = Color32::from_rgb(228, 37, 40);
            painter.rect_filled(rect, CornerRadius::same(radius), bg);
            painter.rect_stroke(
                rect,
                CornerRadius::same(radius),
                Stroke::new(1.0_f32, red),
                egui::StrokeKind::Inside,
            );

            // Sofa backrest
            painter.rect_filled(
                Rect::from_min_max(pt(rect, 0.20, 0.28), pt(rect, 0.80, 0.56)),
                CornerRadius::same(3),
                red,
            );
            // Left & right armrests + seat base
            painter.rect_filled(
                Rect::from_min_max(pt(rect, 0.12, 0.46), pt(rect, 0.26, 0.76)),
                CornerRadius::same(3),
                Color32::from_rgb(248, 80, 82),
            );
            painter.rect_filled(
                Rect::from_min_max(pt(rect, 0.74, 0.46), pt(rect, 0.88, 0.76)),
                CornerRadius::same(3),
                Color32::from_rgb(248, 80, 82),
            );
            painter.rect_filled(
                Rect::from_min_max(pt(rect, 0.16, 0.58), pt(rect, 0.84, 0.76)),
                CornerRadius::same(2),
                Color32::WHITE,
            );
        }

        EngineIconKind::Cassandra => {
            // Apache Cassandra Teal-Blue tile + Iconic All-Seeing Almond Eye
            let bg = Color32::from_rgb(18, 135, 177);
            let dark_iris = Color32::from_rgb(14, 52, 82);
            painter.rect_filled(rect, CornerRadius::same(radius), bg);
            painter.rect_stroke(
                rect,
                CornerRadius::same(radius),
                Stroke::new(1.0_f32, Color32::from_rgb(104, 210, 244)),
                egui::StrokeKind::Inside,
            );

            // Almond eye outline (white diamond-oval)
            let eye = vec![
                pt(rect, 0.12, 0.50),
                pt(rect, 0.34, 0.28),
                pt(rect, 0.66, 0.28),
                pt(rect, 0.88, 0.50),
                pt(rect, 0.66, 0.72),
                pt(rect, 0.34, 0.72),
            ];
            painter.add(Shape::convex_polygon(eye, Color32::WHITE, Stroke::NONE));
            painter.circle_filled(rect.center(), rect.width() * 0.18, dark_iris);
            painter.circle_filled(rect.center(), rect.width() * 0.075, Color32::WHITE);
        }

        EngineIconKind::DynamoDb => {
            // Amazon DynamoDB Electric Royal Blue tile + DB Cylinder + Gold Lightning Bolt
            let bg = Color32::from_rgb(38, 92, 232);
            let bolt_col = Color32::from_rgb(255, 214, 51);
            painter.rect_filled(rect, CornerRadius::same(radius), bg);
            painter.rect_stroke(
                rect,
                CornerRadius::same(radius),
                Stroke::new(1.0_f32, Color32::from_rgb(112, 168, 255)),
                egui::StrokeKind::Inside,
            );

            // Stacked cylinder bars on left
            for y in [0.22_f32, 0.42, 0.62] {
                painter.rect_filled(
                    Rect::from_min_max(pt(rect, 0.16, y), pt(rect, 0.56, y + 0.13)),
                    CornerRadius::same(3),
                    Color32::from_rgb(218, 234, 255),
                );
            }
            // High-speed electric lightning bolt on right
            let bolt = vec![
                pt(rect, 0.68, 0.16),
                pt(rect, 0.46, 0.52),
                pt(rect, 0.62, 0.52),
                pt(rect, 0.52, 0.86),
                pt(rect, 0.84, 0.44),
                pt(rect, 0.66, 0.44),
            ];
            painter.add(Shape::line(bolt, Stroke::new((rect.width() * 0.11).clamp(1.6, 3.8), bolt_col)));
        }

        EngineIconKind::Redis => {
            // Redis Iconic Crimson 3-Tier Stacked Isometric Diamond Cube
            let bg = Color32::from_rgb(164, 24, 20);
            let bright = Color32::from_rgb(220, 56, 44);
            let dark = Color32::from_rgb(122, 16, 14);
            painter.rect_filled(rect, CornerRadius::same(radius), bg);
            painter.rect_stroke(
                rect,
                CornerRadius::same(radius),
                Stroke::new(1.0_f32, Color32::from_rgb(248, 108, 98)),
                egui::StrokeKind::Inside,
            );

            // Bottom & middle stacked diamond layers
            for (dy, col) in [(0.18_f32, dark), (0.09, Color32::from_rgb(186, 34, 26))] {
                let d = vec![
                    pt(rect, 0.50, 0.24 + dy),
                    pt(rect, 0.84, 0.42 + dy),
                    pt(rect, 0.50, 0.60 + dy),
                    pt(rect, 0.16, 0.42 + dy),
                ];
                painter.add(Shape::convex_polygon(d, col, Stroke::new(0.8_f32, Color32::from_rgb(255, 190, 185))));
            }
            // Top bright diamond face
            let top = vec![
                pt(rect, 0.50, 0.20),
                pt(rect, 0.84, 0.38),
                pt(rect, 0.50, 0.56),
                pt(rect, 0.16, 0.38),
            ];
            painter.add(Shape::convex_polygon(top, bright, Stroke::new(1.0_f32, Color32::WHITE)));
            // Crisp white star/dot markers on top face
            painter.circle_filled(pt(rect, 0.50, 0.33), (rect.width() * 0.055).max(1.1), Color32::WHITE);
            painter.circle_filled(pt(rect, 0.36, 0.41), (rect.width() * 0.045).max(1.0), Color32::WHITE);
            painter.circle_filled(pt(rect, 0.64, 0.41), (rect.width() * 0.045).max(1.0), Color32::WHITE);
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

/// Crisp, high-contrast drill-down chevron painted directly inside `rect`
/// (rotates smoothly from `>` at openness 0.0 to `v` at openness 1.0).
pub fn paint_chevron(painter: &egui::Painter, rect: Rect, openness: f32, color: Color32) {
    let center = rect.center();
    let r = (rect.width().min(rect.height()) * 0.28).clamp(3.2, 5.2);
    let angle = openness * std::f32::consts::FRAC_PI_2;
    let (sin_a, cos_a) = angle.sin_cos();

    let rot = |dx: f32, dy: f32| -> Pos2 {
        pos2(
            center.x + dx * cos_a - dy * sin_a,
            center.y + dx * sin_a + dy * cos_a,
        )
    };

    let pts = vec![
        rot(-r * 0.45, -r * 0.95),
        rot(r * 0.55, 0.0),
        rot(-r * 0.45, r * 0.95),
    ];
    painter.add(Shape::line(pts, Stroke::new(1.8_f32, color)));
}
