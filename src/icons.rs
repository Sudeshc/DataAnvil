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
