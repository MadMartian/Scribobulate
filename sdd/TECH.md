# Technical Architecture

Scribobulate is a native GTK4 desktop application written in Rust. It renders
Markdown into real GTK widgets drawn on the CPU (no HTML engine, no GPU
pipeline), giving it the resource footprint of a native editor. See [PRODUCT.md](PRODUCT.md)
for what the application does and why.

The stack was chosen by measured viability spikes, not assumption: native
widgets + the GSK Cairo renderer hold **0 MiB VRAM and ~80 MiB RAM** for a
single document with full-fidelity rendering. The rejected alternatives
(GPU-canvas toolkits, WebKitGTK) and why they failed are GTK4Rs/AP-1 and GTK4Rs/AP-2.

## System overview

![System overview: one single-threaded GtkApplication process; each Document Window carries per-window chrome plus a TabView of tabs, each tab one document (TabState) whose SplitView holds a GtkSourceView source pane and a CodePreviewView preview pane; Markdown source flows through CriticMarkup extraction, pulldown-cmark, the Renderer and preview::build_render_products into the preview widget; the file on disk is read and written through docio on GLib's I/O thread pool (writes via atomic_io) and watched by a gio::FileMonitor whose every event is answered by a re-read and whose pure decision core chooses ignore, conflict-toast, reload, or — only once a settle re-read confirms it — keeping the buffer because the file was deleted or emptied; and a second, display-free consumer of the same event stream builds one ExportDoc that two sinks turn into an HTML file or a paginated PDF.](system-overview.svg)

GSK is configured to use the **Cairo software renderer** (`GSK_RENDERER=cairo`,
set in-process before GTK initialises), so the application never holds a GL/GLES
context on any platform. On Linux it does not appear as a GPU client at all;
macOS (Quartz) and Windows (DWM) composite every window through the GPU, so a
process there carries a small **fixed** GPU figure — which is why TDD 6.4 and 6.5
gate on independence from window area and document complexity rather than a zero
reading.

## Third-party components

### Rust crates

| Package | Version | Role |
|---------|---------|------|
| `gtk4` (`gtk`) | 0.10 | GTK4 bindings — windows, widgets, application/single-instance. Built with the `v4_6` feature, which *matches* the GTK floor in POLICY § Build rather than raising it: the binding gates each API behind the version that introduced it, so an API from 4.6 is otherwise absent from the crate and its absence reads as a type error (GTK4Rs/AP-94). `GdkTexture::from_bytes` — how a fetched remote image becomes a texture — is one of those. Never raise this past the documented floor: an above-floor wrapper compiles and fails at link/runtime instead (GTK4Rs/AP-114). |
| `sourceview5` (`sourceview`) | 0.10 | GtkSourceView 5 — the editable Source pane (Markdown syntax highlighting, undo). |
| `pulldown-cmark` | 0.13 | CommonMark/GFM parser; emits the event stream the renderer walks. Extensions are an explicit allowlist, not `Options::all()` (ScrAP-78); superscript, subscript, strikethrough and highlight are tokenised in-crate by `renderer::scan_script_spans` instead (ScrAP-66, ScrAP-195). |
| `serde` | 1 | Serialization framework — `#[derive(Deserialize)]` for the `Config` struct. |
| `syntect` | 5 | Pure-Rust syntax highlighter — colors code blocks inside the `GtkTextView` buffer via per-token foreground tags. `default-fancy` (fancy-regex, no C dep); its syntax set is supplied by `two-face`. |
| `spellbook` | 0.4 | Checks and corrects spelling against Hunspell dictionaries. Panics or recurses without end on some malformed ones, so `spell/dictionary.rs` disarms what it loads and contains the rest. Pure Rust, so the ports have nothing to build or bundle. MPL-2.0, used unmodified. |
| `two-face` | 0.5 | Supplies syntect's syntax set from bat's bundled grammars — adds TypeScript/TOML etc. that syntect's defaults omit (ScrAP-160). `syntect-fancy` feature (no C dep); grammar licences reproduced in `THIRD-PARTY-LICENSES.md`. |
| `toml` | 0.8 | TOML parser for the app's own files: `config.toml`, `keymap.toml`, `themes.toml` and `session.toml`. |
| `ureq` | 3.4 | The HTTP(S) GET behind File ▸ Import ▸ From URL, the update check, and a remote image on the opt-in "Show Unsafe Images" path (the `fetch` crate). Added because the obvious dependency-free route — `gio::File::for_uri` — resolves an `https://` URI only where a **GVfs** backend claims the scheme (`gvfsd-http`), which is a Linux-desktop component with no macOS build, so the feature was silently dead there (GTK4Rs/AP-292). `default-features = false` + `rustls`/`platform-verifier`/`win-system-proxy`: the `ring` provider (no OpenSSL, no build tool beyond the C compiler), no gzip/json/cookies, and verification against the **machine's own trust store** with the Windows per-user proxy honoured — because the routes this replaces already did both (glib-networking on Linux, GLib's in-process `GWinHttpVfs` on Windows), so bundled roots would have regressed corporate desktops on two platforms to fix a third. Its time limits apply to each read rather than to the request, so `fetch/src/deadline.rs` puts a transport of ours beneath its TLS. |
| `rustls` | 0.23 | Already `ureq`'s TLS library. Named so that `fetch/src/certificate.rs` can tell a refused certificate from an unreachable site by the error's type, and for the TLS servers its tests run. No new code in the binary. |
| `ring` | 0.17 | Checks the Ed25519 signature on an update manifest (`updater/src/manifest.rs`). Already compiled in as the cryptography under `rustls`, so it adds nothing to fetch, audit or bundle. |
| `log` | 0.4 | Logging facade — the single sink for app + (bridged) GTK/glib diagnostics. |
| `env_logger` | 0.11 | `log` backend; `RUST_LOG` runtime level/module control. See `support/src/logging.rs`. |
| `glib` | 0.21 | Re-exported by `gtk4`; depended on directly only to enable its `log` feature (the glib→`log` writer bridge). |
| `dunce` | 1 | `canonicalize` that resolves symlinks/`..` (and strips Windows `\\?\` verbatim) — the image-`src` containment gate (`links::resolve_contained_image`) and the Browse→relative path math. |
| `pathdiff` | 0.2 | `diff_paths` — the document-relative reference inserted by the Insert Link/Image Browse buttons (`links::relativize_for_insert`). |
| `pangocairo` | 0.21 | The one sanctioned way to draw a Pango layout onto a cairo surface, which is what the PDF export sink does. `pango_cairo_show_layout_line` — never a per-run `show_glyph_string` loop, which hands cairo positioned glyphs with no UTF-8 and no clusters and silently destroys the text layer, leaving a page that looks correct and cannot be searched, selected or copied. libpangocairo is **already linked into the process by GTK**, so this adds bindings and no system dependency, no runtime and nothing to the footprint. Pinned to 0.21 to match the `pango` and `cairo-rs` `gtk4` 0.10 already brings in; a mismatched release train would hand cairo a `Context` from a different binding generation. |
| `richimg` (workspace member) | — | **This project's own** raster decoder: bytes in, composited straight-alpha RGBA8 frames out, for WebP, GIF, APNG and BMP (still). Holds no GTK, so a decode runs on a worker thread and only owned pixel data returns to the main one. It exists because the route it replaces LEAKED — `webp-pixbuf-loader`'s animated branch retains every decode, invisibly to refcount assertions (ScrAP-351) — because WebP decoded on one platform of three, and because Windows' gdk-pixbuf has no BMP loader. `src/imagedecode/` is the single application-side caller; `clippy.toml` bans GTK's own encoded-image entry points everywhere else. A `default-member`, so steps 1, 2 and 4 format, lint and test it. |
| `flate2` | 1 | Inflates a gzip-compressed SVG (`.svgz`) twice over in `imagedecode/`: so the XInclude screen reads the XML librsvg would read — screening the compressed bytes would see nothing (CVE-2026-96889) — and, bounded, so the decoder is handed the inflated text rather than inflating it itself with no bound (`svgencoding.rs`). Already in the build through `png`; the default pure-Rust `miniz_oxide` backend, no system library. |
| `encoding_rs` | 0.8 | Decodes an imported HTML file by the labels and tables browsers use. Pure Rust; GLib's `iconv` knows neither those labels nor what a browser does with a byte that fits none. |
| `htmlmark` (workspace member) | — | **This project's own** HTML to Markdown converter, with no GTK and nothing of the application in it, so it is built, tested and fuzzed on its own. `read` turns HTML it did not write into the document model (`model`), under limits and options its caller hands it, fetching nothing; `write` spells that model as Markdown the app's own parser reads back as the same content. Neither knows about clipboards. It also owns what both it and the app need: the model itself (re-exported by `export/`), column alignment (`table`), the raw-HTML tokeniser and allowlist (`rawhtml`, re-exported by `renderer/`) and the link gates (`destination`, re-exported by `links.rs`). Inside the coverage gate, unlike the other members. |
| `winplace` (workspace member) | — | **This project's own** window-place crate: a serde-ready `Place` and two calls, *capture this window's place* and *show this window in this place* (the latter replaces `present()` for a restored window, because the order of the X11 writes around it is the mechanism). Size, maximized and full screen everywhere; on X11 also virtual desktop, KDE activities, monitor and position, and the shaded / above / below / no-border states, through hand-rolled GDK-X11 getters and Xlib; what the X11 properties read back mean is decided in a pure module tested on every platform. A restored window's size is decided by `present` alone: no larger than its saved monitor, or, when that monitor is gone, than the largest listed. On Windows, under the native frame, a maximized window's size is read from the OS's restore rectangle (because `platform/win32/frame.rs` keeps GTK's default size at the maximized size), and a restored window is maximized through the OS rather than by GTK, whose maximize latches a work-area clamp that oversizes the window on un-maximize. On macOS a third call, *watch this window*, made for every window, remembers each zoomed window's frame, because AppKit reports a zoomed window as not zoomed while another window's full-screen Space is current, and windows restored in full screen are put there one at a time, because AppKit runs one full-screen transition at a time. `lib.rs` is a platform-neutral router over one unit per platform (`x11.rs`, `macos.rs`, `win32.rs`), each providing the same calls, so a platform's fault is fixed in its unit alone. Knows nothing about Scribobulate. `window/restore.rs` and `window/lifecycle.rs` are its only callers; `scripts/winplace-rig.sh` checks its X11 half against a nested KWin. A `default-member`. |
| `image-webp` | =0.2.4 | WebP decode inside `richimg`. Pure Rust, `#![forbid(unsafe_code)]`, MIT OR Apache-2.0; the backend the `image` crate, GNOME glycin, resvg and Servo use. **Pinned exactly**: 0.2.4 has known panics on crafted input (image-webp#182, #118), which is why every decoder call in `richimg` runs under `catch_unwind`, and its dispose-to-background is a no-op unless a clear colour is set. Re-read PLAN/`webp.rs` before bumping. |
| `gif` | =0.14.2 | GIF decode inside `richimg` (image-rs, MIT OR Apache-2.0, fuzzed through `image`). Emits raw frame rectangles only — the canvas, the four disposal modes and the transparent index are `richimg`'s own, so the composited output matches what browsers show. `default-features = false`: the dropped defaults are encoder-only helpers. |
| `png` | =0.18.1 | APNG decode inside `richimg` (image-rs, MIT OR Apache-2.0, fuzzed on OSS-Fuzz). Supplies the frames and their `fcTL`/`acTL` control data; the three dispose ops and two blend ops are `richimg`'s. A still PNG never reaches it — that stays GTK's decode. |
| `image` | =0.25.10 | BMP decode inside `richimg` (image-rs, MIT OR Apache-2.0, fuzzed on OSS-Fuzz), with only the `bmp` feature: no other format, no `rayon`. Preferred to a decoder of our own, which would be more hostile-input code for no gain, and to `zune-bmp`, a smaller tree with a smaller audience. It brings `moxcms`, `pxfm` (both BSD-3-Clause OR Apache-2.0), `bytemuck` and `num-traits`. A still BMP decodes on the main thread, as a still PNG does. |
| `glib-build-tools` (build) | 0.22 | `[build-dependencies]` only, never linked — `build.rs` uses it to compile the bundled-icon `GResource` (see the `icons.rs` row). |
| `winresource` (build, Windows host) | 0.1 | Windows-host `[build-dependencies]` only, never linked — `build.rs` uses it to embed the Win32 icon/`VERSIONINFO` resource section, the shell-facing icon channel (`packaging/windows/README.md`). |
| `tempfile` (dev) | 3 | Test-only — temp files/dirs for `session`/`workaround`/`atomic_io` filesystem tests, and the `links` image-containment tests. |
| `gtktest` (local, optional) | — | Test-only, enabled by `gtk-integration-tests`. Workspace member; the `#[gtktest::test]` registration attribute (a proc macro must be its own crate). |
| `inventory` (optional) | 0.3 | Test-only, enabled by `gtk-integration-tests`. Link-time registry that lets every `#[gtktest::test]` body register with the main-thread suite without a hand-maintained list. Deliberately uncounted — see the comment above it in `Cargo.toml`. |
| `libc` | 0.2 | Already present transitively via `gtk4`; direct dep for `atomic_io`'s `umask(2)` query and `forensics`'s POSIX signal surface, plus the CRT's `signal(SIGABRT)` on Windows (glibc already exports the backtrace machinery, so crash reporting needed no new crate). |
| `regex`, `walkdir`, `rustls-pki-types` (xtask) | 1, 2, 1 | **Not in the application.** The `xtask/` crate's own dependencies: the build gate's two, and the reader of a private key file for signing the update manifest. It also uses `ring`, `serde`, `toml` and `tempfile`, as the application does. None reaches the shipped binary as `xtask` uses it — nothing in `src/` depends on that crate. All were already in `Cargo.lock` through the application's own tree, so the gate added nothing to fetch or to audit. |
| *(none — GIO FileMonitor used instead of notify)* | — | Live reload uses `gio::FileMonitor` (inotify on Linux) via the GIO already linked. No extra crate. |

### System dependencies

| Component | Role |
|-----------|------|
| GTK 4 | Widget toolkit and main loop. 4.6 works; a defensive XCompose-size workaround fires only when `~/.XCompose` exceeds 8 KB — see GTK4Rs/AP-3. GTK ≥ 4.12 recommended. |
| GtkSourceView 5 | Source editing and code highlighting (`libgtksourceview-5`). The editor's Markdown language is not the system's: `mdlanguage.rs` compiles a corrected copy of GtkSourceView 5.4.1's `markdown.lang` (`data/language-specs/`, LGPL-2.1-or-later, its header names the change and the upstream-tracking duty) into the binary and puts it first on the language manager's search path. |
| GLib / GIO | Application lifecycle, single-instance activation, async file ops. GIO abstracts the IPC backend per platform — D-Bus where a session bus exists, a named mutex plus hidden-window forwarding on Windows — so the app wires only `startup`/`activate`/`open` and never touches either directly. |

**Linux, macOS and Windows all build from this one source tree.** Linux is the
*reference* platform — the canonical host for the POLICY gates, never lowered to make
another platform pass — but it is not the only supported one. What differs per platform
is deliberately small, and every difference has the same shape: the platform is missing
a **transport** or a **source** that GTK/GIO supplies elsewhere, so a thin module
supplies it and hands straight off to the shared machinery. Behaviour never forks per
platform.

| Platform | Toolchain & packaging | What the platform lacks, and what supplies it |
|---|---|---|
| **Linux** (reference) | Distro GTK4 / GtkSourceView 5; `packaging/linux/install.sh` | Nothing structural. A launch whose running instance does not answer would end without opening its file → `platform/linux/handoff.rs` opens it in an own process, which leaves the saved session and its recovery to that instance (TDD 8.7). `workaround.rs` defends the GTK 4.6 XCompose crash on hosts below 4.12 (GTK4Rs/AP-3). An `autofs` map mounts a remote host on a mere lookup → `platform/linux/automount.rs` reads the mount table to tell the link walk which directories are maps, without touching them; it keeps the table and re-reads it only when the kernel marks it changed, and assumes the stock maps when it cannot be read. A sign-out reaches the application only if it registers with the session (GTK 4.6, set in `lib.rs`) or, on Plasma, as `SIGTERM` → `platform/session_end.rs` (every unix) writes the recovery copies and quits (TDD 22.21). |
| **macOS** | Homebrew GTK4 on the Quartz backend; `packaging/macos/` → `.app` bundle | No D-Bus session bus, so GIO cannot do single-instance activation → `sessions/src/platform/mac/single_instance.rs` elects a primary and forwards a second launch's arguments (the application's end of it is `platform/mac/handoff.rs`); a launch counts as handed over only once the primary confirms it, and a primary that is ending refuses (`sessions/src/platform/mac/single_instance/reception.rs`); when the primary is frozen, the launch goes on in a process of its own that leaves it the session (TDD 8.7). Finder names a new copy's documents in an Apple event, not in its arguments → `platform/mac/launchevents.rs` reads that event before the election, so a launch that hands over takes them along; it also recognises documents that reach a named session while it runs, which `app/openbatch.rs` passes to the everyday one (TDD 33.16). An application may not bring itself to the front → `gtkbase/src/platform/mac/giveway.rs` has the launch that handed over do it. A `/net`-style automount map mounts a remote host on a mere lookup → `platform/mac/automount.rs` tells the link walk which directories are automount maps, via `statfs`, without triggering them. Quartz never reads the light/dark appearance into `GtkSettings` → `gtkbase/src/platform/mac/appearance.rs` observes it and writes the setting. GDK's Quartz backend tags every toplevel a candidate *primary* fullscreen window with no dialog/transient exemption, so a dialog raised over a full-screen parent seizes a Space of its own → `platform/mac/fullscreen.rs` reclassifies a secondary window's `NSWindow` as *auxiliary* before GTK attaches it. In native full screen AppKit keeps the title bar in an invisible window of its own lying over the toolbar row, and once it holds the pointer, toolbar clicks are lost or hit the wrong button → `platform/mac/fullscreenreveal.rs` makes that window ignore the mouse and hides its window buttons on every enter. GTK takes one application-wide menubar model while this app's menus carry per-window content, so nothing keeps the native menu pointed at the active window → `platform/mac/menubar.rs` re-exports it on activation, and `window/chrome.rs` builds no in-window bar there. AppKit adds its own full-screen item to any View menu, beside the application's own View ▸ Full Screen → `platform/mac/fullscreenmenu.rs` switches AppKit's off before GTK starts. The same file makes AppKit ignore the window state it keeps, whose question after a crash would stop a launch before it has a window. A key pressed in a native file panel never becomes a GTK event, so the menu bar would act on the document behind it → `platform/mac/nativekeys.rs` replaces three methods of GTK's private menu classes, so that only the standard editing keys (given to the panel's text field) and Quit act while a window that is not GTK's has the keyboard. A file panel is left without the keyboard when a sheet of its own closes → `platform/mac/sheetkey.rs` gives it back. A `.app` bundle is required before the app has any Dock or Cmd-Tab identity (`Info.plist`, never GTK's icon theme). **Not abstracted away:** macOS reserves the main thread for windowing, so the integration suite reaches this platform only through `src/gtk_suite.rs`, never `--lib`. **No GVfs at all** (Homebrew has no such formula), so GIO resolves no `http`/`https` URI — which is why remote images are fetched by `fetch.rs` on *every* platform rather than through `gio::File::for_uri` (GTK4Rs/AP-292). Unlike the seams above this needed no `platform/mac/` module: the missing transport was replaced for everyone, which is the preferred shape whenever the substitute is portable. |
| **Windows** 10/11 x64 | gvsbuild GTK4 under MSVC; `packaging/windows/` → per-user installer | No app-side single-instance seam — GIO has no Win32 backend for it, and none is needed: uniqueness rides a D-Bus session bus here as on Linux, GLib autolaunching one by spawning `gdbus.exe` from beside the GLib DLL. Uniqueness is therefore a **packaging** obligation owned by `packaging/windows/stage.ps1`, not a code one (GEP-39). The integration suite runs unmodified. GDK-Win32 never reads the Windows light/dark setting into `GtkSettings` → `platform/win32/appearance.rs` polls `AppsUseLightTheme` and writes the setting through `colorscheme`, change-gated so a steady state costs one registry read per tick. A second launch drops its right to come to the front when it exits, and `gtk_window_present()` never asks Windows for the front → `platform/win32/foreground.rs` passes the right to the running instance just before the file is sent, and that instance then asks. GLib's session bus ends three seconds after its last client, and an instance started in that moment gets none and becomes a primary nobody can reach → `platform/win32/handoff.rs` retries the bus before registering, and opens the file in an own process when the running instance does not answer (TDD 8.7; the decision is `app/handoff.rs`, shared with Linux). GTK never asks DWM for a dark caption, and DWM keeps the last value per window → `platform/win32/frame.rs` sets it from the same desktop-lightness probe as the rest of the chrome, on realize and on every theme flip. A native crash reaches the process as an unhandled SEH exception or a CRT `abort()`, never a signal → `support/src/platform/win32/crash.rs` takes both and `support/src/forensics/exception.rs` writes the report `signal.rs` writes on unix. An open session outlives a bus that ends under it, and a launch right after a crash first waits for the copy that is still ending; which process has a session, which answers for it beside that one, and which has lost the bus are published in named shared memory (`sessions/src/platform/win32/`). `platform/win32/` also carries the native-frame maximize repair described below. |

The platform-conditional code is **four modules** in this crate (plus `winplace`'s own
`x11.rs`, `win32.rs` and `macos.rs`, gated the same way at their declarations), gated for three different reasons:
`workaround.rs` is `cfg(unix)` because its subject **does not exist** off unix
(and it actively runs on a GTK 4.6–4.11 Linux host — the gate is "not applicable
off unix", never "already dead"; GTK4Rs/AP-3), whereas `platform/mac/` and
`platform/win32/` exist because GTK **does not do something** there that it does
elsewhere, and `platform/x11.rs` exists because GTK **does something it does not expose**: its X11
backend places popovers by screen coordinates it never hands the application.
`platform/x11reply.rs`, beside it, keeps an empty clipboard reply from crashing GTK before 4.7.2, and
`platform/tooltipinput.rs` lets a press on a tooltip through to the page, because GTK would go on
using the tooltip after freeing it. The
platform seams are gated at their declarations in `platform/mod.rs`
rather than at the crate roots, so each gate is a single fact shared by both crate
roots (`lib.rs` and `gtk_suite.rs`) instead of two declarations that can drift.
The platform modules are the only sanctioned places to call the OS directly
(POLICY § Architecture rules); they detect and hand off to shared machinery, and
theme nothing themselves — the *how* of each repair is documented in the modules'
own comments.

Platform-specific notes that shape the architecture:

- **User directories resolve per platform.** `XDG_CONFIG_HOME`/`XDG_STATE_HOME` are
  honoured first everywhere; only the *fallback* is platform-specific (`HOME`-relative
  on unix, `%APPDATA%`/`%LOCALAPPDATA%` on Windows). The split is deliberate:
  configuration should roam between machines; session state (window geometry) should
  not. Both are hand-rolled from `std::env` — `glib::user_config_dir()` is banned
  project-wide (`clippy.toml`).
- **Window decorations differ by design.** `lib.rs` sets `GTK_CSD=0` under
  `#[cfg(windows)]` to take the native Win32 frame; this holds only because the app
  has no custom titlebar — a `set_titlebar()` anywhere would silently restore CSD.
  The native frame is what supplies the window's resize borders on all edges, the
  Alt+Space system menu, and Snap Layouts (the maximize button hit-tests as
  `HTMAXBUTTON`, with no manifest opt-in); under CSD the window has none of them. The
  variable is set in-process rather than by the installer or a launcher so the frame
  does not depend on how the binary was started, and it is not in
  `.cargo/config.toml`'s `[env]` because it is a GTK-wide variable: on Wayland it can
  leave a window undecorated. The design ceiling is "native frame, GTK interior" — GTK4
  has no maintained Windows theme, so imitating Windows chrome in CSD is not pursued.
- **`gio::FileMonitor`** is backed by `ReadDirectoryChangesW` instead of inotify;
  live reload is verified across that substitution. That backend watches a handle on
  the folder it opened, not the path, so a folder deleted or moved away and recreated
  leaves it watching nothing; `window/rewatch.rs` polls the folder's identity and
  attaches a new monitor when it changes (`platform/win32/folder_identity.rs`). It
  also spells a share's folder `\\?\\\server\share\…`, which `CreateFileW` refuses, and
  returns a monitor that never fires, so for a document opened through a UNC path the
  same poll stamps the file itself and re-reads it when the stamp moves
  (`platform/win32/unc_monitor.rs`). The backend also reports nothing when a file is
  renamed onto the watched name, unless the old name begins with it. So while a document
  is recorded deleted, the same poll stamps its file, and a return by rename is re-read
  rather than left reading "deleted" (`window/rewatch.rs`).
- **Pango's Win32 font map falls back only through its own alias table**, never over
  the installed faces as fontconfig and Core Text do, and its tables for the generic
  families name no Korean face a stock Windows installs. The preview's prose escapes
  this by drawing in the desktop face (Segoe UI, whose table does name one); its code,
  and the PDF sink, which lays unthemed text out in Pango's default `serif`, do not.
  So the desktop face is appended after every family the PDF sink requests and after
  the code face on both surfaces (`platform/win32/script_fallback.rs`, composed by
  `pangospan::family_with_fallback`), and after the editor's `monospace`, in CSS
  (`window::editor_face_css`). Elsewhere nothing is appended. The same table
  takes Segoe UI to MS UI Gothic for `▶`, which covers it with a 9pt bitmap speck, so
  a themed disclosure glyph the page's face cannot draw is LED by Segoe UI Symbol
  instead (`widgets/disclosure.rs`'s `glyph_family`; appending would never reach it).
  And it takes a combining mark the lead face lacks (Georgia, which `serif` and Sepia
  lead with, lacks U+0303) to another face in a run of its own, where HarfBuzz cannot
  place it on its letter. So a cluster — a letter and its marks — whose lead face has the
  letter but not every mark is set in Times New Roman, cluster by cluster, in the
  preview's buffer (a tag), its table cells (a span) and the PDF's layouts (an
  attribute), all through `pangospan::mark_cover`; the text is untouched. Both that and
  `glyph_family` ask `pangospan::lead_face`, which needs the stack spelled as GTK hands
  it to Pango, names joined by a bare comma (`CssSafeFontStack::pango_family`).

### Integration boundaries

- **Filesystem ↔ Recovery snapshot**: a document's buffer is periodically written
  to a *swap file* in the user state directory while it is at risk — dirty, or its
  file deleted or emptied — so an unclean exit (a SIGSEGV, an OOM kill, a power
  loss) no longer discards work that exists nowhere else. This is the
  one write path besides save, and it is deliberately not the same one: it must be
  owner-only from the first byte and must never block the main thread, neither of
  which `atomic_io` provides. The write opens a co-located temp with GIO
  `replace_async` (`PRIVATE` → `0600` from the first byte) and **renames it into
  place only after a complete write** — owning the promote decision rather than
  calling `replace_contents_async`, which renames a truncated temp over the previous
  good snapshot on an ordinary disk-full (GTK4Rs/AP-167). It shares GLib's I/O thread
  pool with document I/O, which is why `docio/` caps its own use of that pool rather
  than letting a slow filesystem make snapshots late (GTK4Rs/AP-243). Recovery data is
  never written next to the user's document: a central directory keeps each open
  file's `gio::FileMonitor` from seeing a stream of events it would then have to
  learn to ignore, and works for read-only directories and untitled buffers alike.
- **Filesystem ↔ Document**: the application reads a file into the Source buffer
  and writes it back on save, both through `docio/` and therefore both off the main
  thread — a window never waits on a filesystem. Saves are content-gated rather
  than mtime-gated — the on-disk bytes are compared against the baseline last read,
  so a coarse filesystem clock cannot mask a real conflict — and are written
  atomically, so a crash mid-write cannot tear the file. Every read of a document
  path, including a re-read of one already open, passes `limits`' admission test
  first. A two-sided text merge is out of scope.
- **File watcher ↔ main loop**: a `gio::FileMonitor` is attached per open file.
  Events arrive on the GLib main loop directly, with no background thread, and the
  monitor's lifetime follows the tab that owns it. **No event decides anything on its
  own** — every one of them, deletions included, is answered by a re-read, and whether
  a change is ignored, reloaded, raised as a conflict, or recorded as the file being
  deleted or emptied out from under its buffer is decided by a pure function of what
  that read found and the document's state. The re-read is the whole of how a deletion
  is detected (a `NotFound` is an observation, not a failure), because an event that
  *says* `DELETED` is also what the platform reports for the rename every careful
  external writer performs; a loss is therefore concluded only from a second read a
  settle interval later, which is the one mechanism serving both losses. The
  behavioural contract is TDD §3 and §5.
- **Single-instance activation**: a second launch with file arguments is
  forwarded to the primary instance's `open` handler; no second process starts,
  unless the primary does not answer (TDD 8.7).
  The transport is per-platform and the difference stops at the transport — every
  path delivers the same `gio::File` list to the same handler. GIO's D-Bus
  forwarding serves **both** Linux and Windows; the platforms differ only in how
  the session bus comes to exist (a running user bus on Linux, GLib autolaunching
  one via `gdbus.exe` on Windows, which is why that helper is a shipping
  requirement — GEP-39). macOS is the only platform with no transport of its
  own, and `sessions::platform::mac` substitutes one. macOS also has an
  independent LaunchServices reuse path that is not ours; GTK's Quartz backend
  routes it into the same `open` handler, from inside the main loop's own wait, so
  `platform/mac/openwake.rs` ends that wait after each request and whenever a window goes.
  Reuse is keyed by the application ID, so `--instance NAME` gives a separate,
  reusable copy by giving it its own ID (`com.extollit.scribobulate.<name>`), and
  its own state folder, program name and title suffix with it (`sessions::name`). On
  macOS the rendezvous files carry a short tag of the name's key.
  A running copy can move to another name (`sessions::identity`, TDD 8.22): on Linux and
  Windows a second small `gio::Application` registers the new ID and hands on what arrives
  to a handler, and the old ID is released from the bus; on macOS the new lock and socket
  are taken before the old pair is dropped. Sessions ▸ Save As is what moves it
  (`app/rebind.rs`). Rejected: moving every window to a second application object, which
  means rebuilding every command and shortcut and running startup work twice; changing the
  ID of the same object, which GTK refuses while it runs, and stopping it first gives up the
  old name before the new one is sure; and restarting under the new name, which loses undo
  history.
  A `--new-instance` process takes no part in reuse. It still asks the same transport
  whether another copy runs, and holds a second name (`<application ID>.separate-copy`; a
  shared lock on macOS) so that the next one finds it. Beside another copy it leaves the
  saved session to that one (`session::leave_to_running_instance`, TDD 8.5). Started
  alone, it only borrows the session, until an ordinary launch takes it back
  (`session/lent.rs`, two files in the state directory, the same on every platform).
- **Dependencies ↔ Distribution (third-party notices)**: the licence notices the
  shipped dependencies require reach the user through one file,
  `THIRD-PARTY-LICENSES.md` at the repository root, which the About dialog names and
  every platform's packaging stages into its artefact. The file is **derived and
  unversioned**: `build.rs` writes it on every build by concatenating the **notice
  sections** in `notices/*.md` — hand-authored, versioned, one file per section,
  emitted in filename order, so a numeric prefix is the section order — and appending
  the grammar licences `two-face` reports for the syntax set actually linked.
  `src/notices.rs` is the test that the output carries both halves. What the file may
  contain is bounded by the same graph the release tooling draws: `deny.toml` is the
  licence allowlist and advisory check over the shipped dependency graph (three
  release targets, default features, no dev-dependencies), and `about.toml` with
  `about.hbs` generates the Rust-crate attributions from that graph. A bundled
  non-Rust runtime (macOS, Windows) is attributed by its packaging's own manifest and
  verify script, outside this path.

Commands and their parameters, the annotation storage format, and the
reading-theme file contract are specified in [SCHEMA.md](SCHEMA.md).

## Module responsibilities

Every module below runs on the GTK main thread; the work that leaves it, and where
each kind runs, is described under [Concurrency model](#concurrency-model). A row names
what a subsystem *owns*; how it does so is in that subsystem's own module headers, which is where a
reader who needs the mechanism is already looking.

| Subsystem | Responsibility |
|-----------|----------------|
| `main.rs`, `lib.rs` | Entry points. `main.rs` only delegates; `lib.rs` is the crate root that owns the module list and `run()` — `GtkApplication` setup, single-instance registration, the Cairo renderer override and the `activate`/`open` wiring. The crate is a library so test targets can link it. |
| `app/` | Application-scoped concerns: the command enums and the toolbar-layout toggle list every surface offering it is built from, `app.*` action registration, menu-bar and mnemonic construction, binding each command's keystrokes from the keymap, and file opening — including the synchronous cold-start claim and the single-pass open handler that keep two overlapping launches from targeting windows twice. Also the argv shaping (`shape_argv`), including expanding a file pattern no shell expanded (`argglob.rs`), and the `gtk::Application` subclass whose `local_command_line` applies it to the arguments GLib really parses, which on Windows is the process command line, not the argv `run()` passes (`application.rs`), and what a launch does when it cannot join the running instance (`handoff.rs`, Linux and Windows). Also this editor's connection to the session manager, joined again when it is lost, and a separate copy's short ones (`managerlink.rs`). `sessionsmenu.rs`: the Sessions menu's commands: New (which asks every window's unsaved-changes question before closing any, through `window/departure.rs`), Open with the application's one list of sessions, what turns them off, and answering `come-forward`. `sessionsmanage.rs`: Manage, which asks the session manager for its window, and renaming this session when that asks. |
| `support/`, `fetch/`, `updater/`, `sessions/`, `gtkbase/`, `handin.rs` | The crates under both programs, none but `gtkbase` with GTK in it, each depending only downward: `support` (logging, crash reports, atomic writes, the device-name rule, the private state folder) on no other; `fetch` (every network access) and `sessions` (session names, identity and the messages of the session manager) on `support`; `updater` on `support` and `fetch`. `gtkbase`, on `support`, is what any window of either program needs of GTK: what has to be set before GTK starts, following the desktop's lightness, passing on the right to come to the front, on X11, asking for an asked-for window as the reader's own action so that the window manager goes to its virtual desktop and activity (`front`: `present` alone is refused across desktops, and this refuses itself once the reader has used another window), accessible names and tooltips, letting go of the keyboard before a text field goes (`focusrelease`), Windows' title bar in the desktop's lightness and a maximized window's size (`platform/win32/caption.rs`, `maximized.rs`), and macOS's bundle paths, Dock tile and menu bar. `manager/`, the second program, is built on these five, and `xtask/src/walls.rs` holds that neither program's crate is built into the other, nor GTK into the first four. `cargo xtask lint-references` holds those directions. The manager is a program of its own so that it stays small and a fault in the editor's code cannot reach it. What a crate may not know (the state folder, the application id, session names, limits, the names log records are filed under) is passed in by `handin.rs` as `support::logging::Host` and `updater::Host`. The crates share the application's version (`scripts/build_flags.rs`), and their test stand-ins are behind a `test-support` feature that no delivered build enables. |
| `window/` | Per-document window UI; `mod.rs` is a thin orchestrator over one-concern submodules. Owns the persistent chrome, status bar and per-button-wrapping toolbar (no chrome sets the window's minimum width), the app-wide toolbar and split arrangements, tab lifecycle including cross-window drag, session restore and close, action registration and sensitivity, Back/Forward, the document and toolbar context menus, toasts, split-pane scroll sync, the live-preview debounce, zoom and its wheel input, the sidebar panes and their filters, and the outline and annotation navigators. |
| `window/focushere.rs` | Focus Here in Editor / in Preview: carries a selection to the other pane through the original source (the source map's character-precise `select_span` / `buffer_span`, then CriticMarkup's shift table; a table cell through its own per-cell map), switching a single-pane mode first, then places the panes through `focusplace`, focuses on the next idle and plays the spotlight. |
| `window/focusplace.rs`, `focussolve.rs` | Where Focus Here leaves the panes: the target pane leads, at a scroll value that centres the place and in Side by Side keeps it in view in both, against the sync's own mapping. `focussolve` is the pure solver; `focusplace` reads the panes, and solves again once line heights are in unless the reader has moved on. |
| `window/panescroll.rs` | The one route for a command that scrolls a text pane on purpose (Find, Go To Line, outline and annotation jumps, Back/Forward, Undo/Redo). It makes the moved pane lead the split scroll sync first, so the other pane follows instead of pulling it back; scrolling the editor to a mark, or the preview to a link fragment, a heading, a table cell, a buffer line or a buffer offset, any other way is a lint error. Restoring a reading position after a re-render, zoom or mode switch is not navigation and must not lead: it reaches the line seam, or its fresh-view sibling for a just-built view, past the ban, with the reason at each call. |
| `window/pointergrab.rs` | Releases the pointer grab GTK leaves in place after a release of a button above 5 that carries no button mask (the mouse's thumb buttons on X11; Wayland, Windows and macOS clear it themselves). Until it is released, the cursor and the next click go to the widget the press landed on. It makes the window's content insensitive and sensitive again in one main-loop turn, and keeps the keyboard focus and every text-view and label selection as they were. |
| `window/splitplace.rs` | Which place in one pane of a split matches the top of the other, for the scroll sync: the character at the top row, not the line, in a table the row by its source line, and at a picture on a line of its own the fraction passed. |
| `window/glide.rs`, `pictureglide.rs` | The preview's way over a picture the reader scrolls past in the editor, so that it is seen rather than leapt; every other sync writes at once. `pictureglide` is the pure arithmetic, of the fraction and of the glide's steps. |
| `window/reloadplace.rs` | Keeping both panes of a split where they were across a reload: each pane's own place, and the hold on the scroll sync until both are back, which the reader's own scroll ends early. |
| `window/panestay.rs` | The same for a new layout of the same text (a zoom, a theme change, another pane size), by the character at each pane's top, on the same hold; it keeps the one pane of Edit and of Preview too. |
| `window/typingview.rs` | Brings the editor's caret into view after a key moved it while GTK is still measuring a new layout, or after a paste, as the measuring cuts GTK's own scroll there short. |
| `window/panefocus.rs` | The one rule for which pane of the document gets the keyboard when what the window shows changes: a new window, a tab switch, a change of view mode, an explicit reload, and hiding the sidebar section that held it. |
| `window/caretcarry.rs` | Where the editor's caret is after a switch out of Preview: on the line put at the top when it would be out of view. Moved in the same turn when that is certain however the text wraps, otherwise decided against the laid-out text a few frames later. |
| `window/editorstay.rs` | Leaves the editor where it is, to the pixel, when a hand-off (a change of view mode, a background tab's preview built again) carries a place that was read from it; puts the character at the top edge back when the new width wraps it anew. |
| `window/menufocus.rs` | Gives the keyboard back when a menu-bar menu closes, which GTK leaves on the bar: to the widget that had it, or to the document on screen. Nothing on macOS, whose menu bar is the system's. |
| `window/find.rs`, `window/findbar.rs`, `window/find/` | Find in both panes: which pane a find acts on and the per-tab match state; each step to a match recorded as Back/Forward history, and a traversal onto one made the current match again; the shared bar's binding to the active tab; and, GTK-free under `find/`, the matcher, options, history, search-in-selection scope, highlight plan and body-text mapping. The editor's half is `GtkSourceSearchContext` for a literal query. A regular expression is searched by the application (`find/lineends.rs`, on the text with LF endings in a CRLF document, the matches mapped back), and that list answers for the count, the steps and replacing; the engine still lights the matches where it finds the same ones. Every replacement, of either kind of query, is made by the application, from the last match back, never by the engine's own replace. |
| `window/{save,export,export_pdf,import,reload,backingloss,rename,rewatch}.rs` | The GTK edge of the document operations — Save, Export to HTML and PDF, Import from HTML and from a URL, live reload and its conflict handling, backing loss, rename, and re-attaching live reload where the monitor is bound to a folder that was replaced, or polling the file where the monitor never fires (Windows): the dialogs, notices and monitor choreography. Filesystem work is delegated to `docio/` and `support/src/atomic_io.rs`. |
| `window/editbar/`, `format/`, `clipboard.rs`, `lineendings.rs`, `macwordnav.rs`, `mdlanguage.rs` | Editing: the Format commands (display-free core in `format/`; the application path, insert dialogs (with Insert Link's Section heading picker), the format bar in its two shapes, the caret overlay, the Enter conveniences and Tab / Shift+Tab on a list item in `editbar/`). A numbered list that gains or loses an item is renumbered by one pure function, `format::renumber`, whichever edit it was; `editbar/renumber.rs` finds the list in the buffer, makes all its changes in as few edits as leave the marks in it and the page in place, keeps them in one undo step with the edit, and hears the edits GTK makes itself (deletions and typing over a selection); what the editor puts on a clipboard, the application's one writer of clipboard text and of the HTML beside it, and the pastes the application makes itself, of another application's HTML and of text beside a numbered list (`clipboard/paste.rs`); the no-lone-carriage-return rule at both doors a document arrives by, and the one keeping the caret and selection out of the middle of a CRLF; macOS word navigation; the editor's Markdown highlighting language, the one route to GtkSourceView's language manager. |
| `swapfile/`, `window/swap.rs`, `window/swaprecovery.rs` | Crash recovery: the display-free swap-file codec and naming (in the `sessions` crate, since the session manager counts recoverable work), baseline digest and recovery decisions; the debounced write edge that promotes a snapshot only after a complete write; the startup recovery pass. |
| `winstate/` | The typed per-window and per-tab state registry, and the display-free decision cores that read it — Back/Forward history data, the one-writer-at-a-time write gate, the status bar's decisions. |
| `widgets/` | The custom widgets: `hoverdrain`, the one wait between a popover closing and the release of its surface; the floating card every transient anchored card is drawn as (in the window, over a pane — never a separate popover surface a window manager could leave behind) and `menuveil`, which hides each card while a menu drawn over it is open and gives it back when the menu closes, the tab strip, the disclosure toggle, the sprite-filled rule and sprite icon, the theme-sprite painting helpers (`tile_texture`, `draw_sprite_into`, the scene draws), `surfacecache`, the once-per-texture cairo surface they paint from so the Cairo renderer does not re-convert a sprite's pixels every frame, and `spriteroute`, the measured-cost rule that sends a small tile over a large rect to GSK's repeat node instead, and every sprite drawn once to GSK's texture node from device scale 2, the spotlight (the one-shot glow a command plays over a span of either pane after moving the reader to it) and the desktop motion preference it asks first (a leaf its own test process reads against a real `GtkSettings`), the wrapping toolbar row, and the Markdown table with its link cells, their mouse selection, the ink their selected text is drawn in, and the one writer of a cell's attribute overlay that find's washes and that ink share. |
| `renderer/`, `tags.rs`, `span.rs`, `readingpos.rs` | The render pipeline from the parsed event stream to buffer text: the raw-HTML allowlist and tag lexing, the one ordered reading of a raw-HTML block that the preview, the export and the anchor walk all replay (`htmlblock`), disclosure identity and pairing, the cut that makes blocks of a disclosure which begins a task (`tasksection`: the parser hands its tags over as inline HTML), the front-matter walk seam every whole-document parse reads through, image extent decisions, and the cut that keeps each Pango item of a very long paragraph short enough to measure (`itemsplit`, run by the full render and the fold splice alike), and the image that is put in place of its placeholder once it has been fetched (`lateimage`); the preview's `GtkTextTag` set with its display-free spec; the named block spans a painter reads; and `DocPosition`, the one document coordinate both panes resolve. |
| `preview/`, `codeview/`, `decorplan.rs`, `affordance.rs`, `keynav.rs`, `farscroll.rs`, `taskbox.rs` | The read-only preview: its construction, interaction, scroll and CSS wiring; the reading position a rebuild or re-wrap puts back, a buffer line plus the character in it at the top edge, since a paragraph that fills many screens is one line (`preview/lineanchor.rs`); a navigation into a pane still measuring a refill, which takes that restore over (`preview/refillnav.rs`); the reader's own wheel and keys meanwhile, which move that place (`preview/readerinput.rs`); an image that arrives later and makes the page grow, at once or when the page is at rest (`codeview/growth.rs`); `CodePreviewView`, the `GtkTextView` subclass that self-draws every decoration (one painter per decoration, plus the annotation comment card); the display-free paint plan, affordance geometry and key-navigation decisions those painters read; the task checkbox's shape, which the PDF sink draws too; and every far scroll, re-issued only against a settled layout and stopped where the reader clicks mid-travel. |
| `fold.rs`, `fold/carry.rs`, `preview/splice/`, `window/foldsplice.rs`, `window/foldreveal.rs`, `window/foldcarry.rs` | Disclosure folding: the display-free fold model, and re-keying it to a reloaded text; changing a rendered preview in place for one toggle (a typed verdict, a typestate on the write order); and the window layer's two intents — stay put, or reveal-and-navigate; and carrying a place or a selection across a whole refill when the splice refuses. |
| `outline/`, `outline_view.rs`, `annotations.rs`, `annotations_view.rs`, `sidebarfilter.rs`, `annotate/`, `tasklist.rs`, `sourcemap.rs` | Views derived from the source: the outline model and sidebar, the annotations model and viewer with the CriticMarkup scan-and-mutate core (suggested edits written and rewritten in `annotate/suggest.rs`) and the rule for where a new annotation may be written without changing what the file means to other tools, the one matcher both sidebar filters narrow their lists by, task-list toggling, and copy-as-Markdown — the models display-free, the widgets thin. |
| `export/` | Export to HTML and PDF as one pipeline with two sinks — a function of the source and the same event stream the preview is built from, never of the preview widget. Split along the toolkit boundary so every decision is unit-tested and only measurement and ink touch Pango and cairo. The PDF sink cuts a very long line into runs Pango can measure as the preview does (`renderer/itemsplit.rs`), and refuses to deliver a file in which a line still ran off the page. A comment that highlights nothing is put into the model as the walk passes it (`walk/comments.rs`), never found a place afterwards, so none is left out and none joins the text beside it. Each open container holds its own content, so a collapsible section whose tags do not nest with the lists and quotes around it cannot leave any behind (`walk/sections.rs`). The PDF sink writes a task's box in a two-glyph face the app draws itself (`pdf/boxface.rs`), because the platform's own choice for `☑` is a colour emoji face, which a PDF holds as a picture without text. |
| `htmlclip.rs` | The clipboard's HTML policy, display-free: what a copy offers, which pastes are converted (by `htmlmark`) and which take the text, and Windows' `HTML Format` framing. Its tests hold `htmlmark` against the app's own parser and exporter. |
| `docimport.rs` | What an imported HTML file or web address becomes, display-free: whether it is HTML or Markdown, its encoding, its limits, its proposed name, why it was refused, and (`docimport/whole.rs`) the whole addresses its relative links become. `docio/` reads or downloads it and runs this off the main thread; `htmlmark` converts. |
| `anchors.rs` | Heading anchors: the slugs a heading answers to (GitHub's, and the emoji-free alias), issued once per document walk for the preview and the export alike; document-named anchors (`<a id>`, `<a name>`) and the walk that classifies each as naming a heading or as a bare position; and the one resolver every `#fragment` lookup goes through, which also decides what the Section picker may write. |
| `links.rs`, `limits.rs`, `docref.rs` | Untrusted-input policy: the URL scheme allowlist and local-resource containment gate; the input-cost limits a document is admitted under (single source of truth); and `AnchoredSpan`, the one way a place in a document is held across time ([CAM.md](CAM.md) § Document-Reference), held with its neighbours where a document repeats it. |
| `launch.rs` | The one call that hands an address to another application, which `clippy.toml` bans elsewhere. A document's addresses reach it only through `links::open_url`'s allowlist; `open_file` takes the path of a file this application wrote, checks off the main thread that it is still there, and says why it was not opened. |
| `words.rs` | The one rule for where words begin and end (an underscore separates; an inner apostrophe or hyphen joins), shared by the status bar's word count, a table cell's double-click selection and the spell checker. |
| `spell/`, `window/spelling.rs`, `app/spellmenu.rs`, `window/spellmenu.rs` | Spell checking. `spell/` is display-free: which text is prose (from the parser's own text events), which words of it are wrong, finding and loading the one dictionary in use, corrections, the ignore lists. `window/spelling.rs` is the GTK edge: `refresh` is the one way underlines come to match a document, each tab keeps a list of text its edits touched, and idles work through it. `app/spellmenu.rs` owns the two application-wide settings and the one menu model the menu bar and the editor's context menu (`window/spellmenu.rs`) both show. |
| `datapaths.rs` | Where the application's own data files are looked for, user before system; used for themes and dictionaries. |
| `updater/`, `manager/src/updates.rs`, `manager/src/updating.rs`, `app/update.rs`, `app/updateclose.rs`, `window/updatetoast.rs` | Updates. The `updater` crate has no GTK in it: the signed manifest's format and the public keys it is checked against (both compiled into `xtask` too, which writes manifests), which version is newer, whether a check is due, and one update carried out (`updater/src/run.rs`): it downloads (`fetch/src/download.rs`) into a private folder (`updater/src/staging.rs`), has the file checked and starts it, polled by its driver and knowing no window, so that a process without any can take it over. Given fetched bytes it answers newer, up to date, or refused and why. **The session manager checks, once for every session** (`manager/src/updates.rs`): the schedule, one fetch at a time on a thread of its own, what is announced and once, the skipped version and the first-time question, all kept in `updates.toml` (`manager/src/record.rs`, SCHEMA § The update record). News and the question go to the editor whose window was last in front, and move to another if that one goes without an answer; an answer to a reader's own check moves only if it would have been announced anyway. `app/update.rs` is the GTK edge and checks nothing: the two Help commands, what the Manager says shown as a notice (`app/updatenotice.rs` words it), the reader's answers passed back (`app/managerlink.rs`), and a time limit after which a check the reader asked for has failed. The editor judges "latest" against its own version, since the Manager may be another, and holds news while a failed update is being told. A separate copy starts no Manager and joins one for the time of its check, or to pass on a skipped version; what says it is one is the `--new-instance` launch (`managerlink::this_is_a_separate_copy`), not `NON_UNIQUE`, which an editor with no session bus carries too. An update restarts every session, so that no old editor runs on new files, which could fail where a version brings a different GTK. **The session manager also carries the one update out** (`manager/src/updating.rs`), so the process that checked the installer's signature and digest is the one that starts it. With the installer ready it asks every connected editor about unsaved documents, lists every open session (`manager/src/restart.rs`, for the next Manager) before it tells any to close, watches the sessions' locks, and tells the installer to go on as the last thing it does. An editor's part is `app/updateclose.rs`: the steps shown where the reader clicked, and `window/departure.rs`, which asks every question and closes no window: on `close` the editor asks nothing more, writes down what is unsaved and quits as at a sign-out. A session that has said `ready` is held by `window/freeze.rs`, which takes input from every document window but leaves the notice with Cancel, and closes dialogs, native file dialogs (`saferizer/native_dialog.rs`) included, until the update is over. `app/updatefailed.rs` hears from an installer that failed. **`updater/src/platform/update.rs`** is the seam each platform fills to replace its own copy: it locks the downloaded file, and only the check of that locked file gives the `Verified` that can be started. A debug Linux build asked by `SCRIB_UPDATE_TEST_INSTALLER` treats the download as a shell script to run (`updater/src/platform/update/driven.rs`), for driving the whole feature by hand. A rehearsal build (`SCRIB_REHEARSAL_KEY`, read by `build.rs`) is an optimised copy that updates from `cargo xtask rehearse` on its own machine (`updater/src/rehearsal.rs`), so that real installers prove an update with nothing published. The update record is shared by every build, so what a rehearsal hears is not kept there (`Source::is_genuine`). `updater/src/platform/mac/update.rs` is the macOS half (`platform/mac/update.rs` in the application waits for a window and an answer of the session manager before a new version confirms it started): a helper process, `scrib-manager` in a mode of its own, exchanges the outer bundle once the Manager and every editor have ended (a separate copy is waited for 5 seconds), not at all while a session is still open, and exchanges it back if the new one does not start. The helper is given `XDG_STATE_HOME` and `HOME` and nothing else of the environment. `window/updatetoast.rs` is the notice, which gives way to every prompt about a document and to the export offer; `window/cornernotice.rs` is the widget it shares with the export offer (`window/exporttoast.rs`). A published build is marked by the packaging workflow in the project's own repository (`build.rs`, `published_build`); any other, a fork's installers included, is a source build. The executable holds the mark as text (`updater/src/mark.rs`), and `cargo xtask check-published` reads it back out of each installer the workflow makes. A binary built with the tests' features is never marked, so it cannot pass as published. A manifest is signed only for installers that match the artefacts of the packaging run for the tagged commit (`xtask/src/update/provenance.rs`), never on the word of the checksums on the release. |
| `imagecache/`, `imagedecode/`, the `fetch` crate, `animation/` | Images: the process-wide texture cache in front of decode and fetch, with the queue of remote images waiting for the network (`queue.rs`) and the wiring that fetches them on the pool one at a time (`remote.rs`); the only route from encoded bytes to pixels (content-sniffed, admission-tested, pixel-capped, and screened for SVG XInclude before any decoder sees a byte wherever the librsvg in use is not proven fixed (`platform::svg_decoder_is_delivered_fixed` reads the version of the decoder actually loaded, against `packaging/librsvg-floor`, once per run; the macOS bundle proves its own staged copy), because older librsvg carries CVE-2026-96889; `xinclude.rs` is the GTK-free screen, `screen.rs` the gate whose `Screened` type every loader call takes, `svgencoding.rs` the step after it that hands a UTF-16 or gzip SVG — which gdk-pixbuf's format sniff cannot recognise — to the SVG loader by name, inflating gzip itself to a bound, and on Linux hands every SVG to `rsvg.rs`, which decodes it with the system librsvg loaded at run time, because gdk-pixbuf 2.44 built with glycin decodes with glycin's own loaders and ignores the loader type, and on Windows hands every SVG to the `svg` loader by name, the one whose librsvg the screen's stand-down read, the record of refusals, and the ledger of which tab was told about which — a decode knows no document, so the render that shows a refused image's placeholder reports it under the tab it renders for (a theme sprite, under the theme), and `window/imagerefusal.rs` turns that into a status notice in the window holding that tab, or the window in front for the theme), and `differential/`, compiled only for tests, is that screen's differential test: generated and mutated SVGs the screen lets through are judged by the librsvg this platform loads, after an entity check keeps the flaw itself unreachable (TDD 2.23d–2.23i); the one network transport, in which every request ends within a limit whatever the server sends and a panic in the HTTP client is a failed request (`fetch/src/deadline.rs`); and animated playback — policy, frame scheduling, the pool worker, the paintable, visibility, and theme sprites. |
| `theme/`, `sprite.rs`, `palette/`, `cssfrag.rs`, `icons.rs`, `gtkbase/src/colorscheme.rs` | Appearance as data: the reading-theme engine (key registry, file model, resolution, decoration precedence, search path and merge) with no per-theme knowledge; sprites from a themes file or compiled in; the resolved palette, its WCAG maths and per-surface inline-code chips; the CSS fragments the preview and HTML sinks share; the icon names; and which GTK settings carry the desktop's lightness. The theme is preview-only; its rules, and zoom's, are in [THEMING.md](THEMING.md). |
| `keymap/`, `data/keymaps/` | Keymaps: one shipped file per platform, with the reader's `keymap.toml` merged over it at startup — the one table every surface that binds or shows a shortcut reads. For the file format, see SCHEMA.md. |
| `instance.rs` | `--instance NAME` taken from raw argv before logging starts and before the application registers. The switch names a session and keeps its spelling, since launchers and scripts use it. |
| `app/rebind.rs`, `app/sessionsaveas.rs`, `sessions/src/replace.rs`, `sessions/src/contents.rs`, `window/swapmove.rs` | Sessions ▸ Save As: a running copy becomes another session. `rebind.rs` owns the order of the steps, what undoes each, and the list of what took the old name when it was made and has to be told of the new one; it asks nothing of the reader itself, so that the session manager can ask for the same steps, of which a rename leaves nothing under the old name. `replace.rs` is the replacement of one session's files by another's that a crash cannot leave half done, `contents.rs` says which files those are, and `swapmove.rs` moves the crash-recovery copies. The action and its dialogs are `sessionsaveas.rs` and `window/sessiondialogs.rs`. For the folders a crash can leave, see SCHEMA.md. |
| `sessions/` | Sessions. `name.rs`: what a name may be, its reversible key, and the one place the application ID, the state folder (`instances/<key>/` under the default's), the program name (`scribobulate-<key>`) and the window-title suffix are derived from it; without a name, all four are the default's. `current.rs`: the name this process has now, changed by one function and read from any thread. `lock.rs`: the lock file that says a session is open (TDD 8.21). `store.rs`: the named sessions on disk. `replace.rs`: one session's files put in place of another's. `alter.rs`: a closed session added, renamed or deleted, each under its lock and following no link out of the folder. `identity.rs` and `platform/{bus,win32,mac}`: claiming and giving up an application ID while running, and each platform's single-instance transport. `messages.rs` (every message and its one spelling, `messages/`), `platform/rendezvous/` and `platform/answering.rs`: the Manager's private lock and socket (Windows: a locked file and a pipe) and the record in the state folder of where it is met, which another account cannot claim ahead of it, the answering of its callers, a few at once, and the connection each editor keeps, both ends. `reach.rs`: telling another session's running copy to come forward with the windows it has, by its `come-forward` action on the bus or, on macOS, a word on its socket; a copy the bus does not reach but its lock shows open is not started again. `manager.rs`: how an editor that holds its session starts a Manager, what environment the Manager is given, what a session the reader chose is started with so that its window comes to the front (TDD 33.40), and opening files in the everyday session from another one (TDD 33.16). |
| `manager/` | `scrib-manager`, a program of its own: one for each user's state folder. An editor that owns its session starts one once it holds the session's lock (`session::tell_the_manager`), joins it (`app/managerlink.rs`) and goes on without it: the Manager gone, or not to be had within 30 seconds, switches off what needs it, in one function, for the life of the editor (TDD 33.18). It is started at idle and once for a burst, detached so that it shares no terminal, process group, descriptor or parent with the editor (`support/src/detached.rs`; it leaves the editor by itself, `--detach`, so that spawning it costs the same however large the editor is, and the main loop reaps what was spawned); one that is not elected asks the elected one to look, and ends. The Manager keeps no list: it lists the sessions, waits on each held lock, and ends when none is held, never before. Editors stay connected to it (`manager/src/editors.rs`, which knows which had a window last in front); a connection says nothing about what is open. Each editor has one line at a time waiting, and the launches' `look` goes ahead of them (`manager/src/inbox.rs`); ending, it still takes what they have written. The proxy and certificate variables of the launch that started it decide for every session, which is accepted. It checks for updates for all of them and carries an update out (the updates row), waking for a check at most once an hour, and not at all with automatic checks off; while an update is under way it looks ten times a second. After an upgrade it goes on serving, and a newer editor joins it. On Windows an installer's request that it leave is heeded only while no session is open (header of `manager/src/resident.rs`). How an editor starts it is a platform function (`sessions/src/platform/manager_beside.rs`, `platform/mac/manager.rs`): on macOS it is an application nested in the bundle (`Contents/Helpers/ScribManager.app`) that Launch Services starts, since the Dock counts a program the editor starts itself as part of the editor, and a bare program in the bundle that uses macOS's application services is taken for Scribobulate, which loses a file opened from Finder. On macOS the Manager starts a session with `open -n -g` on the outer bundle, so that each is an application of its own, behind the window in front; the editor, told so by a variable, then ignores GDK's bringing itself forward (`src/platform/mac/behind.rs`). On Windows the same is done with the start-up information (`src/platform/win32/behind.rs`). Its window (Sessions ▸ Manage) is `window.rs` with the dialogs in `window/ask.rs`: a view that holds no state of its own, starts GTK when first wanted, and hands the reader's orders to `resident.rs`. `managing.rs` carries out adding, renaming, deleting and closing, one at a time, having an open session's editor do it where there is one. The window's tests have a crate root of their own (`window_suite.rs`), since GTK needs the main thread. Its log, `session-manager.log` in the everyday session's state folder, is the evidence that it took part, and the sink of the `log` facade in that program (`manager/src/diary.rs`). Updates depend on it, editing does not; no editor's main loop waits for it. It stands beside the editors, not in front of them: a manager that every launch reached first would have to pass on each launch's terminal, folder, environment, exit status and right to come to the front, and pinned icons, the Dock and the installers would see another program. Rejected too: closing every session when it is lost, since a fault in a helper must not take the reader's windows; and editors that start another and tell it what it missed, machinery to build and keep right for a case where something is already seriously wrong. |
| `session/`, `config.rs`, `support/src/atomic_io.rs`, `docio/` | Persistence and document I/O: session read/write, schema (each window's place is a `winplace::Place`), migrations and the single state-directory lookup, and the wait for the session's lock at a start (`session/hold.rs`); the `config.toml` singleton; atomic write-temp-then-rename, whose staging step refuses a Windows device name for every writer (`support/src/devicename.rs`, the rule `docio` reads by); and every read and write of a user document, off the main thread through GLib's pool with one admission gate and one budget, plus the rename primitive and filename rules. |
| `platform/`, `workaround.rs`, `accel.rs`, `popoverrelease.rs`, `grabrelease.rs`, `hiddenmotion.rs`, `iconhold.rs` | The seams whose answer differs per OS, gated once at their declarations: X11's popover screen coordinates and its guard against an empty clipboard reply (`x11reply.rs`); on macOS single instance, the system menu bar, appearance, fullscreen classification, bundle lookups, pointer crossing, the eager pasteboard, and releasing every closed popover's surface (shared code so every suite tests it, switched on only on macOS); on Windows the frame, appearance, an owner-only state directory, process liveness, reduced motion, and which folder stands at a path and which paths GIO's monitor cannot watch (for `window/rewatch.rs`); this process's memory footprint for the memory gates on every OS (plus Linux's huge-page opt-out, `platform/linux/`); the GTK 4.6 XCompose redirect; the release of the input grab a closed menu keeps on GTK before 4.10.3, which stops every window of the process from answering clicks (`grabrelease.rs`, gated on the GTK version at run time, not the OS); dropping the pointer motion GTK delivers to a menu that has already closed, which would make that menu take the next click (`hiddenmotion.rs`, on every platform and GTK version); keeping every icon GTK makes until the main thread lets it go, so that no icon-loader thread finalizes one a window being shown is looking up (`iconhold.rs`, on every platform and GTK version); and the modifier facts code needs without a keymap line — a pointer gesture's primary modifier and dialog-button accelerators (`accel.rs`). They detect and hand off; each repair's *how* is in its own header. |
| `support/` (`logging.rs`, `logrepeat.rs`, `quoted.rs`, `forensics/`) | Diagnostics: the single logging sink with the glib bridge, collapsing runs of identical records before they reach anything; and crash forensics — the persistent log, identity stamp, breadcrumb ring and crash report the application leaves in the state directory. The artefacts and the constraints on the crash path are in `support/src/forensics/`'s header; `forensics::repoint` moves the log and the report path when the state folder changes (TDD 21.16); call-site rules in POLICY § Logging. `quoted.rs` makes text from the network or a file fit for a log line or a message (TDD 21.15). |
| `saferizer/` | Typed seams that promote GTK's prose-only runtime contracts to compile-time ones: popover anchors, self-drawn click activation, the right-click that opens a menu, scroll-position writes, and the document monitor. |
| `a11y.rs` | Accessible naming — the one place a control's accessible name and tooltip are set together. Structural accessibility is [PLAN.accessibility.md](PLAN.accessibility.md). |
| `gtk_suite.rs`, `suite_registry.rs`, `gtktest/`, `gtk_log_harness.rs`, `xtask/`, `build.rs` | Build and test infrastructure: the second crate root that runs GTK test bodies on the main thread, one process per module; the attribute that registers a body with both harnesses; the harnesses' collapsing log writer; the symlink fixture (`support/src/testsymlink.rs`); the lint gates (`cargo xtask lint-references`); and the build script (crate versions, the icon `GResource`, Win32 resources, the third-party notices file). |

## Concurrency model

The editor keeps no thread of its own. Every widget operation and every
`gio::FileMonitor` callback runs on the GTK main thread, driven by the GLib main
loop; there is no shared mutable UI state and no locking anywhere.

It starts two that end with their one job, neither touching GTK: an import converts on
a thread its pool job starts and waits for, because the pool's stacks are too small for a
deeply nested page (`docimport.rs`), and on macOS one clears what earlier updates left
behind, once a window has been built (`updater/src/platform/mac/update.rs`).

The Manager is the exception, being a program of its own that has to serve whatever its
window does: its main thread is the window's and waits, without GTK, until one is wanted;
one thread decides, one listens, one answers each connection while it lasts, one
blocks on the lock of each open session, and one at a time works on a session's files. The
window and the deciding thread only send each other messages, and neither waits for an answer. When
the Manager ends, a window that does not go within two seconds ends with the process.

**Image decoding is the second thing to leave the main thread, and the first that is
not I/O.** An animation frame costs ~9 ms for a 900×670 WebP and grows with pixel
count, so decoding on the main thread would let one large, fast animation miss frames
for the whole window. `richimg` holds no GTK type, so `animation::worker` hands a whole
`richimg::Animation` to GLib's existing I/O pool and gets an owned `richimg::Frame`
back on the main context — the same shape document I/O already uses, plain owned data
crossing and no GTK object. The texture is built and swapped on the main thread. Two
bounds make that safe on a pool of ten shared with document I/O and the crash-recovery
snapshot writer (GTK4Rs/AP-243): one decode per animation is in flight **by construction**
(the decoder is moved into the call and returns with the frame), and at most two
decodes application-wide reach the pool at once.

**The status bar's word count is the third, for the same reason**: counting a
multi-megabyte document costs more than a frame. `window::statusbar` hands the text to
the pool as an owned `String` and gets counts back — one job application-wide, one
waiting — and discards a result whose buffer has changed since it was read.

**A remote image is fetched there too**, one at a time (`imagecache::remote`): the address
goes out as a `String` and the bytes come back, to be decoded on the main thread. The render
does not wait; it leaves a placeholder, and the image takes its place when it arrives
(`renderer::lateimage`). `docio/budget.rs` divides the pool among all of these.

**Single-threaded does not mean synchronous, and the filesystem is where that
shows.** Document I/O — Open, session restore, link navigation, Save, Save As,
Reload, the live-reload monitor's re-read, and crash recovery's twin check — is
dispatched to **GLib's own I/O thread pool** and its result is delivered back on
the thread-default main context. Document I/O starts no thread
of its own: `gio::spawn_blocking` and GIO's `replace_async` both hand work to a pool GLib
already runs, and only plain owned data (`PathBuf`, `String`, `Vec<u8>`) crosses
the boundary, so no GTK object is ever touched off the main thread. `docio/` is the
single door; its blocking halves are private, so there is no second way through.

Two consequences are load-bearing rather than incidental:

- **That pool is shared with the crash-recovery snapshot writer, and it is small**
  (ten threads). Occupying too much of it does not make a snapshot fail; it makes it
  **late**, which for a mechanism that protects unsaved work is the same problem. So
  `docio/pool.rs` admits at most three document operations at a time and the rest wait
  in-process, where waiting is free. The measurements that fix that number, and the
  reasons no downstream lever exists, are GTK4Rs/AP-243.
- **The main loop runs during every one of these operations**, so anything resolved
  before an I/O call and used after it must be resolved *once* and carried, never
  asked twice. "Which tab is active" is the recurring instance: a save that asks
  before the write and again after can check one document's disk state and write
  another's. Document operations therefore take an explicit `Rc<TabState>`, and the
  two orderings that a re-ask cannot fix are guarded by types — a document's writes
  are serialised by `winstate::WriteGate` (a second Save is dropped, not raced,
  because GIO orders neither the renames nor the completions and explicitly
  re-sorts its queue), and a superseded read is discarded by a per-tab generation
  counter (GEP-43). A **second** counter, `winstate::WriteEpoch`, records only the
  saves this application itself completed: the save guard's comparison reads the
  baseline at decision time, so a write of ours landing inside its read would
  otherwise have it judge pre-write bytes against a post-write baseline and accuse
  the user of a conflict they caused themselves (TDD 5.7). It is separate from the
  generation counter above because that one is claimed by the live-reload watcher,
  and a guard that re-issues on it never lands at all on a filesystem GIO polls.

**What deliberately stays synchronous**: the application's own small state files —
`session.toml`, the config and keymap files, and the crash-recovery swap-directory scan. They
are ours, bounded, in the state directory, and their contents *decide* whether any
window is built at all, so there is nothing on screen to keep responsive while they
are read. When the system closes the application, the recovery copies still owed are
written there too, since the process can end before a pool write does (TDD 22.21). The
boundary is **document I/O off the main thread; the application's own state files not**. Session restore on X11 also waits on the main thread, bounded,
while showing each restored window (`winplace`): until the window manager has taken
the window (≤ 500 ms per window, typically a few; not at all once the window manager
that published the EWMH check has died), because the main loop must not run GDK's first
layout before then, and, for a window with saved KDE activities, one ≤ 500 ms D-Bus
query for the running ones. That query is made only where the session bus is reachable
without GIO's unbounded X11 autolaunch, never auto-starts the activity manager, and once
the manager has failed to answer is not repeated for the rest of the process.

Rendering is deferred rather than dispatched. Preview rendering is CPU-heavy and
main-thread-bound, so on a multi-file open **or** a session restore only the visible
document renders eagerly; every other tab is built **deferred**, warmed
one-per-tick by a shared pre-render pump or built on first activation, whichever
comes first (`window/restore.rs`, `window/tabs/`). A deferred tab's persisted view
state is replayed through the view GActions only at its activation boundary
(GTK4Rs/AP-147).
