#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(clippy::type_complexity)]

mod app_state;
mod dialogs;
mod i18n;
mod panels;
mod runtime;
mod toast;
mod tray;
mod workspace;

use gpui_kit::component::{ThemeMode, TitleBar};
use gpui_kit::*;
use tracing_subscriber::EnvFilter;

use crate::app_state::{AppServices, apply_theme_mode};
use crate::panels::bucket_browser::{ClearSelectionOrFilter, FocusFilter, RefreshTree};
use crate::workspace::{CloseActiveTab, S3Workspace};

use std::io::Write as _;

fn install_crash_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Ok(dir) = s3fast_core::AppConfig::app_data_dir() {
            let _ = std::fs::create_dir_all(&dir);
            let log_path = dir.join("crash.log");
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(log_path)
            {
                let ts = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
                let bt = std::backtrace::Backtrace::force_capture();
                let _ = writeln!(file, "=== [{ts}] PANIC ===\n{info}\n{bt}\n");
            }
        }
        prev(info);
    }));
}

fn main() {
    install_crash_hook();

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("info,gpui::text_system=error")),
        )
        .init();

    s3fast_core::updater::cleanup_previous_binary();

    let is_updated_relaunch = std::env::args().any(|a| a == "--updated");
    if is_updated_relaunch {
        std::thread::sleep(std::time::Duration::from_millis(450));
    } else if tray::focus_existing_instance() {
        return;
    }

    let services = AppServices::initialize();
    i18n::set_language(services.session_snapshot().language);
    let services_for_exit = services.clone();
    tray::start_tray(services.transfers.clone());

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            let theme_mode = if services.session_snapshot().dark_mode {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            };
            apply_theme_mode(theme_mode, None, cx);
            cx.bind_keys([
                KeyBinding::new("ctrl-w", CloseActiveTab, None),
                KeyBinding::new("cmd-w", CloseActiveTab, None),
                KeyBinding::new("f5", RefreshTree, None),
                KeyBinding::new("ctrl-r", RefreshTree, None),
                KeyBinding::new("cmd-r", RefreshTree, None),
                KeyBinding::new("ctrl-f", FocusFilter, None),
                KeyBinding::new("cmd-f", FocusFilter, None),
                KeyBinding::new("escape", ClearSelectionOrFilter, None),
            ]);

            let services_quit = services.clone();
            cx.on_app_quit(move |_| {
                let services_quit = services_quit.clone();
                async move {
                    services_quit.transfers.flush_persistence();
                    services_quit.flush_session();
                    tray::shutdown_tray();
                }
            })
            .detach();

            let window_options = WindowOptions {
                window_bounds: Some(WindowBounds::Maximized(Bounds::centered(
                    None,
                    size(px(1380.), px(860.)),
                    cx,
                ))),
                titlebar: Some(TitlebarOptions {
                    title: Some(i18n::strings().app_window_title.into()),
                    ..TitleBar::title_bar_options()
                }),
                ..TitleBar::window_options()
            };

            let services = services.clone();
            gpui_kit::open_window(window_options, cx, move |window, cx| {
                tray::register_main_window(window);
                let services_close = services.clone();
                window.on_window_should_close(cx, move |window, cx| {
                    let keep_in_tray = !tray::is_quit_requested()
                        && tray::is_tray_supported()
                        && services_close.session_snapshot().minimize_to_tray;
                    services_close.transfers.flush_persistence();
                    services_close.flush_session();
                    if keep_in_tray {
                        tray::hide_main_window(window);
                        return false;
                    }
                    cx.quit();
                    true
                });
                cx.new(|cx| S3Workspace::new(services, window, cx))
            })
            .detach_and_log_err(cx);
        });

    services_for_exit.transfers.flush_persistence();
    services_for_exit.flush_session();
    tray::shutdown_tray();
}
