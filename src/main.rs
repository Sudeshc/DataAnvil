// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agg_builder;
mod app;
mod charts;
mod codegen;
mod connections;
mod db;
mod doc_viewer;
mod er_diagram;
mod export;
mod filter_bar;
mod icons;
mod models;
mod query_builder;
mod sql_editor;
mod theme;
mod vault;

use app::DataAnvilApp;
use egui::{IconData, ViewportBuilder};

fn build_app_icon() -> IconData {
    if let Ok(img) =
        image::load_from_memory_with_format(icons::APP_LOGO_PNG, image::ImageFormat::Png)
    {
        let rgba = img.to_rgba8();
        return IconData {
            width: rgba.width(),
            height: rgba.height(),
            rgba: rgba.into_raw(),
        };
    }
    IconData {
        rgba: vec![0; 32 * 32 * 4],
        width: 32,
        height: 32,
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("DataAnvil — Universal Database Studio")
            .with_inner_size([1400.0, 860.0])
            .with_min_inner_size([1024.0, 660.0])
            .with_icon(build_app_icon()),
        ..Default::default()
    };

    eframe::run_native(
        "DataAnvil",
        options,
        Box::new(|cc| Ok(Box::new(DataAnvilApp::new(cc)))),
    )
}
