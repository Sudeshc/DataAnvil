// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod charts;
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
    let size = 32usize;
    let mut rgba = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let idx = (y * size + x) * 4;
            let dx = (x as f32 - 15.5).abs();
            let dy = (y as f32 - 15.5).abs();
            let in_tile = dx <= 14.0
                && dy <= 14.0
                && !(dx > 11.0 && dy > 11.0 && (dx - 11.0).hypot(dy - 11.0) > 3.0);
            if !in_tile {
                rgba[idx..idx + 4].copy_from_slice(&[0, 0, 0, 0]);
                continue;
            }

            // Deep studio slate-to-cyan gradient tile
            let r = (18 + y / 2) as u8;
            let g = (110 + y * 3) as u8;
            let b = (205 + y) as u8;

            // Stylized 3-ring database cylinder icon
            let in_col = (9..=22).contains(&x);
            let on_cylinder = (in_col && matches!(y, 8 | 11 | 16 | 21 | 24))
                || ((8..=24).contains(&y) && (x == 9 || x == 22));

            if on_cylinder {
                rgba[idx..idx + 4].copy_from_slice(&[245, 250, 255, 255]);
            } else {
                rgba[idx..idx + 4].copy_from_slice(&[r, g, b, 255]);
            }
        }
    }
    IconData {
        rgba,
        width: size as u32,
        height: size as u32,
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
