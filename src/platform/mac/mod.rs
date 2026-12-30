//! macOS-specific seams. Everything here exists because the Quartz backend does
//! not supply something the Linux build gets from the desktop for free — never to
//! give macOS its own *behaviour*.

pub(crate) mod appearance;
pub(crate) mod automount;
pub(crate) mod bundle;
pub(crate) mod filepanel;
/// Which process is frontmost. Test-only: no product path asks.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) mod frontmost;
pub(crate) mod fullscreen;
pub(crate) mod fullscreenmenu;
pub(crate) mod fullscreenreveal;
pub(crate) mod giveway;
pub(crate) mod handoff;
pub(crate) mod language;
pub(crate) mod launchevents;
pub(crate) mod menubar;
pub(crate) mod nativekeys;
pub(crate) mod openwake;
pub(crate) mod pasteboard;
pub(crate) mod pointercrossing;
pub(crate) mod process;
pub(crate) mod sheetkey;
pub(crate) mod stacking;
pub(crate) mod systemclose;
pub(crate) mod tabbing;
pub(crate) mod update;
