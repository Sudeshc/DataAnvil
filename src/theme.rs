// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::models::{EngineKind, EnvironmentTag};
use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, Margin, Stroke,
    TextStyle, Visuals,
};
use std::sync::Arc;

/// High-contrast 3-step elevated palette (Canvas -> Panel -> Crisp Bordered Tile).
#[derive(Debug, Clone, Copy)]
pub struct StudioPalette {
    pub canvas_bg: Color32,
    pub chrome_bg: Color32,
    pub sidebar_bg: Color32,
    pub editor_bg: Color32,
    pub card_bg: Color32,
    pub card_hover_bg: Color32,
    pub card_border: Color32,
    pub card_border_strong: Color32,
    pub btn_bg: Color32,
    pub btn_hover_bg: Color32,
    pub btn_border: Color32,
    pub grid_line: Color32,
    pub subtle_bg: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_solid: Color32,
    pub accent_text: Color32,
    pub accent_soft: Color32,
    pub success: Color32,
    pub success_soft: Color32,
    pub warning: Color32,
    pub warning_soft: Color32,
    pub danger: Color32,
    pub danger_soft: Color32,
    pub purple: Color32,
    pub purple_soft: Color32,
    pub teal: Color32,
    pub gold: Color32,
    // SQL syntax highlighting
    pub syn_keyword: Color32,
    pub syn_function: Color32,
    pub syn_string: Color32,
    pub syn_number: Color32,
    pub syn_comment: Color32,
    pub syn_ident: Color32,
    pub syn_operator: Color32,
}

impl StudioPalette {
    pub fn dark() -> Self {
        Self {
            canvas_bg: Color32::from_rgb(13, 17, 23),
            chrome_bg: Color32::from_rgb(20, 25, 35),
            sidebar_bg: Color32::from_rgb(24, 30, 43),
            editor_bg: Color32::from_rgb(15, 21, 32),
            card_bg: Color32::from_rgb(31, 39, 54),
            card_hover_bg: Color32::from_rgb(40, 50, 68),
            card_border: Color32::from_rgb(56, 70, 92),
            card_border_strong: Color32::from_rgb(78, 96, 122),
            btn_bg: Color32::from_rgb(42, 54, 76),
            btn_hover_bg: Color32::from_rgb(56, 72, 100),
            btn_border: Color32::from_rgb(88, 108, 140),
            grid_line: Color32::from_rgb(44, 55, 74),
            subtle_bg: Color32::from_rgb(22, 28, 40),
            text_primary: Color32::from_rgb(241, 245, 249),
            text_secondary: Color32::from_rgb(203, 213, 225),
            text_muted: Color32::from_rgb(148, 163, 184),
            accent: Color32::from_rgb(56, 189, 248),
            accent_solid: Color32::from_rgb(2, 132, 199),
            accent_text: Color32::WHITE,
            accent_soft: Color32::from_rgba_unmultiplied(56, 189, 248, 34),
            success: Color32::from_rgb(52, 211, 153),
            success_soft: Color32::from_rgba_unmultiplied(52, 211, 153, 30),
            warning: Color32::from_rgb(251, 191, 36),
            warning_soft: Color32::from_rgba_unmultiplied(251, 191, 36, 30),
            danger: Color32::from_rgb(248, 113, 113),
            danger_soft: Color32::from_rgba_unmultiplied(248, 113, 113, 32),
            purple: Color32::from_rgb(167, 139, 250),
            purple_soft: Color32::from_rgba_unmultiplied(167, 139, 250, 32),
            teal: Color32::from_rgb(45, 212, 191),
            gold: Color32::from_rgb(251, 191, 36),
            syn_keyword: Color32::from_rgb(56, 189, 248),
            syn_function: Color32::from_rgb(250, 204, 21),
            syn_string: Color32::from_rgb(110, 231, 183),
            syn_number: Color32::from_rgb(251, 146, 60),
            syn_comment: Color32::from_rgb(115, 132, 156),
            syn_ident: Color32::from_rgb(241, 245, 249),
            syn_operator: Color32::from_rgb(192, 132, 252),
        }
    }

    pub fn light() -> Self {
        Self {
            canvas_bg: Color32::from_rgb(235, 240, 246),
            chrome_bg: Color32::from_rgb(226, 232, 240),
            sidebar_bg: Color32::from_rgb(244, 247, 251),
            editor_bg: Color32::from_rgb(255, 255, 255),
            card_bg: Color32::from_rgb(255, 255, 255),
            card_hover_bg: Color32::from_rgb(241, 245, 249),
            card_border: Color32::from_rgb(196, 206, 220),
            card_border_strong: Color32::from_rgb(148, 163, 184),
            btn_bg: Color32::from_rgb(233, 240, 248),
            btn_hover_bg: Color32::from_rgb(214, 228, 244),
            btn_border: Color32::from_rgb(138, 158, 182),
            grid_line: Color32::from_rgb(221, 228, 236),
            subtle_bg: Color32::from_rgb(241, 245, 249),
            text_primary: Color32::from_rgb(15, 23, 42),
            text_secondary: Color32::from_rgb(51, 65, 85),
            text_muted: Color32::from_rgb(100, 116, 139),
            accent: Color32::from_rgb(2, 132, 199),
            accent_solid: Color32::from_rgb(3, 105, 161),
            accent_text: Color32::WHITE,
            accent_soft: Color32::from_rgba_unmultiplied(2, 132, 199, 26),
            success: Color32::from_rgb(5, 150, 105),
            success_soft: Color32::from_rgba_unmultiplied(5, 150, 105, 24),
            warning: Color32::from_rgb(180, 83, 9),
            warning_soft: Color32::from_rgba_unmultiplied(180, 83, 9, 24),
            danger: Color32::from_rgb(220, 38, 38),
            danger_soft: Color32::from_rgba_unmultiplied(220, 38, 38, 22),
            purple: Color32::from_rgb(124, 58, 237),
            purple_soft: Color32::from_rgba_unmultiplied(124, 58, 237, 22),
            teal: Color32::from_rgb(13, 148, 136),
            gold: Color32::from_rgb(180, 83, 9),
            syn_keyword: Color32::from_rgb(3, 105, 161),
            syn_function: Color32::from_rgb(124, 58, 237),
            syn_string: Color32::from_rgb(5, 150, 105),
            syn_number: Color32::from_rgb(194, 65, 12),
            syn_comment: Color32::from_rgb(120, 134, 152),
            syn_ident: Color32::from_rgb(15, 23, 42),
            syn_operator: Color32::from_rgb(147, 51, 234),
        }
    }

    pub fn for_mode(dark: bool) -> Self {
        if dark { Self::dark() } else { Self::light() }
    }

    pub fn env_colors(&self, env: EnvironmentTag) -> (Color32, Color32) {
        match env {
            EnvironmentTag::Local => (self.success_soft, self.success),
            EnvironmentTag::Development => (self.accent_soft, self.accent),
            EnvironmentTag::Staging => (self.warning_soft, self.warning),
            EnvironmentTag::Production => (self.danger_soft, self.danger),
        }
    }

    pub fn engine_color(&self, engine: EngineKind) -> Color32 {
        match engine {
            EngineKind::Postgres => Color32::from_rgb(74, 144, 217),
            EngineKind::MySql => Color32::from_rgb(0, 148, 186),
            EngineKind::MariaDb => Color32::from_rgb(192, 118, 90),
            EngineKind::MsSql => Color32::from_rgb(220, 62, 62),
            EngineKind::AzureSql => Color32::from_rgb(0, 138, 224),
            EngineKind::Oracle => Color32::from_rgb(248, 24, 24),
            EngineKind::Sqlite => Color32::from_rgb(42, 168, 238),
            EngineKind::DuckDb => Color32::from_rgb(245, 214, 12),
            EngineKind::AuroraPostgres => Color32::from_rgb(54, 130, 232),
            EngineKind::AuroraMySql => Color32::from_rgb(242, 145, 32),
            EngineKind::Supabase => Color32::from_rgb(62, 207, 142),
            EngineKind::Neon => Color32::from_rgb(0, 229, 153),
            EngineKind::AlloyDb => Color32::from_rgb(66, 133, 244),
            EngineKind::CockroachDb => Color32::from_rgb(105, 51, 255),
            EngineKind::TiDb => Color32::from_rgb(227, 12, 52),
            EngineKind::YugabyteDb => Color32::from_rgb(255, 110, 66),
            EngineKind::SingleStore => Color32::from_rgb(170, 56, 255),
            EngineKind::Greenplum => Color32::from_rgb(0, 168, 132),
            EngineKind::ClickHouse => Color32::from_rgb(245, 196, 0),
            EngineKind::Snowflake => Color32::from_rgb(41, 181, 232),
            EngineKind::BigQuery => Color32::from_rgb(66, 133, 244),
            EngineKind::Databricks => Color32::from_rgb(255, 54, 33),
            EngineKind::Redshift => Color32::from_rgb(148, 88, 226),
            EngineKind::Trino => Color32::from_rgb(221, 0, 161),
            EngineKind::TimescaleDb => Color32::from_rgb(253, 181, 21),
            EngineKind::QuestDb => Color32::from_rgb(209, 70, 113),
            EngineKind::InfluxDb => Color32::from_rgb(34, 173, 246),
            EngineKind::Neo4j => Color32::from_rgb(1, 139, 255),
            EngineKind::MongoDb => Color32::from_rgb(0, 200, 95),
            EngineKind::DocumentDb => Color32::from_rgb(112, 86, 224),
            EngineKind::Redis => Color32::from_rgb(216, 44, 32),
            EngineKind::Elasticsearch => Color32::from_rgb(0, 191, 179),
            EngineKind::OpenSearch => Color32::from_rgb(0, 114, 212),
            EngineKind::CouchDb => Color32::from_rgb(228, 37, 40),
            EngineKind::Cassandra => Color32::from_rgb(22, 152, 198),
            EngineKind::DynamoDb => Color32::from_rgb(46, 114, 255),
        }
    }
}

pub fn configure_studio_fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();

    for path in [
        r"C:\Windows\Fonts\SegUIVar.ttf",
        r"C:\Windows\Fonts\segoeui.ttf",
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("studio_ui".into(), Arc::new(FontData::from_owned(bytes)));
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "studio_ui".into());
            break;
        }
    }

    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\seguisym.ttf") {
        fonts
            .font_data
            .insert("studio_sym".into(), Arc::new(FontData::from_owned(bytes)));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .push("studio_sym".into());
    }

    for path in [
        r"C:\Windows\Fonts\CascadiaCode.ttf",
        r"C:\Windows\Fonts\CascadiaMono.ttf",
        r"C:\Windows\Fonts\consola.ttf",
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("studio_mono".into(), Arc::new(FontData::from_owned(bytes)));
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .insert(0, "studio_mono".into());
            break;
        }
    }

    ctx.set_fonts(fonts);
}

pub fn apply_studio_theme(ctx: &Context, dark_mode: bool) -> StudioPalette {
    let p = StudioPalette::for_mode(dark_mode);
    let mut visuals = if dark_mode {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.window_fill = p.card_bg;
    visuals.panel_fill = p.canvas_bg;
    visuals.faint_bg_color = p.subtle_bg;
    visuals.extreme_bg_color = p.editor_bg;
    visuals.override_text_color = Some(p.text_primary);
    visuals.selection.bg_fill = p.accent_soft;
    visuals.selection.stroke = Stroke::new(1.2_f32, p.accent);
    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.window_stroke = Stroke::new(1.5_f32, p.card_border_strong);

    let r = CornerRadius::same(7);
    visuals.widgets.noninteractive.bg_fill = p.card_bg;
    visuals.widgets.noninteractive.weak_bg_fill = p.subtle_bg;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.card_border);
    visuals.widgets.noninteractive.corner_radius = r;

    visuals.widgets.inactive.bg_fill = p.btn_bg;
    visuals.widgets.inactive.weak_bg_fill = p.btn_bg;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.2_f32, p.btn_border);
    visuals.widgets.inactive.corner_radius = r;

    visuals.widgets.hovered.bg_fill = p.btn_hover_bg;
    visuals.widgets.hovered.weak_bg_fill = p.btn_hover_bg;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.5_f32, p.accent);
    visuals.widgets.hovered.corner_radius = r;

    visuals.widgets.active.bg_fill = p.accent_soft;
    visuals.widgets.active.weak_bg_fill = p.accent_soft;
    visuals.widgets.active.bg_stroke = Stroke::new(1.5_f32, p.accent);
    visuals.widgets.active.corner_radius = r;

    let mut style = (*ctx.style()).clone();
    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(7.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.interact_size.y = 26.0;

    // Crisp, solid, easy-to-grab horizontal & vertical scrollbars everywhere
    let mut scroll = egui::style::ScrollStyle::solid();
    scroll.bar_width = 11.0;
    scroll.handle_min_length = 28.0;
    scroll.bar_inner_margin = 3.0;
    scroll.bar_outer_margin = 2.0;
    scroll.floating = false;
    scroll.foreground_color = true;
    style.spacing.scroll = scroll;
    style.text_styles.insert(
        TextStyle::Heading,
        egui::FontId::new(18.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Body,
        egui::FontId::new(13.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Button,
        egui::FontId::new(12.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        egui::FontId::new(11.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        egui::FontId::new(12.5, FontFamily::Monospace),
    );
    ctx.set_style(style);
    p
}

/// Elevated crisp bordered tile container (1.5px stroke, clear separation from canvas).
pub fn card_frame(p: &StudioPalette) -> egui::Frame {
    egui::Frame::NONE
        .fill(p.card_bg)
        .stroke(Stroke::new(1.5_f32, p.card_border_strong))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::same(12))
}

/// Secondary subtle bordered tile container.
pub fn tile_frame(p: &StudioPalette, accent_border: Option<Color32>) -> egui::Frame {
    egui::Frame::NONE
        .fill(p.card_bg)
        .stroke(Stroke::new(
            if accent_border.is_some() { 1.6_f32 } else { 1.2_f32 },
            accent_border.unwrap_or(p.card_border),
        ))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(10))
}

pub fn pill_badge(ui: &mut egui::Ui, text: &str, bg: Color32, fg: Color32) {
    egui::Frame::NONE
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, fg.gamma_multiply(0.45)))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(10.5).strong().color(fg));
        });
}

pub fn accent_button(ui: &mut egui::Ui, p: &StudioPalette, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(egui::RichText::new(label).strong().color(p.accent_text))
            .fill(p.accent_solid)
            .stroke(Stroke::new(1.0_f32, p.accent))
            .corner_radius(CornerRadius::same(7)),
    )
}

#[allow(dead_code)]
pub fn danger_button(ui: &mut egui::Ui, p: &StudioPalette, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(egui::RichText::new(label).strong().color(p.danger))
            .fill(p.danger_soft)
            .stroke(Stroke::new(1.2_f32, p.danger.gamma_multiply(0.6)))
            .corner_radius(CornerRadius::same(7)),
    )
}
