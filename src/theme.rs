// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::models::{EngineKind, EnvironmentTag};
use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, Margin, Stroke,
    TextStyle, Visuals,
};
use std::sync::Arc;

#[derive(Debug, Clone, Copy)]
pub struct StudioPalette {
    pub canvas_bg: Color32,
    pub sidebar_bg: Color32,
    pub editor_bg: Color32,
    pub card_bg: Color32,
    pub card_hover_bg: Color32,
    pub card_border: Color32,
    pub subtle_bg: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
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
            canvas_bg: Color32::from_rgb(22, 24, 29),
            sidebar_bg: Color32::from_rgb(28, 31, 38),
            editor_bg: Color32::from_rgb(18, 20, 25),
            card_bg: Color32::from_rgb(34, 37, 46),
            card_hover_bg: Color32::from_rgb(44, 48, 59),
            card_border: Color32::from_rgb(54, 59, 72),
            subtle_bg: Color32::from_rgb(29, 32, 40),
            text_primary: Color32::from_rgb(241, 244, 249),
            text_secondary: Color32::from_rgb(186, 194, 210),
            text_muted: Color32::from_rgb(126, 134, 152),
            accent: Color32::from_rgb(96, 196, 255),
            accent_text: Color32::from_rgb(10, 20, 30),
            accent_soft: Color32::from_rgba_unmultiplied(96, 196, 255, 30),
            success: Color32::from_rgb(92, 214, 141),
            success_soft: Color32::from_rgba_unmultiplied(92, 214, 141, 28),
            warning: Color32::from_rgb(255, 196, 77),
            warning_soft: Color32::from_rgba_unmultiplied(255, 196, 77, 28),
            danger: Color32::from_rgb(255, 118, 134),
            danger_soft: Color32::from_rgba_unmultiplied(255, 118, 134, 30),
            purple: Color32::from_rgb(188, 148, 255),
            purple_soft: Color32::from_rgba_unmultiplied(188, 148, 255, 28),
            teal: Color32::from_rgb(78, 212, 198),
            gold: Color32::from_rgb(255, 214, 102),
            syn_keyword: Color32::from_rgb(112, 184, 255),
            syn_function: Color32::from_rgb(220, 205, 130),
            syn_string: Color32::from_rgb(152, 224, 142),
            syn_number: Color32::from_rgb(255, 176, 120),
            syn_comment: Color32::from_rgb(110, 122, 140),
            syn_ident: Color32::from_rgb(232, 236, 244),
            syn_operator: Color32::from_rgb(176, 150, 255),
        }
    }

    pub fn light() -> Self {
        Self {
            canvas_bg: Color32::from_rgb(244, 246, 250),
            sidebar_bg: Color32::from_rgb(237, 240, 246),
            editor_bg: Color32::from_rgb(255, 255, 255),
            card_bg: Color32::from_rgb(255, 255, 255),
            card_hover_bg: Color32::from_rgb(245, 248, 254),
            card_border: Color32::from_rgb(218, 224, 234),
            subtle_bg: Color32::from_rgb(241, 244, 249),
            text_primary: Color32::from_rgb(22, 26, 34),
            text_secondary: Color32::from_rgb(76, 84, 99),
            text_muted: Color32::from_rgb(122, 131, 148),
            accent: Color32::from_rgb(0, 103, 192),
            accent_text: Color32::WHITE,
            accent_soft: Color32::from_rgba_unmultiplied(0, 103, 192, 24),
            success: Color32::from_rgb(16, 130, 68),
            success_soft: Color32::from_rgba_unmultiplied(16, 130, 68, 22),
            warning: Color32::from_rgb(178, 104, 0),
            warning_soft: Color32::from_rgba_unmultiplied(178, 104, 0, 22),
            danger: Color32::from_rgb(198, 40, 40),
            danger_soft: Color32::from_rgba_unmultiplied(198, 40, 40, 22),
            purple: Color32::from_rgb(112, 68, 192),
            purple_soft: Color32::from_rgba_unmultiplied(112, 68, 192, 22),
            teal: Color32::from_rgb(0, 132, 122),
            gold: Color32::from_rgb(176, 124, 0),
            syn_keyword: Color32::from_rgb(0, 92, 197),
            syn_function: Color32::from_rgb(121, 74, 184),
            syn_string: Color32::from_rgb(22, 128, 56),
            syn_number: Color32::from_rgb(186, 84, 0),
            syn_comment: Color32::from_rgb(126, 136, 150),
            syn_ident: Color32::from_rgb(26, 31, 41),
            syn_operator: Color32::from_rgb(154, 48, 126),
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
            EngineKind::Sqlite => self.teal,
            EngineKind::Postgres => self.accent,
            EngineKind::MySql => self.warning,
            EngineKind::MsSql => self.purple,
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
    visuals.selection.stroke = Stroke::new(1.0_f32, p.accent);
    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.window_stroke = Stroke::new(1.0_f32, p.card_border);

    let r = CornerRadius::same(6);
    visuals.widgets.noninteractive.bg_fill = p.card_bg;
    visuals.widgets.noninteractive.weak_bg_fill = p.subtle_bg;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.card_border);
    visuals.widgets.noninteractive.corner_radius = r;

    visuals.widgets.inactive.bg_fill = p.card_bg;
    visuals.widgets.inactive.weak_bg_fill = p.card_bg;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.card_border);
    visuals.widgets.inactive.corner_radius = r;

    visuals.widgets.hovered.bg_fill = p.card_hover_bg;
    visuals.widgets.hovered.weak_bg_fill = p.card_hover_bg;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.hovered.corner_radius = r;

    visuals.widgets.active.bg_fill = p.accent_soft;
    visuals.widgets.active.weak_bg_fill = p.accent_soft;
    visuals.widgets.active.bg_stroke = Stroke::new(1.2_f32, p.accent);
    visuals.widgets.active.corner_radius = r;

    let mut style = (*ctx.style()).clone();
    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(7.0, 5.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.interact_size.y = 26.0;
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

pub fn card_frame(p: &StudioPalette) -> egui::Frame {
    egui::Frame::NONE
        .fill(p.card_bg)
        .stroke(Stroke::new(1.0_f32, p.card_border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(12))
}

pub fn pill_badge(ui: &mut egui::Ui, text: &str, bg: Color32, fg: Color32) {
    egui::Frame::NONE
        .fill(bg)
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(11.0).strong().color(fg));
        });
}

pub fn accent_button(ui: &mut egui::Ui, p: &StudioPalette, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(egui::RichText::new(label).strong().color(p.accent_text))
            .fill(p.accent)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(6)),
    )
}

pub fn danger_button(ui: &mut egui::Ui, p: &StudioPalette, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(egui::RichText::new(label).color(p.danger))
            .fill(p.danger_soft)
            .stroke(Stroke::new(1.0_f32, p.danger.gamma_multiply(0.5)))
            .corner_radius(CornerRadius::same(6)),
    )
}
