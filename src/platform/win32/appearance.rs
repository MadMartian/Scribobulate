//! Tests that the application follows the desktop's light and dark on Windows. What reads the
//! setting is `gtkbase::platform::win32::appearance`, which the session manager uses too.

use gtk::prelude::*;

/// Closes the loop between the registry and what the user sees, without
/// touching the registry: the *detection* half writes
/// `gtk-application-prefer-dark-theme`, and everything downstream — the theme
/// sheet, the editor scheme, the caption — keys off `desktop_is_dark()`. If
/// that property did not move the probe, `track_system_dark_mode` would be
/// writing into a void and the app would stay light in Windows dark mode with
/// every other test still green.
///
/// Worth asserting rather than assuming: the property makes Adwaita select its
/// dark variant, which is a different mechanism from `GTK_THEME=Adwaita:dark`,
/// and it depends on the shipped theme actually carrying that variant.
#[gtktest::test]
fn preferring_dark_moves_the_probe_the_whole_app_themes_from() {
    let Some(settings) = gtk::Settings::default() else {
        panic!("a display-backed test must have GtkSettings");
    };
    let restore = settings.is_gtk_application_prefer_dark_theme();

    for want_dark in [true, false] {
        settings.set_gtk_application_prefer_dark_theme(want_dark);
        assert_eq!(
            crate::palette::desktop_is_dark(),
            want_dark,
            "prefer-dark-theme={want_dark} must be visible to the desktop probe",
        );
    }

    settings.set_gtk_application_prefer_dark_theme(restore);
}

/// Pump the main loop until `cond` holds, or `span` of wall clock elapses; reports
/// whether it converged. `Clock::Frame` — the repaint this waits on is frame-clock
/// driven, same family as the Linux popover-animation copies this replaces.
///
/// **Takes a DURATION, not a turn budget.** It took one and multiplied it by 4 to
/// "keep the old worst-case ceiling", which assumes a turn costs 4 ms. It does not:
/// GTK4Rs/AP-261 is the entry, and the macOS seat MEASURED the spread on a sibling
/// copy of this helper — the same 200 turns cost 74 ms with one live toplevel and
/// 610 ms with three more alive, so the per-turn figure moves ~8x with machine load
/// and no constant converts one into the other. Every migrated helper in the tree
/// carried the same substitution with a different guessed multiplier.
///
/// The tolerant (non-panicking) form is kept here deliberately, unlike most of its
/// siblings, because the caller below WANTS to continue on non-convergence: an
/// unlaid-out window reports itself as "no render node", which names the real cause
/// better than a timeout would.
fn pump_until(span: std::time::Duration, cond: impl FnMut() -> bool) -> bool {
    crate::testpump::until_or_for(crate::testpump::Clock::Frame, span, cond)
}

/// How long to give a freshly presented window to acquire an allocation.
///
/// A real duration chosen as one: generous against a first layout pass on a loaded
/// machine, and bounded because the caller degrades gracefully rather than hanging.
const LAYOUT_BOUND: std::time::Duration = std::time::Duration::from_millis(2_000);

/// Present a small window, render it through GSK and return its centre pixel —
/// the app's own painted output, with no screen capture in the loop.
///
/// The Cairo renderer specifically: that is the one `lib.rs` pins for the shipped
/// binary, so this samples the renderer the product actually uses. Sampling a
/// texture rather than screenshotting also cannot land on the wrong desktop,
/// which is a failure that reads exactly like "the app is light".
fn painted_centre_pixel() -> Option<(u8, u8, u8)> {
    const W: usize = 300;
    const H: usize = 200;

    let window = gtk::Window::new();
    window.set_default_size(W as i32, H as i32);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.set_hexpand(true);
    content.set_vexpand(true);
    content.append(&gtk::Label::new(Some("paint check")));
    window.set_child(Some(&content));
    // A realized-but-unmapped window has no allocation and snapshots to nothing
    // at all, so this must be presented and given the loop a chance to lay it
    // out. That failure is reported as "no render node" rather than as a wrong
    // colour, which is at least honest.
    window.present();
    pump_until(LAYOUT_BOUND, || content.width() > 0);

    let paintable = gtk::WidgetPaintable::new(Some(&window));
    let snapshot = gtk::Snapshot::new();
    paintable.snapshot(
        snapshot.upcast_ref::<gtk::gdk::Snapshot>(),
        W as f64,
        H as f64,
    );
    let node = snapshot.to_node();
    let px = node.and_then(|node| {
        let renderer = gtk::gsk::CairoRenderer::new();
        renderer.realize(None::<&gtk::gdk::Surface>).ok()?;
        let texture = renderer.render_texture(&node, None);
        let (w, h) = (texture.width() as usize, texture.height() as usize);
        let mut data = vec![0u8; w * h * 4];
        texture.download(&mut data, w * 4);
        // Not optional, and not symmetry for its own sake: dropping a realized
        // CairoRenderer does not honour the object's teardown contract, and on a
        // build with GLib assertions compiled in that aborts rather than leaks
        // (GTK4Rs/AP-272). The two sibling probes -- codeview's `framebuffer_of`
        // and widgets/rule.rs -- already pair it; this one did not.
        renderer.unrealize();
        let idx = ((h / 2) * w + w / 2) * 4;
        // Cairo ARGB32 on a little-endian host: B, G, R, A.
        let pixel = (data[idx + 2], data[idx + 1], data[idx]);
        // A REALIZED RENDERER MUST BE UNREALIZED BEFORE IT DROPS, or
        // `gsk_renderer_dispose` fires `assertion failed: (!priv->is_realized)` and
        // takes the whole process with it -- a fatal GLib assertion, so SIGABRT, which
        // on Windows surfaces as the __fastfail code 0xC0000409 and reads as
        // STATUS_STACK_BUFFER_OVERRUN rather than as anything about GSK (GTK4Rs/AP-268 on
        // how that family dies). This omission shipped and stayed invisible: it is
        // measured green on the operator's own Windows host and aborted on the very
        // first hosted-runner execution of this suite, which is the whole argument for
        // running the port somewhere other than where it was written. Unrealize on
        // every path that realized -- there is deliberately no `?` between the two.
        //
        // AND THE AUTHORING HOST IS STRUCTURALLY BLIND TO THE OMISSION, which is the
        // part worth carrying forward. This helper drives realize-and-drop twice per
        // run, non-vacuously -- the None arm below fails the test, so a pass proves
        // both renders happened -- and it still cannot fail on the operator's Windows
        // box: measured green there both as a single case and across the full 250-case
        // suite, on the SAME GTK 4.22.4 the CI runner pins. So "measured on a real
        // Windows host" is true and is NOT assurance about the renderer contract, and
        // a reader will take it as coverage unless told otherwise. A non-observation
        // is not immunity. The mechanism behind the split is still
        // unexplained and deliberately not guessed at; the fix stands on GSK's
        // documented contract, not on a theory of the difference.
        renderer.unrealize();
        Some(pixel)
    });
    window.destroy();
    px
}

/// **The assertion the Windows port was missing.** Every other dark-mode check
/// here reads intermediate state —
/// `preferring_dark_moves_the_probe_the_whole_app_themes_from` above asserts the
/// palette moves — and on macOS intermediate state stayed perfectly correct
/// through an entire session in which the window painted the wrong colour
/// (GEP-10). macOS closed that by asserting pixels; Windows inherited the same
/// exposure and not the check (QA round R1-04). This is the check.
///
/// **It is a guard, not a reproduction.** Measured on a real Windows host when it
/// was written, the defect it guards does NOT occur here: gvsbuild's GTK 4.22.4
/// with the `Default` theme paints `rgb(53,53,53)`/`rgb(246,245,244)` correctly
/// from the legacy property alone, even with `gtk-interface-color-scheme` at
/// `UNSUPPORTED`. That is worth stating rather than leaving for someone to infer
/// from a passing test: this exists because the legacy property is deprecated and
/// the platform is one GTK or theme update away from macOS's behaviour, with no
/// other signal that it happened.
///
/// Goes through `colorscheme::apply_desktop_lightness` — the shared writer both
/// platforms use — rather than setting the properties itself, so it samples the
/// code the app runs. Drives BOTH directions, and forces the legacy property to
/// the wrong value first so the writer's change-gate always fires: a
/// one-direction assertion would pass on a light-themed machine with the writer
/// doing nothing at all.
#[gtktest::test]
fn the_window_actually_paints_the_desktop_lightness() {
    use gtk::prelude::ObjectExt;

    const PROPERTY: &str = "gtk-interface-color-scheme";
    let Some(settings) = gtk::Settings::default() else {
        panic!("a display-backed test must have GtkSettings");
    };
    // Restore both channels: this body runs in the shared main-thread suite, and
    // GtkSettings is process-global.
    let restore_legacy = settings.is_gtk_application_prefer_dark_theme();
    let restore_scheme = settings
        .find_property(PROPERTY)
        .map(|_| settings.property_value(PROPERTY));

    let mut wrong = Vec::new();
    for want_dark in [true, false] {
        settings.set_gtk_application_prefer_dark_theme(!want_dark);
        assert!(
            gtkbase::colorscheme::apply_desktop_lightness(want_dark),
            "the writer must report a change after the property was forced the other way",
        );
        match painted_centre_pixel() {
            Some((r, g, b)) => {
                let painted_dark = (u32::from(r) + u32::from(g) + u32::from(b)) / 3 < 110;
                if painted_dark != want_dark {
                    wrong.push(format!("dark={want_dark} paints rgb({r},{g},{b})"));
                }
            }
            None => wrong.push(format!(
                "dark={want_dark} produced no render node at all — cannot judge the paint"
            )),
        }
    }

    settings.set_gtk_application_prefer_dark_theme(restore_legacy);
    if let Some(value) = restore_scheme {
        settings.set_property_from_value(PROPERTY, &value);
    }

    assert!(
        wrong.is_empty(),
        "the window does not paint the lightness it was told to: {}. The settings and \
         the resolved palette can be perfectly correct and this still fail — that is the \
         whole reason this check exists (QA round R1-04).",
        wrong.join("; "),
    );
}
