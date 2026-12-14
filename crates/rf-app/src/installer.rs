//! Per-user installation lifecycle and first-run file-manager setup.

use std::path::Path;
use std::time::Duration;

use velopack::VelopackApp;

/// AppUserModelID used for taskbar grouping and notifications.
pub const APP_ID: &str = "DashRoot.App";

/// A portable copy gets its own taskbar group; installed copies use the registered ID.
pub fn window_app_id() -> &'static str {
    if rf_win::portable::data_dir().is_some() { "DashRoot.App.Portable" } else { APP_ID }
}

/// Handle installer lifecycle events only. App startup never checks, downloads, or applies a new application version.
pub fn startup() {
    VelopackApp::build()
        .set_auto_apply_on_startup(false)
        .on_after_install_fast_callback(|_| {
            after_install();
            dialogs_on_by_default();
        })
        .on_before_uninstall_fast_callback(|_| before_uninstall())
        .run();
}

/// Registrations enabled by the user follow this installation path.
fn after_install() {
    let Ok(me) = std::env::current_exe().map(|e| rf_win::package::launch_path(&e)) else { return };
    if rf_win::default_fm::is_enabled(rf_win::default_fm::CLASSES) {
        let _ = rf_win::default_fm::enable(&me.display().to_string(), rf_win::default_fm::CLASSES);
    }
    if rf_win::dialogs::starts_with_windows() {
        let _ = rf_win::dialogs::set_start_with_windows(&me, true);
    }
    if rf_win::dialogs::starts_with_windows_as("DirectLook") {
        let _ = rf_win::dialogs::set_start_with_windows_as("DirectLook", &me.with_file_name("directlook.exe"), &["--background"], true);
    }
    let _ = crate::dialog_registration(crate::DialogReg::Follow);
    if let Some(icon) = crate::settings::Settings::load().app_icon {
        rf_win::shell::ensure_com();
        rf_win::app_icon::apply(Some(&icon));
    }
}

/// A fresh install enables DashRoot's Open/Save dialogs for the current user. Existing choices are left alone.
fn dialogs_on_by_default() {
    if !rf_win::dialog_reg::is_enabled(rf_win::dialog_reg::CLASSES) {
        let _ = crate::dialog_registration(crate::DialogReg::Enable);
    }
}

/// Undo integrations owned by the uninstaller and stop helper processes before files are removed.
fn before_uninstall() {
    let classes = rf_win::default_fm::CLASSES;
    if rf_win::default_fm::is_enabled(classes) {
        let _ = rf_win::default_fm::disable(classes);
    }
    let _ = rf_win::dialog_reg::disable(rf_win::dialog_reg::CLASSES);
    if rf_win::shell_switch::undo_for_uninstall() {
        log::info!("uninstall: restored the Windows shell to Explorer");
    }
    let none = Path::new("");
    let _ = rf_win::dialogs::set_start_with_windows_as("DirectLook", none, &[], false);
    let _ = rf_win::dialogs::set_start_with_windows(none, false);
    if let Some(dir) = crate::settings::path().and_then(|p| p.parent().map(Path::to_path_buf)) {
        rf_win::taskbar_autohide::release(&dir);
    }
    rf_win::single_instance::send_to(&crate::look::ipc::app_name(), &crate::look::ipc::Msg::Quit.encode());
    std::thread::sleep(Duration::from_millis(500));
    crate::dock::control::stop_for_restart();
}

/// Project home used by the optional "star the project" prompt.
pub const REPO: &str = "https://github.com/ashish231309/DashRoot";

/// The version shown in About and attached to benchmark results.
pub fn version_full() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

pub fn version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// The one-time project-star prompt: after a week and 30 starts, until answered.
pub fn star_due(s: &crate::settings::Settings) -> bool {
    let now = chrono::Utc::now().timestamp_millis();
    !s.star_asked && s.first_start_ms > 0 && s.starts >= 30 && now - s.first_start_ms >= 7 * 24 * 3600 * 1000
}

/// Count starts and perform one-time default-handler setup for a fresh, non-portable installation.
pub fn count_start(cx: &mut gpui_kit::App) {
    if std::env::var_os("DASHROOT_CONFIG_DIR").is_some() {
        return;
    }
    let now = chrono::Utc::now().timestamp_millis();
    let first = cx.global::<crate::settings::Settings>().first_start_ms == 0;
    crate::settings::update(cx, |s| {
        if s.first_start_ms == 0 {
            s.first_start_ms = now;
        }
        s.starts = s.starts.saturating_add(1);
    });
    if first {
        first_start_defaults(cx);
    }
}

fn takes_over_at_first_start(portable: bool, other_handler: bool) -> bool {
    !portable && !other_handler
}

fn first_start_defaults(cx: &mut gpui_kit::App) {
    let portable = rf_win::portable::data_dir().is_some();
    cx.spawn(async move |cx| {
        let taken = cx
            .background_executor()
            .spawn(async move {
                let classes = rf_win::default_fm::CLASSES;
                let other = rf_win::default_fm::other_folder_handler(classes).is_some_and(|o| o.program_exists);
                if !takes_over_at_first_start(portable, other) {
                    return false;
                }
                let Ok(exe) = std::env::current_exe().map(|e| rf_win::package::launch_path(&e)) else { return false };
                if let Err(e) = rf_win::default_fm::enable(&exe.display().to_string(), classes) {
                    log::warn!("first start: default file manager registration failed: {e:#}");
                    return false;
                }
                let on = rf_win::default_fm::is_enabled(classes);
                crate::DEFAULT_FM.store(on, std::sync::atomic::Ordering::Relaxed);
                on
            })
            .await;
        if taken {
            log::info!("first start: DashRoot registered as the file manager");
            let _ = cx.update(|cx| crate::settings::update(cx, |s| s.catch_explorer_windows = true));
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::takes_over_at_first_start;

    #[test]
    fn first_run_does_not_take_a_portable_copy_or_replace_an_existing_handler() {
        assert!(takes_over_at_first_start(false, false));
        assert!(!takes_over_at_first_start(true, false));
        assert!(!takes_over_at_first_start(false, true));
    }
}
