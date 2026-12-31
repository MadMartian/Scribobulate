//! Keeping a maximized window as large as Windows made it, for every window with the
//! system's frame.

use gtk::glib;
use gtk::prelude::*;

/// The size GTK should be told to *remember* for a window whose surface has just
/// been laid out at `actual`, or `None` to leave the remembered size alone.
///
/// Pure, so the rule is unit-testable without a display; [`track_maximized_size`]
/// is the (untestable) signal wiring around it. The rule: **while the window is
/// maximized, and only then, GTK's remembered size must equal the size the OS
/// actually gave it.** Unmaximized, GTK maintains that itself and must be left to
/// — overwriting it there would destroy the size a later restore returns to.
fn remembered_size_while_maximized(
    maximized: bool,
    remembered: (i32, i32),
    actual: (i32, i32),
) -> Option<(i32, i32)> {
    let (width, height) = actual;
    // A zero/negative allocation is a surface that has not been sized yet; writing
    // it would be worse than leaving the remembered size stale.
    if !maximized || width <= 0 || height <= 0 || remembered == actual {
        return None;
    }
    Some(actual)
}

/// Keep GTK's remembered window size in step with the OS while `window` is
/// maximized, so that opening a popover cannot collapse a maximized window back to
/// its pre-maximize size. **GTK4Rs/AP-158.**
///
/// **The symptom.** Maximize the window with the native maximize button, then open
/// *any* popover — a menubar menu, the toolbar's theme dropdown, a right-click
/// context menu, or a tooltip — and the window snaps down to whatever size it had before it was
/// maximized, while Windows still believes it is maximized (`WS_MAXIMIZE` stays
/// set, so the restore button and Snap Layouts still say "maximized"). It does not
/// come back when the popover closes, and the screen keeps the stale pixels the
/// window no longer covers.
///
/// **Why it happens.** Traced through the shipped GTK 4.22.4 sources:
///
/// - A popover is a `GtkNative` with its **own** `GdkSurface`, and a popup surface
///   shares its parent's frame clock. `gdk_surface_layout_on_clock` runs
///   `compute_size` for *every* mapped surface on the clock whenever the LAYOUT
///   phase fires — so the popup's layout request drags the toplevel through
///   `gdk_win32_toplevel_compute_size` too.
/// - The toplevel never asked for that layout, so its
///   `impl->next_layout.configured_width/height` are still the zeros
///   `gdk_win32_toplevel_compute_size` left behind last time. With no configured
///   size to honour, `compute_toplevel_size` falls back to what GtkWindow's
///   `compute-size` handler returns — which is `priv->default_width/height`, i.e.
///   the **remembered** size.
/// - `should_remember_size()` is deliberately false while maximized, so that
///   remembered size is still the *pre-maximize* one. It differs from the current
///   size, so `needs_resize` goes true and GDK calls `gdk_win32_surface_resize` —
///   a bare `SetWindowPos`, which shrinks the window without clearing `WS_MAXIMIZE`.
///
/// **Why only on Windows, and only with the native frame.** Under CSD, GTK owns the
/// maximize button, so maximizing goes through `gtk_window_maximize()`, which sets
/// `priv->is_set_maximized` and makes every subsequent `GdkToplevelLayout` carry
/// `maximized`. That flag is what unlocks the branch in `compute_toplevel_size`
/// that clamps the computed size up to the monitor work area, which masks the stale
/// remembered size. Maximizing from the **OS** button never sets the flag, so the
/// clamp never runs. `GTK_CSD=0` is what puts us on that path — which is why this
/// defect is unreachable under CSD and was not waiting to be found by the rest of
/// the GTK-on-Windows world (GTK4Rs/AP-158).
///
/// **Why this fix and not `gtk_window_maximize()`.** Calling it from a
/// `notify::maximized` handler would set the flag and re-enable the clamp, but it
/// also calls `gdk_toplevel_present`, and `gdk_win32_toplevel_present` *first*
/// resizes the surface to the remembered (small) size and only then calls
/// `ShowWindow(SW_MAXIMIZE)` — which Win32 no-ops on an already-maximized window.
/// It would perform the very shrink it was meant to prevent. Worse, the clamp it
/// unlocks is CSD-shaped: it clamps to the **work area**, which is the client size
/// only when GTK draws the frame. With a native frame the client area is the work
/// area *minus the caption*, so the clamp overshoots and pushes the bottom edge
/// under the taskbar.
///
/// Keeping the remembered size correct instead means the fallback path computes the
/// size the window already has, `needs_resize` stays false, and **no resize happens
/// at all** — no clamp, no `present`, no flicker. It costs one comparison per layout
/// pass.
///
/// Nothing needs to restore the remembered size on unmaximize: `should_remember_size`
/// becomes true again the moment the state clears, so GTK resumes maintaining it
/// itself from the first layout pass afterwards. And the OS — not GTK — holds the
/// rectangle a restore returns to (`WINDOWPLACEMENT`), which is why this is safe
/// here and would **not** be on X11/Wayland.
///
/// Wired to `realize`, which is where the surface first exists.
pub fn track_maximized_size(window: &impl IsA<gtk::Window>) {
    window.as_ref().connect_realize(|window| {
        let Some(surface) = window.surface() else {
            return;
        };
        surface.connect_layout(glib::clone!(
            #[weak]
            window,
            move |_, width, height| {
                if let Some((w, h)) = remembered_size_while_maximized(
                    window.is_maximized(),
                    window.default_size(),
                    (width, height),
                ) {
                    window.set_default_size(w, h);
                }
            }
        ));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The whole point of the rule: maximized, the remembered size must be dragged
    /// up to the real one, because a stale remembered size is what GDK-Win32 resizes
    /// the window down to on a popover's layout pass.
    #[test]
    fn maximized_adopts_the_size_the_os_gave_us() {
        assert_eq!(
            remembered_size_while_maximized(true, (1169, 720), (4096, 2089)),
            Some((4096, 2089)),
        );
    }

    /// The other half, and the one that would be a real regression if inverted:
    /// unmaximized, GTK's own bookkeeping owns the remembered size — that value is
    /// what a later restore returns to, so writing over it would make restore land
    /// on the maximized size.
    #[test]
    fn unmaximized_leaves_gtks_own_bookkeeping_alone() {
        assert_eq!(
            remembered_size_while_maximized(false, (1169, 720), (4096, 2089)),
            None,
        );
    }

    /// `set_default_size` queues a resize, and this runs *from* a layout handler, so
    /// an unconditional write would re-enter layout every frame. Converging on
    /// equality is what stops that.
    #[test]
    fn an_already_correct_remembered_size_is_not_rewritten() {
        assert_eq!(
            remembered_size_while_maximized(true, (4096, 2089), (4096, 2089)),
            None,
        );
    }

    /// A surface that has not been allocated yet reports 0. Adopting that would
    /// replace a merely-stale remembered size with a degenerate one.
    #[test]
    fn an_unallocated_surface_is_never_adopted() {
        assert_eq!(
            remembered_size_while_maximized(true, (1169, 720), (0, 0)),
            None
        );
        assert_eq!(
            remembered_size_while_maximized(true, (1169, 720), (4096, 0)),
            None
        );
        assert_eq!(
            remembered_size_while_maximized(true, (1169, 720), (-1, 720)),
            None
        );
    }
}
