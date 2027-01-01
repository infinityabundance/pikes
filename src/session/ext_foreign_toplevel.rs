//! Bounded authority support for `ext_foreign_toplevel_list_v1` (v1).
//!
//! Smithay owns the protocol resources and identifier allocation; the
//! authority tracks one handle per live ordinary WM window across all
//! workspaces. `sync_ext_foreign_toplevels()` runs once per event-loop
//! iteration beside the legacy wlr manager sync, creates handles for new WM
//! windows with their current `(title, app_id)`, updates changed labels and
//! emits `done`, and closes/removes handles whose WM window disappeared.
//! Layer-shell, lock and non-WM surfaces are never included because the source
//! set is exactly `Wm::workspace_windows`. Handles are keyed by `SurfaceKey`
//! with one record per window (`MAX_LAYERS` bound), closed/dead handles are
//! dropped every sync, and a closed handle is never reused after its window
//! disappears.

use crate::RetainCompact;
use smithay::reexports::wayland_server::Resource;
use smithay::wayland::foreign_toplevel_list::{
    ForeignToplevelHandle, ForeignToplevelListHandler, ForeignToplevelListState,
};

use super::SessionState;
use crate::core::SurfaceKey;

#[derive(Default)]
pub(crate) struct ExtForeignToplevelState {
    handles: Vec<ExtHandleRecord>,
}

struct ExtHandleRecord {
    key: SurfaceKey,
    handle: ForeignToplevelHandle,
    title: String,
    app_id: String,
}

impl ForeignToplevelListHandler for SessionState {
    fn foreign_toplevel_list_state(&mut self) -> &mut ForeignToplevelListState {
        &mut self.ext_foreign_toplevel_list
    }
}

smithay::delegate_foreign_toplevel_list!(SessionState);

impl SessionState {
    pub(super) fn sync_ext_foreign_toplevels(&mut self) {
        if !self.config.wm_enabled && self.ext_foreign_toplevel.handles.is_empty() {
            return;
        }
        let mut windows: Vec<SurfaceKey> = Vec::new();
        if self.config.wm_enabled {
            for workspace in 0..self.wm.workspace_slots() {
                windows.extend_from_slice(self.wm.workspace_windows(workspace));
            }
        }
        let list = &mut self.ext_foreign_toplevel_list;
        let mut handles = std::mem::take(&mut self.ext_foreign_toplevel.handles);
        handles.retain_compact(|record| {
            let alive = windows.contains(&record.key) && !record.handle.is_closed();
            if !alive {
                list.remove_toplevel(&record.handle);
            }
            alive
        });
        let surfaces = &self.surfaces;
        let xdg_records = &self.xdg_records;
        for key in windows {
            let (app_id, title) = surfaces
                .get(&key)
                .and_then(|surface| xdg_records.get(&surface.id()))
                .map(|record| (record.app_id.as_str(), record.title.as_str()))
                .unwrap_or(("", ""));
            if let Some(record) = handles.iter_mut().find(|record| record.key == key) {
                let mut changed = false;
                if record.title != title {
                    record.title.clear();
                    record.title.push_str(title);
                    record.handle.send_title(&record.title);
                    changed = true;
                }
                if record.app_id != app_id {
                    record.app_id.clear();
                    record.app_id.push_str(app_id);
                    record.handle.send_app_id(&record.app_id);
                    changed = true;
                }
                if changed {
                    record.handle.send_done();
                }
                continue;
            }
            let title = title.to_string();
            let app_id = app_id.to_string();
            let handle = list.new_toplevel::<SessionState>(title.clone(), app_id.clone());
            handles.push(ExtHandleRecord {
                key,
                handle,
                title,
                app_id,
            });
        }
        list.cleanup_closed_handles();
        self.ext_foreign_toplevel.handles = handles;
    }
}
