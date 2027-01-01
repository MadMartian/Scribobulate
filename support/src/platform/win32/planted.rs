//! What a process that runs as administrator must not take from its environment.
//!
//! Any program of the user's may set a variable for the programs started after it
//! (`HKCU\Environment`), and Windows gives those to one started as administrator too. By
//! some of them the libraries this application is made of find a program library to load,
//! a command to run, or a file that decides over either, so with one an ordinary program
//! would have its own code run with an administrator's rights (MEASURED for
//! `GIO_EXTRA_MODULES`, `GIO_MODULE_DIR`, `GTK_PATH` and `GTK_EXE_PREFIX`).
//!
//! Taking them out of the running process comes too late: GLib reads one while it is being
//! loaded, and the C runtime has copied them all by then. So the program is started again
//! without them, and the process that has them ends.
//!
//! `PATH` stays. Nothing here is loaded by a bare name that Windows does not have itself.
//! `XDG_CONFIG_HOME` and `XDG_DATA_HOME` stay too: what is read there is data, and the
//! folders used without them are the user's own just as well.

use std::ffi::{OsStr, OsString};
use std::io;
use std::process::Command;

/// The variables by which the libraries this application is made of find code, a command, or
/// a file that decides over either, read from their sources: GLib 2.90.1, GTK 4.24.1,
/// gdk-pixbuf 2.44.8, Pango 1.58.2, fontconfig 2.18.3, libxml2 2.15.4 and win-iconv. The
/// others they read choose among what is there already, or how much is said about it.
/// A library that is new or a newer version is to be read for more.
const NAMES: [&str; 23] = [
    // A program library, or the folders of some.
    "GDK_PIXBUF_MODULEDIR",
    "GDK_PIXBUF_MODULE_FILE",
    "GIO_EXTRA_MODULES",
    "GIO_MODULE_DIR",
    "GTK_EXE_PREFIX",
    "GTK_PATH",
    "PANGO_LIBDIR",
    "WINICONV_LIBICONV_DLL",
    // Where Windows itself looks for a library's debugging information, which it may
    // fetch, when the program fails.
    "_NT_ALT_SYMBOL_PATH",
    "_NT_SYMBOL_PATH",
    // A command, for when the program fails; and what counts as that.
    "G_DEBUGGER",
    "G_VEH_CATCH",
    // Files in place of the application's own, or of the libraries'.
    "FONTCONFIG_FILE",
    "FONTCONFIG_PATH",
    "FONTCONFIG_SYSROOT",
    "GSETTINGS_SCHEMA_DIR",
    "GTK_DATA_PREFIX",
    "G_RESOURCE_OVERLAYS",
    "PANGO_SYSCONFDIR",
    "SGML_CATALOG_FILES",
    "XDG_CONFIG_DIRS",
    "XDG_DATA_DIRS",
    "XML_CATALOG_FILES",
];

/// Whether by the variable `name`, which Windows tells from no other by case, a library
/// finds what it loads.
pub(super) fn is_a_librarys(name: &OsStr) -> bool {
    let name = name.to_string_lossy().to_uppercase();
    NAMES.contains(&name.as_str())
}

/// Start this program again without them, when it runs as administrator and has any: the
/// caller is then to end at once. `None` when there is nothing to do.
///
/// Before anything else is done, for the reasons above. Where it cannot be started again
/// the caller is to end all the same.
pub fn start_again_without_them() -> Option<io::Result<()>> {
    let ours: Vec<OsString> = std::env::vars_os().map(|(name, _)| name).collect();
    let planted = among(&ours, super::privacy::outranks_the_user())?;
    Some(again(planted).and_then(|mut again| again.spawn().map(drop)))
}

/// Those of `ours` that an `elevated` process must not have, if there is one.
fn among(ours: &[OsString], elevated: bool) -> Option<Vec<&OsString>> {
    let found: Vec<_> = ours.iter().filter(|name| is_a_librarys(name)).collect();
    (elevated && !found.is_empty()).then_some(found)
}

fn again(planted: Vec<&OsString>) -> io::Result<Command> {
    let mut again = Command::new(std::env::current_exe()?);
    again.args(std::env::args_os().skip(1));
    without(&mut again, planted);
    Ok(again)
}

fn without<'a>(program: &mut Command, planted: impl IntoIterator<Item = &'a OsString>) {
    for name in planted {
        program.env_remove(name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(all: &[&str]) -> Vec<OsString> {
        all.iter().map(Into::into).collect()
    }

    /// Mutations: an ordinary process started again too, which would take from its user
    /// what they set; a name told apart by its case.
    #[test]
    fn only_an_elevated_process_goes_without_what_the_libraries_ask_for() {
        let ours = names(&[
            "GIO_EXTRA_MODULES",
            "Gtk_Path",
            "Path",
            "G_DEBUGGER",
            "GDK_PIXBUF_MODULE_FILE",
            "WINICONV_LIBICONV_DLL",
            "_NT_SYMBOL_PATH",
            // The application's own choice, and Cargo's for the tests.
            "GSK_RENDERER",
            "XDG_STATE_HOME",
            "xdg_data_dirs",
            "RUST_LOG",
        ]);
        let found = among(&ours, true).unwrap();
        assert_eq!(
            found,
            [&ours[0], &ours[1], &ours[3], &ours[4], &ours[5], &ours[6], &ours[9]]
        );
        assert_eq!(among(&ours, false), None);
        assert_eq!(among(&names(&["PATH", "XDG_STATE_HOME"]), true), None);
    }

    /// What is started again has none of them, so it does not start another. This test
    /// program starts itself. Mutation: a variable left in.
    #[test]
    fn started_again_it_has_none_of_them() {
        const TOLD: &str = "SCRIB_TEST_PLANTED";
        if let Some(told) = std::env::var_os(TOLD) {
            let ours: Vec<OsString> = std::env::vars_os().map(|(name, _)| name).collect();
            let left = among(&ours, true).map(|found| found.len());
            std::fs::write(told, format!("{left:?}")).unwrap();
            return;
        }
        let folder = tempfile::tempdir().unwrap();
        let told = folder.path().join("told");
        let planted = names(&["Gtk_Path", "G_DEBUGGER"]);
        // Whatever this process has goes too, as in the caller.
        let ours: Vec<OsString> = std::env::vars_os().map(|(name, _)| name).collect();
        let found = ours.iter().chain(&planted).filter(|n| is_a_librarys(n));
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "platform::win32::planted::tests::started_again_it_has_none_of_them",
            ])
            .env("GTK_PATH", "C:\\nowhere")
            .env("g_debugger", "nothing")
            .env(TOLD, &told);
        without(&mut command, found);
        assert!(command.output().unwrap().status.success());
        assert_eq!(std::fs::read_to_string(&told).unwrap(), "None");
    }
}
