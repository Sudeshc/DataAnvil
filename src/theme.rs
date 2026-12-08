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
            chrome_bg: Color32::from_rgb(18, 23, 33),
            sidebar_bg: Color32::from_rgb(20, 26, 37),
            editor_bg: Color32::from_rgb(14, 19, 28),
            card_bg: Color32::from_rgb(25, 32, 45),
            card_hover_bg: Color32::from_rgb(35, 45, 62),
            card_border: Color32::from_rgb(42, 53, 72),
            card_border_strong: Color32::from_rgb(60, 76, 102),
            btn_bg: Color32::from_rgb(31, 40, 56),
            btn_hover_bg: Color32::from_rgb(45, 58, 82),
            btn_border: Color32::from_rgb(54, 69, 94),
            grid_line: Color32::from_rgb(37, 47, 64),
            subtle_bg: Color32::from_rgb(19, 25, 36),
            text_primary: Color32::from_rgb(248, 250, 252),
            text_secondary: Color32::from_rgb(219, 228, 240),
            text_muted: Color32::from_rgb(162, 178, 200),
            accent: Color32::from_rgb(56, 189, 248),
            accent_solid: Color32::from_rgb(2, 132, 199),
            accent_text: Color32::WHITE,
            accent_soft: Color32::from_rgba_unmultiplied(56, 189, 248, 32),
            success: Color32::from_rgb(52, 211, 153),
            success_soft: Color32::from_rgba_unmultiplied(52, 211, 153, 28),
            warning: Color32::from_rgb(251, 191, 36),
            warning_soft: Color32::from_rgba_unmultiplied(251, 191, 36, 28),
            danger: Color32::from_rgb(248, 113, 113),
            danger_soft: Color32::from_rgba_unmultiplied(248, 113, 113, 30),
            purple: Color32::from_rgb(167, 139, 250),
            purple_soft: Color32::from_rgba_unmultiplied(167, 139, 250, 30),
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
            canvas_bg: Color32::from_rgb(241, 245, 249),
            chrome_bg: Color32::from_rgb(233, 238, 245),
            sidebar_bg: Color32::from_rgb(248, 250, 252),
            editor_bg: Color32::from_rgb(255, 255, 255),
            card_bg: Color32::from_rgb(255, 255, 255),
            card_hover_bg: Color32::from_rgb(241, 245, 249),
            card_border: Color32::from_rgb(214, 222, 234),
            card_border_strong: Color32::from_rgb(176, 190, 208),
            btn_bg: Color32::from_rgb(238, 243, 249),
            btn_hover_bg: Color32::from_rgb(220, 232, 246),
            btn_border: Color32::from_rgb(194, 206, 222),
            grid_line: Color32::from_rgb(226, 232, 240),
            subtle_bg: Color32::from_rgb(244, 247, 251),
            text_primary: Color32::from_rgb(15, 23, 42),
            text_secondary: Color32::from_rgb(36, 48, 66),
            text_muted: Color32::from_rgb(78, 94, 116),
            accent: Color32::from_rgb(2, 132, 199),
            accent_solid: Color32::from_rgb(3, 105, 161),
            accent_text: Color32::WHITE,
            accent_soft: Color32::from_rgba_unmultiplied(2, 132, 199, 24),
            success: Color32::from_rgb(5, 150, 105),
            success_soft: Color32::from_rgba_unmultiplied(5, 150, 105, 22),
            warning: Color32::from_rgb(180, 83, 9),
            warning_soft: Color32::from_rgba_unmultiplied(180, 83, 9, 22),
            danger: Color32::from_rgb(220, 38, 38),
            danger_soft: Color32::from_rgba_unmultiplied(220, 38, 38, 20),
            purple: Color32::from_rgb(124, 58, 237),
            purple_soft: Color32::from_rgba_unmultiplied(124, 58, 237, 20),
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

fn read_valid_single_font(path: &str) -> Option<Vec<u8>> {
    let bytes = std::fs::read(path).ok()?;
    // Ensure single-face TrueType (00 01 00 00 / "true") or OpenType ("OTTO") font, avoiding .ttc collections
    if bytes.len() >= 12
        && (bytes[..4] == [0x00, 0x01, 0x00, 0x00]
            || &bytes[..4] == b"OTTO"
            || &bytes[..4] == b"true")
    {
        Some(bytes)
    } else {
        None
    }
}

pub fn configure_studio_fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();

    // Cross-platform UI proportional font discovery (prefer non-variable static outlines first for razor-sharp hinting)
    for path in [
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\SegUIVar.ttf",
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/System/Library/Fonts/SFNS.ttf",
        "/usr/share/fonts/truetype/inter/Inter-Regular.ttf",
        "/usr/share/fonts/truetype/ubuntu/Ubuntu-R.ttf",
        "/usr/share/fonts/opentype/cantarell/Cantarell-Regular.otf",
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ] {
        if let Some(bytes) = read_valid_single_font(path) {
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

    // Cross-platform Unicode symbol fallback
    for sym_path in [
        r"C:\Windows\Fonts\seguisym.ttf",
        "/System/Library/Fonts/Apple Symbols.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ] {
        if let Some(bytes) = read_valid_single_font(sym_path) {
            fonts
                .font_data
                .insert("studio_sym".into(), Arc::new(FontData::from_owned(bytes)));
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .push("studio_sym".into());
            break;
        }
    }

    // Cross-platform crisp code / monospace font discovery (prefer static hinted outlines)
    for path in [
        r"C:\Windows\Fonts\consola.ttf",
        r"C:\Windows\Fonts\CascadiaMono.ttf",
        r"C:\Windows\Fonts\CascadiaCode.ttf",
        "/Library/Fonts/SF-Mono-Regular.otf",
        "/System/Library/Fonts/Monaco.ttf",
        "/System/Library/Fonts/SFNSMono.ttf",
        "/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-Regular.ttf",
        "/usr/share/fonts/truetype/firacode/FiraCode-Regular.ttf",
        "/usr/share/fonts/truetype/ubuntu/UbuntuMono-R.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
    ] {
        if let Some(bytes) = read_valid_single_font(path) {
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
    visuals.selection.stroke = Stroke::new(1.0_f32, p.accent);
    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.window_stroke = Stroke::new(1.0_f32, p.card_border_strong);

    // Modern Studio Unified widget styling: subtle 1px hairlines, zero boxy button clutter
    let r = CornerRadius::same(6);
    visuals.widgets.noninteractive.bg_fill = p.card_bg;
    visuals.widgets.noninteractive.weak_bg_fill = p.subtle_bg;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.card_border);
    visuals.widgets.noninteractive.corner_radius = r;

    visuals.widgets.inactive.bg_fill = p.editor_bg;
    visuals.widgets.inactive.weak_bg_fill = p.btn_bg;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.card_border);
    visuals.widgets.inactive.corner_radius = r;

    visuals.widgets.hovered.bg_fill = p.btn_hover_bg;
    visuals.widgets.hovered.weak_bg_fill = p.btn_hover_bg;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.hovered.corner_radius = r;

    visuals.widgets.active.bg_fill = p.accent_soft;
    visuals.widgets.active.weak_bg_fill = p.accent_soft;
    visuals.widgets.active.bg_stroke = Stroke::new(1.2_f32, p.accent);
    visuals.widgets.active.corner_radius = r;

    let mut style = (*ctx.style()).clone();
    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(7.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.interact_size.y = 27.0;

    // Crisp, solid, easy-to-grab horizontal & vertical scrollbars everywhere
    let mut scroll = egui::style::ScrollStyle::solid();
    scroll.bar_width = 10.0;
    scroll.handle_min_length = 28.0;
    scroll.bar_inner_margin = 2.0;
    scroll.bar_outer_margin = 2.0;
    scroll.floating = false;
    scroll.foreground_color = true;
    style.spacing.scroll = scroll;
    style.text_styles.insert(
        TextStyle::Heading,
        egui::FontId::new(19.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Body,
        egui::FontId::new(13.8, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Button,
        egui::FontId::new(13.2, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        egui::FontId::new(12.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        egui::FontId::new(13.2, FontFamily::Monospace),
    );
    ctx.set_style(style);
    p
}

/// Elevated subtle bordered tile container (1px clean separation from canvas).
pub fn card_frame(p: &StudioPalette) -> egui::Frame {
    egui::Frame::NONE
        .fill(p.card_bg)
        .stroke(Stroke::new(1.0_f32, p.card_border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(11))
}

/// Secondary subtle bordered tile container.
pub fn tile_frame(p: &StudioPalette, accent_border: Option<Color32>) -> egui::Frame {
    egui::Frame::NONE
        .fill(p.card_bg)
        .stroke(Stroke::new(
            if accent_border.is_some() { 1.2_f32 } else { 1.0_f32 },
            accent_border.unwrap_or(p.card_border),
        ))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::same(9))
}

pub fn pill_badge(ui: &mut egui::Ui, text: &str, bg: Color32, fg: Color32) {
    egui::Frame::NONE
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, fg.gamma_multiply(0.35)))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(11.3).strong().color(fg));
        });
}

/// Modern Studio 3T / DataGrip borderless underline subtab button.
pub fn underline_tab(
    ui: &mut egui::Ui,
    p: &StudioPalette,
    label: &str,
    active: bool,
) -> egui::Response {
    let text_col = if active { p.accent } else { p.text_secondary };
    let font_id = egui::FontId::new(13.0, FontFamily::Proportional);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font_id.clone(), text_col);
    let desired = egui::vec2(galley.size().x + 20.0, 30.0);
    let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        if resp.hovered() && !active {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(5), p.card_hover_bg);
        } else if active {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(5), p.accent_soft);
        }
        let final_col = if active {
            p.accent
        } else if resp.hovered() {
            p.text_primary
        } else {
            p.text_secondary
        };
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            font_id,
            final_col,
        );
        if active {
            let bar = egui::Rect::from_min_max(
                egui::pos2(rect.left() + 5.0, rect.bottom() - 2.5),
                egui::pos2(rect.right() - 5.0, rect.bottom()),
            );
            ui.painter()
                .rect_filled(bar, CornerRadius::same(1), p.accent);
        }
    }
    resp
}

/// Clean flat/ghost toolbar button (zero border clutter when inactive).
pub fn ghost_button(
    ui: &mut egui::Ui,
    p: &StudioPalette,
    label: &str,
    active: bool,
) -> egui::Response {
    let fg = if active { p.accent } else { p.text_secondary };
    let fill = if active {
        p.accent_soft
    } else {
        Color32::TRANSPARENT
    };
    let stroke = if active {
        Stroke::new(1.0_f32, p.accent.gamma_multiply(0.55))
    } else {
        Stroke::NONE
    };
    ui.add(
        egui::Button::new(egui::RichText::new(label).size(12.8).strong().color(fg))
            .fill(fill)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(6)),
    )
}

/// Studio 3T / VS Code segmented mode switcher capsule (e.g. `Table | Tree | JSON | Record`).
pub fn segmented_pill<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    p: &StudioPalette,
    current: &mut T,
    options: &[(T, &str)],
) -> bool {
    let mut changed = false;
    egui::Frame::NONE
        .fill(p.subtle_bg)
        .stroke(Stroke::new(1.0_f32, p.card_border))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(2))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let rtl = ui.layout().main_dir() == egui::Direction::RightToLeft;
            let ordered: Vec<(T, &str)> = if rtl {
                options.iter().copied().rev().collect()
            } else {
                options.to_vec()
            };
            for (val, label) in ordered {
                let is_sel = *current == val;
                let btn = egui::Button::new(
                    egui::RichText::new(label)
                        .size(12.2)
                        .strong()
                        .color(if is_sel { p.accent_text } else { p.text_secondary }),
                )
                .fill(if is_sel {
                    p.accent_solid
                } else {
                    Color32::TRANSPARENT
                })
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius::same(4));
                if ui.add(btn).clicked() && !is_sel {
                    *current = val;
                    changed = true;
                }
            }
        });
    changed
}

pub fn accent_button(ui: &mut egui::Ui, p: &StudioPalette, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(egui::RichText::new(label).strong().color(p.accent_text))
            .fill(p.accent_solid)
            .stroke(Stroke::new(1.0_f32, p.accent))
            .corner_radius(CornerRadius::same(6)),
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
