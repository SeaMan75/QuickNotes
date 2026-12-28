#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod db;
mod highlighter;
mod hotkey;

use app::NotesApp;
use db::Database;
use eframe::egui;
use std::sync::mpsc;
use tray_icon::{
    TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem},
};

fn create_tray_icon() -> tray_icon::Icon {
    let width = 16;
    let height = 16;
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let border = x == 0 || y == 0 || x == width - 1 || y == height - 1;
            if border {
                rgba.extend_from_slice(&[40, 120, 220, 255]);
            } else if (4..12).contains(&x) && (y == 4 || y == 8 || y == 11) {
                rgba.extend_from_slice(&[255, 255, 255, 255]);
            } else {
                rgba.extend_from_slice(&[30, 41, 59, 255]);
            }
        }
    }
    tray_icon::Icon::from_rgba(rgba, width, height).expect("Failed to create tray icon")
}

fn main() -> eframe::Result<()> {
    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            let _ = std::env::set_current_dir(exe_dir);
        }
    }

    let db = Database::open("quick_notes.db").expect("Failed to open SQLite database");
    let initial_settings = db.load_settings();

    let (tx, rx) = mpsc::channel::<hotkey::AppSignal>();

    let hotkey_ctrl = hotkey::start_global_hotkey_listener(
        initial_settings.hotkey_mods,
        initial_settings.hotkey_vk,
        tx.clone(),
    );

    let tray_menu = Menu::new();
    let show_item = MenuItem::new("Открыть / Скрыть", true, None);
    let quit_item = MenuItem::new("Выход", true, None);
    let show_id = show_item.id().clone();
    let quit_id = quit_item.id().clone();
    let _ = tray_menu.append(&show_item);
    let _ = tray_menu.append(&quit_item);

    let _tray = TrayIconBuilder::new()
        .with_menu(Box::new(tray_menu))
        .with_tooltip("QuickNotes")
        .with_icon(create_tray_icon())
        .build()
        .expect("Failed to build tray icon");

    let egui_ctx_holder = std::sync::Arc::new(std::sync::OnceLock::<egui::Context>::new());
    let egui_ctx_for_menu = std::sync::Arc::clone(&egui_ctx_holder);

    let tx_menu = tx.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        if event.id == show_id {
            hotkey::toggle_window_native();
            let _ = tx_menu.send(hotkey::AppSignal::ToggleVisibility);
        } else if event.id == quit_id {
            hotkey::wake_window_native();
            let _ = tx_menu.send(hotkey::AppSignal::Quit);
            if let Some(ctx) = egui_ctx_for_menu.get() {
                ctx.request_repaint();
            }
            std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(800));
                std::process::exit(0);
            });
        }
    }));

    let tx_tray = tx.clone();
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: tray_icon::MouseButton::Left,
            button_state: tray_icon::MouseButtonState::Up,
            ..
        } = event
        {
            hotkey::toggle_window_native();
            let _ = tx_tray.send(hotkey::AppSignal::ToggleVisibility);
        }
    }));

    let width = initial_settings
        .window_width
        .filter(|&w| w >= 640.0)
        .unwrap_or(980.0);
    let height = initial_settings
        .window_height
        .filter(|&h| h >= 360.0)
        .unwrap_or(580.0);

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([width, height])
        .with_min_inner_size([640.0, 360.0])
        .with_title(hotkey::WINDOW_TITLE);

    if let (Some(x), Some(y)) = (initial_settings.window_x, initial_settings.window_y) {
        if x >= -20.0 && y >= -20.0 {
            viewport = viewport.with_position([x, y]);
        }
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        hotkey::WINDOW_TITLE,
        options,
        Box::new(move |cc| {
            let _ = egui_ctx_holder.set(cc.egui_ctx.clone());
            setup_fonts(&cc.egui_ctx);
            setup_dark_gray_theme(&cc.egui_ctx);
            Ok(Box::new(NotesApp::new(
                db,
                rx,
                hotkey_ctrl,
                cc.egui_ctx.clone(),
            )))
        }),
    )
}

fn setup_dark_gray_theme(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);

    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = egui::Color32::from_rgb(33, 36, 42);
    visuals.panel_fill = egui::Color32::from_rgb(33, 36, 42);
    visuals.extreme_bg_color = egui::Color32::from_rgb(44, 48, 56);
    visuals.faint_bg_color = egui::Color32::from_rgb(40, 44, 52);
    visuals.override_text_color = Some(egui::Color32::from_rgb(222, 226, 234));

    visuals.widgets.noninteractive.bg_fill = egui::Color32::from_rgb(33, 36, 42);
    visuals.widgets.noninteractive.fg_stroke =
        egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(205, 212, 222));

    visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(48, 53, 62);
    visuals.widgets.inactive.fg_stroke =
        egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(220, 225, 233));

    visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(60, 66, 78);
    visuals.widgets.hovered.fg_stroke =
        egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(245, 248, 255));

    visuals.widgets.active.bg_fill = egui::Color32::from_rgb(55, 95, 150);
    visuals.widgets.active.fg_stroke =
        egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(255, 255, 255));

    visuals.selection.bg_fill = egui::Color32::from_rgb(52, 88, 138);
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(130, 195, 255));

    ctx.set_visuals(visuals);
}

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    if let Ok(font_data) = std::fs::read("C:\\Windows\\Fonts\\segoeui.ttf") {
        fonts.font_data.insert(
            "segoe".to_owned(),
            std::sync::Arc::new(egui::FontData::from_owned(font_data)),
        );
        fonts
            .families
            .get_mut(&egui::FontFamily::Proportional)
            .unwrap()
            .insert(0, "segoe".to_owned());
    }
    if let Ok(mono_data) = std::fs::read("C:\\Windows\\Fonts\\consola.ttf") {
        fonts.font_data.insert(
            "consolas".to_owned(),
            std::sync::Arc::new(egui::FontData::from_owned(mono_data)),
        );
        fonts
            .families
            .get_mut(&egui::FontFamily::Monospace)
            .unwrap()
            .insert(0, "consolas".to_owned());
    }
    ctx.set_fonts(fonts);
}
