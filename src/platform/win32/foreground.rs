//! Bringing the running instance's window to the front when a second launch hands it a
//! file (TDD 8.2): `gtkbase::platform::win32::foreground`, which says how.

/// Show `window` and ask Windows to bring it to the front.
pub(crate) fn raise(window: &gtk::ApplicationWindow) {
    super::behind::end();
    gtkbase::platform::win32::foreground::raise(window);
}
