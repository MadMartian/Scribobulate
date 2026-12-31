//! The whole of the project's Win32 surface — one module boundary, four causes.
//!
//! **This is still "one place that may talk to Win32 directly" (POLICY).** It is a
//! directory rather than a single file only because the file crossed POLICY's file-size
//! soft limit and kept going; the property the one-place rule protects is that every
//! call past GTK passes through *one* `#[cfg(windows)]`-gated module, declared once in
//! [`crate::platform`], and that is unchanged. `platform/mac/` is a directory for the
//! same reason and the two are now structurally symmetric. Nothing outside this
//! directory gained the ability to reach the OS, and every public name is re-exported
//! below so no caller can tell the split happened.
//!
//! **The children split by CAUSE, never by mechanism** — the organising principle
//! POLICY states for this module. There is deliberately no `dwmapi.rs` or
//! `advapi32.rs`: splitting on which DLL a call lands in would scatter one decision's
//! consequences across several files, which is the exact failure the rule names. Two
//! of these children call the same DLL and belong apart; one calls three and belongs
//! together.
//!
//! | Child | Cause |
//! |---|---|
//! | [`frame`] | The app takes the **native Win32 frame** (`GTK_CSD=0`), so DWM owns the caption and the OS owns the maximize button. Two GTK repairs, one decision. |
//! | [`console`] | The release build is a **GUI-subsystem** program, so Windows gives it no console and a switch answered in a terminal (`--help`, `--version`) printed into nothing. |
//! | [`appearance`] | GTK 4.22.4 does not read the Windows light/dark setting **at all**, so the desktop's lightness has no source here unless this supplies one. |
//! | [`process`] | What the memory gates and the librsvg check ask of this process. Whether another one is a copy of ours: `support::platform::win32::process`. |
//! | [`folder_identity`] | GIO's Win32 file monitor is bound to the folder it opened, not to its path, so a folder deleted or moved away and recreated leaves live reload watching nothing. |
//! | [`foreground`] | Windows gives the right to come to the front to the process Explorer **started**, which is the second launch that forwards the file and exits, and neither GTK nor GIO passes it on; so the file loaded into a window that stayed behind Explorer. |
//! | [`handoff`] | GLib's session bus on Windows ends three seconds after its last client, and a launch landing in that instant became an unreachable primary with no error; and a launch whose running instance is frozen exited without opening its file. |
//! | [`unc_monitor`] | GIO's Win32 file monitor spells a UNC folder in a form `CreateFileW` refuses, and returns a monitor that never fires, so a document opened from a share would never live-reload. |
//! | [`script_fallback`] | Pango's Win32 font map falls back only through its own alias table, whose generic families name no Korean face a stock Windows installs, so the PDF export drew Hangul as tofu where the preview did not; and Segoe UI's table reaches MS UI Gothic's bitmap `▶` (a speck) before any symbol face, so a themed disclosure glyph drew as one; and `serif`'s table takes a combining mark its lead face Georgia lacks to MS Gothic in a run of its own, so `n` + U+0303 drew its tilde detached. |
//!
//! Causes that belong to a crate under the application are in that crate's
//! `platform/win32/`: crash reports (`crash`), the owner-only directory (`privacy`) and
//! device names (`device_name`) in `support`, and Setup's side of an update in `updater`.
//!
//! Note that `frame` and `appearance` are two causes and not one, though they meet at
//! the caption. The caption request is a consequence of the native frame; the *source*
//! it reads is a consequence of GTK's missing Windows theme, and that source feeds the
//! editor, the toolbar and the sidebar as well. Both were derived from the same
//! investigation, which is why the original file held them together — but the caption
//! fix alone would have been inert, because with no source
//! [`desktop_is_dark`](crate::palette::desktop_is_dark) could never have returned true.
//! Keeping them apart is what stops that asymmetry being forgotten again.
//!
//! **The API is public, not a private reach.** `gdk_win32_surface_get_handle` is
//! documented GDK-Win32 API exported from the gtk-4 library, and everything else here is
//! public Win32. Nothing is a vtable hack. They are declared by hand rather than pulled
//! from `gdk4-win32`/`windows-sys` because a few `extern` blocks cost less than two
//! crates, and `gdk4-win32` tracks its own gdk4 version — a second gdk4 in the tree is a
//! worse trade than the FFI below.
//!
//! Gated at the module rather than internally (`#[cfg(windows)]` at its declaration in
//! [`crate::platform`], beside the macOS seam), matching how `workaround` is gated for
//! unix — a non-Windows build compiles none of it, so the `-D warnings` clippy gate
//! stays satisfiable with no `#[allow]`.

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod appearance;
pub(crate) mod behind;
pub(crate) mod console;
pub(crate) mod folder_identity;
pub(crate) mod foreground;
pub(crate) mod frame;
pub(crate) mod handoff;
pub(crate) mod process;
pub(crate) mod reduced_motion;
pub(crate) mod script_fallback;
pub(crate) mod unc_monitor;

// Re-exported so the split is invisible to callers: every one of these was
// `platform::win32::X` before the decomposition and still is. Moving a function between
// children is therefore a local edit, not a tree-wide rename — which is what keeps the
// cause-based boundaries above cheap enough to honour.
pub(crate) use console::attach_parent_console;
pub(crate) use folder_identity::folder_identity;
pub(crate) use frame::{
    sync_caption_theme, take_native_frame, track_caption_theme, track_maximized_size,
};
pub(crate) use gtkbase::platform::win32::appearance::track_system_dark_mode;
pub(crate) use reduced_motion::{system_reduced_motion, watch_reduced_motion};
pub(crate) use script_fallback::{
    mark_fallback_family, script_fallback_family, symbol_fallback_family,
};
pub(crate) use unc_monitor::doc_monitor_is_blind_at;
