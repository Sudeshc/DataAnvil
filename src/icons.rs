// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

//! Official brand database engine icons for all 36 engines in DataAnvil.
//!
//! Each engine embeds a crisp, pre-rasterized 96×96 RGBA PNG sourced from official
//! open-source developer icon sets (Devicon MIT, Simple Icons CC0, Iconify/GCP/AWS marks),
//! lazily uploaded once per engine to a GPU texture with linear anti-aliasing.

use crate::models::EngineKind;
use egui::{
    pos2, Color32, ColorImage, Context, Id, Pos2, Rect, Sense, Shape, Stroke, TextureHandle,
    TextureOptions, Ui, Vec2,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EngineIconKind {
    Postgres,
    MySql,
    MariaDb,
    MsSql,
    AzureSql,
    Oracle,
    Sqlite,
    DuckDb,
    AuroraPostgres,
    AuroraMySql,
    Supabase,
    Neon,
    AlloyDb,
    CockroachDb,
    TiDb,
    YugabyteDb,
    SingleStore,
    Greenplum,
    ClickHouse,
    Snowflake,
    BigQuery,
    Databricks,
    Redshift,
    Trino,
    TimescaleDb,
    QuestDb,
    InfluxDb,
    Neo4j,
    MongoDb,
    DocumentDb,
    Redis,
    Elasticsearch,
    OpenSearch,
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
            EngineKind::Oracle => Self::Oracle,
            EngineKind::Sqlite => Self::Sqlite,
            EngineKind::DuckDb => Self::DuckDb,
            EngineKind::AuroraPostgres => Self::AuroraPostgres,
            EngineKind::AuroraMySql => Self::AuroraMySql,
            EngineKind::Supabase => Self::Supabase,
            EngineKind::Neon => Self::Neon,
            EngineKind::AlloyDb => Self::AlloyDb,
            EngineKind::CockroachDb => Self::CockroachDb,
            EngineKind::TiDb => Self::TiDb,
            EngineKind::YugabyteDb => Self::YugabyteDb,
            EngineKind::SingleStore => Self::SingleStore,
            EngineKind::Greenplum => Self::Greenplum,
            EngineKind::ClickHouse => Self::ClickHouse,
            EngineKind::Snowflake => Self::Snowflake,
            EngineKind::BigQuery => Self::BigQuery,
            EngineKind::Databricks => Self::Databricks,
            EngineKind::Redshift => Self::Redshift,
            EngineKind::Trino => Self::Trino,
            EngineKind::TimescaleDb => Self::TimescaleDb,
            EngineKind::QuestDb => Self::QuestDb,
            EngineKind::InfluxDb => Self::InfluxDb,
            EngineKind::Neo4j => Self::Neo4j,
            EngineKind::MongoDb => Self::MongoDb,
            EngineKind::DocumentDb => Self::DocumentDb,
            EngineKind::Redis => Self::Redis,
            EngineKind::Elasticsearch => Self::Elasticsearch,
            EngineKind::OpenSearch => Self::OpenSearch,
            EngineKind::CouchDb => Self::CouchDb,
            EngineKind::Cassandra => Self::Cassandra,
            EngineKind::DynamoDb => Self::DynamoDb,
        }
    }
}

impl EngineIconKind {
    fn asset_key(self) -> &'static str {
        match self {
            Self::Postgres => "postgres",
            Self::MySql => "mysql",
            Self::MariaDb => "mariadb",
            Self::MsSql => "mssql",
            Self::AzureSql => "azure_sql",
            Self::Oracle => "oracle",
            Self::Sqlite => "sqlite",
            Self::DuckDb => "duckdb",
            Self::AuroraPostgres => "aurora_postgres",
            Self::AuroraMySql => "aurora_mysql",
            Self::Supabase => "supabase",
            Self::Neon => "neon",
            Self::AlloyDb => "alloydb",
            Self::CockroachDb => "cockroachdb",
            Self::TiDb => "tidb",
            Self::YugabyteDb => "yugabytedb",
            Self::SingleStore => "singlestore",
            Self::Greenplum => "greenplum",
            Self::ClickHouse => "clickhouse",
            Self::Snowflake => "snowflake",
            Self::BigQuery => "bigquery",
            Self::Databricks => "databricks",
            Self::Redshift => "redshift",
            Self::Trino => "trino",
            Self::TimescaleDb => "timescaledb",
            Self::QuestDb => "questdb",
            Self::InfluxDb => "influxdb",
            Self::Neo4j => "neo4j",
            Self::MongoDb => "mongodb",
            Self::DocumentDb => "documentdb",
            Self::Redis => "redis",
            Self::Elasticsearch => "elasticsearch",
            Self::OpenSearch => "opensearch",
            Self::CouchDb => "couchdb",
            Self::Cassandra => "cassandra",
            Self::DynamoDb => "dynamodb",
        }
    }

    fn png_bytes(self) -> &'static [u8] {
        match self {
            Self::Postgres => include_bytes!("../assets/icons/postgres.png"),
            Self::MySql => include_bytes!("../assets/icons/mysql.png"),
            Self::MariaDb => include_bytes!("../assets/icons/mariadb.png"),
            Self::MsSql => include_bytes!("../assets/icons/mssql.png"),
            Self::AzureSql => include_bytes!("../assets/icons/azure_sql.png"),
            Self::Oracle => include_bytes!("../assets/icons/oracle.png"),
            Self::Sqlite => include_bytes!("../assets/icons/sqlite.png"),
            Self::DuckDb => include_bytes!("../assets/icons/duckdb.png"),
            Self::AuroraPostgres => include_bytes!("../assets/icons/aurora_postgres.png"),
            Self::AuroraMySql => include_bytes!("../assets/icons/aurora_mysql.png"),
            Self::Supabase => include_bytes!("../assets/icons/supabase.png"),
            Self::Neon => include_bytes!("../assets/icons/neon.png"),
            Self::AlloyDb => include_bytes!("../assets/icons/alloydb.png"),
            Self::CockroachDb => include_bytes!("../assets/icons/cockroachdb.png"),
            Self::TiDb => include_bytes!("../assets/icons/tidb.png"),
            Self::YugabyteDb => include_bytes!("../assets/icons/yugabytedb.png"),
            Self::SingleStore => include_bytes!("../assets/icons/singlestore.png"),
            Self::Greenplum => include_bytes!("../assets/icons/greenplum.png"),
            Self::ClickHouse => include_bytes!("../assets/icons/clickhouse.png"),
            Self::Snowflake => include_bytes!("../assets/icons/snowflake.png"),
            Self::BigQuery => include_bytes!("../assets/icons/bigquery.png"),
            Self::Databricks => include_bytes!("../assets/icons/databricks.png"),
            Self::Redshift => include_bytes!("../assets/icons/redshift.png"),
            Self::Trino => include_bytes!("../assets/icons/trino.png"),
            Self::TimescaleDb => include_bytes!("../assets/icons/timescaledb.png"),
            Self::QuestDb => include_bytes!("../assets/icons/questdb.png"),
            Self::InfluxDb => include_bytes!("../assets/icons/influxdb.png"),
            Self::Neo4j => include_bytes!("../assets/icons/neo4j.png"),
            Self::MongoDb => include_bytes!("../assets/icons/mongodb.png"),
            Self::DocumentDb => include_bytes!("../assets/icons/documentdb.png"),
            Self::Redis => include_bytes!("../assets/icons/redis.png"),
            Self::Elasticsearch => include_bytes!("../assets/icons/elasticsearch.png"),
            Self::OpenSearch => include_bytes!("../assets/icons/opensearch.png"),
            Self::CouchDb => include_bytes!("../assets/icons/couchdb.png"),
            Self::Cassandra => include_bytes!("../assets/icons/cassandra.png"),
            Self::DynamoDb => include_bytes!("../assets/icons/dynamodb.png"),
        }
    }
}

#[derive(Clone, Default)]
struct IconTextureCache {
    textures: Arc<Mutex<HashMap<EngineIconKind, TextureHandle>>>,
}

fn decode_png_to_color_image(bytes: &[u8]) -> Option<ColorImage> {
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?;
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

fn get_or_load_texture(ctx: &Context, kind: EngineIconKind) -> Option<TextureHandle> {
    let cache_id = Id::new("dataanvil_engine_icon_cache_v1");
    let cache = ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<IconTextureCache>(cache_id)
            .clone()
    });
    if let Ok(map) = cache.textures.lock() {
        if let Some(handle) = map.get(&kind) {
            return Some(handle.clone());
        }
    }
    let color_img = decode_png_to_color_image(kind.png_bytes())?;
    let handle = ctx.load_texture(
        format!("db_icon_{}", kind.asset_key()),
        color_img,
        TextureOptions::LINEAR,
    );
    if let Ok(mut map) = cache.textures.lock() {
        map.insert(kind, handle.clone());
    }
    Some(handle)
}

/// Embedded 256×256 transparent squircle DataAnvil brand logo PNG.
pub const APP_LOGO_PNG: &[u8] = include_bytes!("../assets/data_anvil_logo.png");

/// Allocates and paints the DataAnvil brand logo with GPU anti-aliasing.
pub fn ui_app_logo(ui: &mut Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let cache_id = Id::new("dataanvil_brand_logo_tex_v1");
    let ctx = ui.ctx();
    let tex_opt: Option<TextureHandle> =
        if let Some(existing) = ctx.data(|d| d.get_temp::<TextureHandle>(cache_id)) {
            Some(existing)
        } else {
            decode_png_to_color_image(APP_LOGO_PNG).map(|img| {
                let handle =
                    ctx.load_texture("dataanvil_brand_logo", img, TextureOptions::LINEAR);
                ctx.data_mut(|d| d.insert_temp(cache_id, handle.clone()));
                handle
            })
        };
    if let Some(tex) = tex_opt {
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter().image(tex.id(), rect, uv, Color32::WHITE);
    }
}

/// Allocates and paints a crisp official brand database icon with GPU anti-aliasing
/// and an optional live green connected checkmark badge.
pub fn ui_engine_icon(ui: &mut Ui, kind: EngineIconKind, size: f32, connected_badge: bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint_engine_icon(ui.ctx(), ui.painter(), rect, kind, connected_badge);
}

pub fn paint_engine_icon(
    ctx: &Context,
    painter: &egui::Painter,
    rect: Rect,
    kind: EngineIconKind,
    connected_badge: bool,
) {
    if let Some(tex) = get_or_load_texture(ctx, kind) {
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        painter.image(tex.id(), rect, uv, Color32::WHITE);
    }

    // Crisp live green checkmark badge in bottom-right corner when connected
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

/// Crisp vector icons for the Slim Left Activity Rail & Unified Header Bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityIcon {
    Workbench,
    Connections,
    ErDiagram,
    DataTransfer,
    SchemaDiff,
    ServerMonitor,
    Users,
    SidebarToggle,
    ThemeSun,
    ThemeMoon,
    DatabaseOverview,
}

/// Paints a crisp anti-aliased vector icon centered inside `rect`.
pub fn paint_activity_icon(painter: &egui::Painter, rect: Rect, icon: ActivityIcon, color: Color32) {
    let c = rect.center();
    let s = (rect.width().min(rect.height()) * 0.40).clamp(5.5, 9.5);
    let stroke = Stroke::new(1.6_f32, color);
    let thin = Stroke::new(1.3_f32, color);

    match icon {
        ActivityIcon::Workbench => {
            // 2x2 studio workspace grid + SQL terminal prompt feel
            let r = Rect::from_center_size(c, Vec2::splat(s * 1.85));
            painter.rect_stroke(r, 2.5, stroke, egui::StrokeKind::Inside);
            let top_y = r.top() + r.height() * 0.34;
            painter.line_segment([pos2(r.left(), top_y), pos2(r.right(), top_y)], thin);
            let mid_x = r.left() + r.width() * 0.36;
            painter.line_segment([pos2(mid_x, top_y), pos2(mid_x, r.bottom())], thin);
        }
        ActivityIcon::Connections => {
            // Database cylinder stack
            let w = s * 1.65;
            let top = pos2(c.x, c.y - s * 0.58);
            let bot = pos2(c.x, c.y + s * 0.58);
            painter.rect_stroke(
                Rect::from_center_size(c, Vec2::new(w, s * 1.55)),
                3.5,
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.line_segment(
                [pos2(c.x - w * 0.48, c.y - s * 0.14), pos2(c.x + w * 0.48, c.y - s * 0.14)],
                thin,
            );
            painter.line_segment(
                [pos2(c.x - w * 0.48, c.y + s * 0.30), pos2(c.x + w * 0.48, c.y + s * 0.30)],
                thin,
            );
            let _ = (top, bot);
        }
        ActivityIcon::ErDiagram => {
            // 3 linked entity nodes
            let n1 = Rect::from_center_size(pos2(c.x - s * 0.52, c.y - s * 0.46), Vec2::new(s * 0.78, s * 0.62));
            let n2 = Rect::from_center_size(pos2(c.x + s * 0.54, c.y - s * 0.46), Vec2::new(s * 0.78, s * 0.62));
            let n3 = Rect::from_center_size(pos2(c.x, c.y + s * 0.54), Vec2::new(s * 0.90, s * 0.62));
            painter.line_segment([pos2(n1.right(), n1.center().y), pos2(n2.left(), n2.center().y)], thin);
            painter.line_segment([pos2(n1.center().x, n1.bottom()), pos2(n3.center().x - s * 0.18, n3.top())], thin);
            painter.line_segment([pos2(n2.center().x, n2.bottom()), pos2(n3.center().x + s * 0.18, n3.top())], thin);
            painter.rect_stroke(n1, 1.8, stroke, egui::StrokeKind::Inside);
            painter.rect_stroke(n2, 1.8, stroke, egui::StrokeKind::Inside);
            painter.rect_stroke(n3, 1.8, stroke, egui::StrokeKind::Inside);
        }
        ActivityIcon::DataTransfer => {
            // Opposing horizontal sync arrows
            let y1 = c.y - s * 0.38;
            let y2 = c.y + s * 0.38;
            painter.line_segment([pos2(c.x - s * 0.82, y1), pos2(c.x + s * 0.78, y1)], stroke);
            painter.add(Shape::line(
                vec![
                    pos2(c.x + s * 0.36, y1 - s * 0.34),
                    pos2(c.x + s * 0.82, y1),
                    pos2(c.x + s * 0.36, y1 + s * 0.34),
                ],
                stroke,
            ));
            painter.line_segment([pos2(c.x + s * 0.82, y2), pos2(c.x - s * 0.78, y2)], stroke);
            painter.add(Shape::line(
                vec![
                    pos2(c.x - s * 0.36, y2 - s * 0.34),
                    pos2(c.x - s * 0.82, y2),
                    pos2(c.x - s * 0.36, y2 + s * 0.34),
                ],
                stroke,
            ));
        }
        ActivityIcon::SchemaDiff => {
            // Side-by-side comparison panes
            let r1 = Rect::from_center_size(pos2(c.x - s * 0.46, c.y), Vec2::new(s * 0.76, s * 1.65));
            let r2 = Rect::from_center_size(pos2(c.x + s * 0.46, c.y), Vec2::new(s * 0.76, s * 1.65));
            painter.rect_stroke(r1, 2.0, stroke, egui::StrokeKind::Inside);
            painter.rect_stroke(r2, 2.0, stroke, egui::StrokeKind::Inside);
            painter.line_segment([pos2(r1.left() + 2.0, c.y - s * 0.25), pos2(r1.right() - 2.0, c.y - s * 0.25)], thin);
            painter.line_segment([pos2(r2.left() + 2.0, c.y + s * 0.25), pos2(r2.right() - 2.0, c.y + s * 0.25)], thin);
        }
        ActivityIcon::ServerMonitor => {
            // Live pulse waveform
            let pts = vec![
                pos2(c.x - s * 0.92, c.y + s * 0.10),
                pos2(c.x - s * 0.45, c.y + s * 0.10),
                pos2(c.x - s * 0.20, c.y - s * 0.75),
                pos2(c.x + s * 0.18, c.y + s * 0.75),
                pos2(c.x + s * 0.44, c.y - s * 0.18),
                pos2(c.x + s * 0.92, c.y - s * 0.18),
            ];
            painter.add(Shape::line(pts, stroke));
        }
        ActivityIcon::Users => {
            // Head + shoulders silhouette
            painter.circle_stroke(pos2(c.x, c.y - s * 0.36), s * 0.40, stroke);
            let pts = vec![
                pos2(c.x - s * 0.78, c.y + s * 0.80),
                pos2(c.x - s * 0.56, c.y + s * 0.28),
                pos2(c.x, c.y + s * 0.16),
                pos2(c.x + s * 0.56, c.y + s * 0.28),
                pos2(c.x + s * 0.78, c.y + s * 0.80),
            ];
            painter.add(Shape::line(pts, stroke));
        }
        ActivityIcon::SidebarToggle => {
            let r = Rect::from_center_size(c, Vec2::new(s * 1.80, s * 1.50));
            painter.rect_stroke(r, 2.5, stroke, egui::StrokeKind::Inside);
            let sx = r.left() + r.width() * 0.35;
            painter.line_segment([pos2(sx, r.top()), pos2(sx, r.bottom())], stroke);
        }
        ActivityIcon::ThemeSun => {
            painter.circle_stroke(c, s * 0.44, stroke);
            for i in 0..8 {
                let a = (i as f32) * std::f32::consts::FRAC_PI_4;
                let (sn, cs) = a.sin_cos();
                painter.line_segment(
                    [pos2(c.x + cs * s * 0.64, c.y + sn * s * 0.64), pos2(c.x + cs * s * 0.90, c.y + sn * s * 0.90)],
                    thin,
                );
            }
        }
        ActivityIcon::ThemeMoon => {
            // Crisp geometric crescent moon polygon
            let mut pts = Vec::with_capacity(26);
            let start = -std::f32::consts::FRAC_PI_3;
            let end = std::f32::consts::PI + std::f32::consts::FRAC_PI_4;
            for i in 0..=12 {
                let t = start + (end - start) * (i as f32 / 12.0);
                let (sn, cs) = t.sin_cos();
                pts.push(pos2(c.x + cs * s * 0.72, c.y + sn * s * 0.72));
            }
            let ic = pos2(c.x + s * 0.30, c.y - s * 0.24);
            for i in (0..=12).rev() {
                let t = start + (end - start) * (i as f32 / 12.0);
                let (sn, cs) = t.sin_cos();
                let p = pos2(c.x + cs * s * 0.72, c.y + sn * s * 0.72);
                let dir = (p - ic).normalized();
                pts.push(ic + dir * (s * 0.56));
            }
            painter.add(Shape::closed_line(pts, stroke));
        }
        ActivityIcon::DatabaseOverview => {
            let r = Rect::from_center_size(c, Vec2::splat(s * 1.65));
            let half = s * 0.68;
            for (dx, dy) in [(-0.44, -0.44), (0.44, -0.44), (-0.44, 0.44), (0.44, 0.44)] {
                let sub = Rect::from_center_size(pos2(c.x + s * dx, c.y + s * dy), Vec2::splat(half));
                painter.rect_stroke(sub, 1.5, thin, egui::StrokeKind::Inside);
            }
            let _ = r;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_36_embedded_database_icons_decode_as_96x96_png() {
        for engine in EngineKind::all() {
            let kind = EngineIconKind::from(engine);
            let img = decode_png_to_color_image(kind.png_bytes())
                .unwrap_or_else(|| panic!("Failed to decode PNG icon for {:?}", engine));
            assert_eq!(
                img.size,
                [96, 96],
                "Icon for {:?} should be 96x96 RGBA",
                engine
            );
        }
        let logo = decode_png_to_color_image(APP_LOGO_PNG).expect("decode app logo");
        assert_eq!(logo.size, [256, 256]);
    }
}
