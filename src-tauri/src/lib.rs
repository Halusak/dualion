mod checksum;
mod commands;
#[cfg(debug_assertions)]
mod devtools;
mod diskusage;
mod dupes;
mod error;
mod filter;
mod icons;
mod index;
mod jobs;
mod local;
#[cfg(target_os = "linux")]
mod linux;
mod location;
mod network;
mod remote;
mod remote_edit;
mod menu;
mod platform;
mod meta;
mod preview;
mod rename;
mod rules;
mod query;
mod ask;
mod search;
mod semantic;
mod tags;
mod thumbs;
mod util;
mod tcimport;
mod update;
mod vault;
mod viewer;
mod watcher;
#[cfg(windows)]
mod winshell;

pub(crate) use jobs::archive as archive_index;
mod arch;

use commands::AppState;
use std::collections::HashMap;
use std::sync::atomic::AtomicU64;
use std::sync::Arc;
use tauri::http::{Request, Response};
use tauri::{Emitter, Manager, RunEvent, UriSchemeResponder, WindowEvent};

fn query_px(req: &Request<Vec<u8>>) -> u32 {
    req.uri()
        .query()
        .and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("s=")))
        .and_then(|v| v.parse().ok())
        .unwrap_or(32)
}

fn respond(responder: UriSchemeResponder, body: Option<(Vec<u8>, &'static str)>) {
    let resp = match body {
        Some((bytes, mime)) => Response::builder()
            .status(200)
            .header("Content-Type", mime)
            .header("Cache-Control", "max-age=604800")
            .header("Access-Control-Allow-Origin", "*")
            .body(bytes),
        None => Response::builder().status(404).header("Access-Control-Allow-Origin", "*").body(Vec::new()),
    };
    responder.respond(resp.expect("valid response"));
}

/// Applies the platform backdrop: vibrancy on macOS, Mica on Windows 11.
fn apply_effects(app: &tauri::App) -> &'static str {
    use tauri::window::{Effect, EffectState, EffectsBuilder};
    let Some(win) = app.get_webview_window("main") else { return "none" };
    if cfg!(target_os = "macos") {
        let fx = EffectsBuilder::new().effect(Effect::Sidebar).state(EffectState::FollowsWindowActiveState).build();
        if win.set_effects(fx).is_ok() {
            return "vibrancy";
        }
    } else if cfg!(windows) && platform::os_build() >= 22000 {
        let fx = EffectsBuilder::new().effect(Effect::Mica).build();
        if win.set_effects(fx).is_ok() {
            return "mica";
        }
    }
    "none"
}

/// Detects if portable mode is active (a `data` folder or `portable.dat` file exists next to the executable).
fn detect_portable_dir() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let exe_dir = exe.parent()?;
    let data_dir = exe_dir.join("data");
    let marker = exe_dir.join("portable.dat");
    if data_dir.is_dir() || marker.is_file() {
        let _ = std::fs::create_dir_all(&data_dir);
        Some(data_dir)
    } else {
        None
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let portable_dir = detect_portable_dir();
    if let Some(ref p) = portable_dir {
        // Redirect WebView2 data folder on Windows so no browser cache/state leaks to the host machine.
        #[cfg(windows)]
        {
            let webview_dir = p.join("webview");
            let _ = std::fs::create_dir_all(&webview_dir);
            std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", webview_dir);
        }
    }

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .register_asynchronous_uri_scheme_protocol("thumb", |_ctx, req, responder| {
            let path = percent_encoding::percent_decode_str(req.uri().path().trim_start_matches('/'))
                .decode_utf8_lossy()
                .into_owned();
            let px = query_px(&req);
            let download = req.uri().query().is_some_and(|q| q.split('&').any(|kv| kv == "dl=1"));
            thumbs::spawn(move || {
                let t = thumbs::thumbnail_opts(std::path::Path::new(&path), px, download);
                respond(responder, t.map(|t| (t.bytes.clone(), t.mime)));
            });
        })
        .register_asynchronous_uri_scheme_protocol("icon", |_ctx, req, responder| {
            let key = icons::IconKey::parse(req.uri().path());
            let px = query_px(&req);
            std::thread::spawn(move || {
                let png = key.and_then(|k| icons::icon_png(k, px));
                // Linux icon themes also ship SVG icons.
                respond(responder, png.map(|p| (p.to_vec(), if p.starts_with(b"\x89PNG") { "image/png" } else { "image/svg+xml" })));
            });
        })
        .setup(move |app| {
            let handle = app.handle().clone();
            let (config_dir, data_dir, cache_dir) = if let Some(ref p) = portable_dir {
                let conf = p.join("config");
                let data = p.join("data");
                let cache = p.join("cache");
                let _ = std::fs::create_dir_all(&conf);
                let _ = std::fs::create_dir_all(&data);
                let _ = std::fs::create_dir_all(&cache);
                (conf, data, Some(cache))
            } else {
                (app.path().app_config_dir()?, app.path().app_data_dir()?, app.path().app_cache_dir().ok())
            };

            platform::set_data_dir(data_dir.clone());
            let notify = handle.clone();
            network::set_notify(move || {
                let _ = notify.emit("network-changed", ());
            });
            if let Some(cache) = cache_dir {
                thumbs::set_cache_dir(cache.join("thumbs"));
            }
            let remote = Arc::new(remote::Registry::default());
            let emitter = handle.clone();
            let sink: jobs::EventSink = Arc::new(move |name, payload| {
                let _ = emitter.emit(name, payload);
            });
            let jobs = jobs::JobManager::new(sink, remote.clone());
            let sites_dir = std::fs::read(config_dir.join("settings.json"))
                .ok()
                .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                .and_then(|v| v.get("sitesDir")?.as_str().map(str::to_string));
            let vault = Arc::new(vault::Vault::new(vault::vault_path(&handle, sites_dir.as_deref())?));
            let watcher = watcher::DirWatcher::new(handle.clone());
            let emitter = handle.clone();
            let index_sink: jobs::EventSink = Arc::new(move |name, payload| {
                let _ = emitter.emit(name, payload);
            });
            let index = index::IndexManager::new(data_dir.join("index.bin"), index_sink.clone());
            let rules = rules::RulesEngine::new(index_sink.clone());
            let semantic = semantic::SemanticEngine::new(data_dir.join("semantic.bin"), index_sink);
            let effects = apply_effects(app);

            // The window starts hidden and the UI shows it once rendered; never
            // leave the user without a window if the frontend fails to start.
            let fallback = handle.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(4));
                if let Some(w) = fallback.get_webview_window("main") {
                    if !w.is_visible().unwrap_or(true) {
                        let _ = w.show();
                    }
                }
            });

            let keep = remote.clone();
            std::thread::Builder::new()
                .name("remote-keepalive".into())
                .spawn(move || loop {
                    std::thread::sleep(std::time::Duration::from_secs(30));
                    keep.keepalive();
                })?;

            #[cfg(target_os = "macos")]
            platform::watch_side_buttons(handle.clone());
            #[cfg(debug_assertions)]
            devtools::start(handle.clone());

            app.manage(AppState {
                remote,
                jobs,
                vault,
                watcher,
                index,
                rules,
                semantic,
                ops: parking_lot::Mutex::new(HashMap::new()),
                next_op: AtomicU64::new(1),
                config_dir,
                effects,
            });
            Ok(())
        })
        .on_menu_event(|app, event| {
            let _ = app.emit("menu", event.id().0.as_str());
        })
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            // The Operations window goes away with the main window.
            if let WindowEvent::Destroyed = event {
                if let Some(w) = window.get_webview_window("jobs") {
                    let _ = w.destroy();
                }
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<AppState>();
                if state.jobs.active_count() > 0 {
                    api.prevent_close();
                    let _ = window.emit("close-requested", ());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::set_menu,
            commands::drag_out,
            commands::clipboard_text,
            commands::clipboard_files,
            commands::clipboard_set_files,
            commands::clipboard_clear,
            commands::shell_menu,
            commands::open_with_apps,
            commands::network_connect,
            commands::store_load,
            commands::store_save,
            commands::watch_dirs,
            commands::cancel_op,
            commands::app_exit,
            commands::active_jobs,
            commands::open_path,
            commands::reveal_path,
            commands::open_url,
            commands::qr_svg,
            commands::open_terminal,
            commands::edit_file,
            commands::open_with,
            commands::quick_look,
            commands::show_properties,
            commands::list_dir,
            commands::volumes,
            commands::system_dark,
            commands::check_update,
            commands::set_attrs,
            commands::space,
            commands::dir_size,
            commands::resolve_path,
            commands::complete_path,
            commands::make_dir,
            commands::create_file,
            commands::rename_item,
            commands::batch_rename,
            commands::create_link,
            commands::write_text_file,
            commands::materialize,
            commands::job_enqueue,
            commands::jobs_list,
            commands::job_pause,
            commands::job_cancel,
            commands::job_answer,
            commands::job_start_now,
            commands::job_move,
            commands::jobs_clear_finished,
            commands::job_set_queue,
            commands::open_jobs_window,
            commands::search_start,
            commands::viewer_probe,
            commands::viewer_read_text,
            commands::viewer_read_bytes,
            commands::preview_sheet,
            commands::preview_document,
            commands::preview_slides,
            commands::file_meta,
            commands::job_plan,
            commands::archive_password,
            commands::archive_check,
            commands::archive_open_nested,
            commands::archive_kind,
            commands::mount_image,
            commands::du_scan,
            commands::du_tree,
            commands::dupes_start,
            commands::semantic_configure,
            commands::semantic_status,
            commands::semantic_search,
            commands::semantic_ask,
            commands::semantic_rebuild,
            commands::semantic_pull,
            commands::rules_configure,
            commands::rules_check,
            commands::rules_run,
            commands::rules_log,
            commands::undo_apply,
            commands::trash_item,
            commands::index_configure,
            commands::index_status,
            commands::index_defaults,
            commands::index_rescan,
            commands::index_search,
            commands::query_check,
            commands::query_filter,
            commands::checksum_start,
            commands::icon_png,
            commands::vault_status,
            commands::vault_unlock,
            commands::vault_lock,
            commands::vault_set_master,
            commands::vault_set_dir,
            commands::vault_dir,
            commands::sites_import_tc,
            commands::sites_list,
            commands::site_save,
            commands::site_delete,
            commands::remote_connect,
            commands::remote_sources,
            commands::remote_open_source,
            commands::remote_test,
            commands::remote_disconnect,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Dualion");

    app.run(|handle, event| {
        if let RunEvent::Exit = event {
            if let Some(state) = handle.try_state::<AppState>() {
                state.index.save();
            }
        }
        if let RunEvent::ExitRequested { api, code, .. } = event {
            // Cmd+Q / last window closed while files are still being copied.
            if code.is_none() {
                if let Some(state) = handle.try_state::<AppState>() {
                    if state.jobs.active_count() > 0 {
                        api.prevent_exit();
                        let _ = handle.emit("close-requested", ());
                    }
                }
            }
        }
    });
}
