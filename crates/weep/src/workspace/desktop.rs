//! Linux: `weep/install-desktop-entry` and `weep/uninstall-desktop-entry`
//! (WEEP's own ids, `docs/weep-ids.md`), and the one offer of the first at
//! start. The files and the rules are `crate::desktop_entry`'s.
//!
//! The offer is a notification with the action as its link, made once on
//! this machine (a marker in WEEP's config folder, as `smart/install.rs`
//! does) when no data folder holds `weep.desktop`. It writes nothing of the
//! entry itself. A run under `WEEP_CONFIG_DIR` never makes it: the probes
//! and quiet.py set that folder and a scratch `XDG_DATA_HOME`, where the
//! entry is never found, so the offer would sit in every scene.

use super::*;
use crate::desktop_entry;
use std::sync::atomic::{AtomicBool, Ordering};

/// The offer is looked at by the first window of a process only.
static LOOKED: AtomicBool = AtomicBool::new(false);

impl Workspace {
    pub(super) fn install_desktop_entry(
        &mut self,
        _: &InstallDesktopEntry,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.write_desktop_entry(cx);
    }

    fn write_desktop_entry(&mut self, cx: &mut Context<Self>) {
        let title = "Desktop entry not installed";
        let Some(data) = desktop_entry::data_home() else {
            self.notify_error(title, "neither XDG_DATA_HOME nor HOME is set".into(), cx);
            return;
        };
        let exe = match std::env::current_exe() {
            Ok(exe) => exe,
            Err(e) => return self.notify_error(title, format!("this binary's path: {e}"), cx),
        };
        match desktop_entry::install(&data, &exe) {
            Ok(_) => {
                let text = desktop_entry::installed_text(&data, &exe);
                self.notify(Level::Success, "Desktop entry installed", Some(text), cx);
                Self::refresh_desktop_caches(data, cx);
            }
            Err(e) => self.notify_error(title, e.to_string(), cx),
        }
    }

    pub(super) fn uninstall_desktop_entry(
        &mut self,
        _: &UninstallDesktopEntry,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(data) = desktop_entry::data_home() else {
            return;
        };
        match desktop_entry::uninstall(&data) {
            Ok(removed) if removed.is_empty() => {
                let text = format!("No file of it is in {}", data.display());
                self.notify(Level::Info, "No desktop entry to remove", Some(text), cx);
            }
            Ok(removed) => {
                // The folder once, then each file under it.
                let under = removed
                    .iter()
                    .map(|p| p.strip_prefix(&data).unwrap_or(p).display().to_string())
                    .collect::<Vec<_>>()
                    .join("\n");
                let text = format!("From {}:\n{under}", data.display());
                self.notify(Level::Success, "Desktop entry removed", Some(text), cx);
                Self::refresh_desktop_caches(data, cx);
            }
            Err(e) => self.notify_error("Desktop entry not removed", e.to_string(), cx),
        }
    }

    fn refresh_desktop_caches(data: PathBuf, cx: &mut Context<Self>) {
        cx.background_spawn(async move { desktop_entry::refresh_caches(&data) })
            .detach();
    }

    /// At start: the offer, when `desktop_entry::offer_wanted` says so.
    pub(super) fn offer_desktop_entry(&mut self, cx: &mut Context<Self>) {
        if !cfg!(target_os = "linux") || LOOKED.swap(true, Ordering::Relaxed) {
            return;
        }
        let config_dir_set = std::env::var_os("WEEP_CONFIG_DIR").is_some();
        let Some(marker) = weep_settings::weep_config_dir().map(|d| d.join(desktop_entry::OFFERED))
        else {
            return;
        };
        let found = desktop_entry::entry_found(&desktop_entry::data_dirs());
        if !desktop_entry::offer_wanted(true, config_dir_set, found, marker.is_file()) {
            return;
        }
        if marker
            .parent()
            .is_none_or(|dir| std::fs::create_dir_all(dir).is_err())
            || std::fs::write(&marker, "").is_err()
        {
            // Said every session would be a nag: a folder that takes no marker gets none.
            return;
        }
        let weak = cx.weak_entity();
        let install: crate::notifications::LinkFn = Rc::new(move |_, cx| {
            let _ = weak.update(cx, |this, cx| this.write_desktop_entry(cx));
        });
        let text = "Without one, the title bar and the task manager show a generic icon. \
                    Install Desktop Entry writes it to your data folder; this is said once."
            .to_string();
        self.notifications.update(cx, |n, cx| {
            let link = ("Install Desktop Entry".into(), install);
            n.push_linked(
                Level::Info,
                "WEEP has no desktop entry",
                Some(text),
                link,
                cx,
            )
        });
    }
}
