use super::*;
use std::process::Command;

fn icacls(folder: &Path, change: &[&str]) {
    let done = Command::new("icacls")
        .arg(folder)
        .args(change)
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
}

/// A folder private to this user, in which others get what a test gives them and no more.
fn parent() -> tempfile::TempDir {
    let parent = tempfile::tempdir().unwrap();
    make_private(parent.path(), false).unwrap();
    parent
}

/// Let everybody signed in to this computer change `folder` and what is in it.
fn open_to_all(folder: &Path) {
    icacls(folder, &["/grant", "*S-1-5-11:(OI)(CI)M"]);
}

fn permissions(of: &Path) -> String {
    directory_dacl_sddl(of).unwrap()
}

fn is_refused(outcome: io::Result<()>) -> bool {
    outcome.is_err_and(|e| e.kind() == io::ErrorKind::PermissionDenied)
}

/// A process that runs as administrator changes nothing of a folder that is too open: it
/// may be one that only administrators could change until then. Mutation: it is tightened.
#[test]
fn an_elevated_process_leaves_an_open_folder_as_it_is() {
    let parent = parent();
    let folder = parent.path().join("state");
    std::fs::create_dir(&folder).unwrap();
    open_to_all(&folder);
    let before = permissions(&folder);
    assert!(before.contains(";AU)"), "the setup is in force: {before}");
    assert!(is_refused(create_private_directory_as(&folder, true)));
    assert_eq!(permissions(&folder), before);
}

/// Reading is enough to be refused: the reader's unsaved text goes in there. Mutation:
/// only those who may write are strangers.
#[test]
fn a_folder_somebody_else_may_only_read_is_not_private() {
    let parent = parent();
    let folder = parent.path().join("state");
    std::fs::create_dir(&folder).unwrap();
    create_private_directory_as(&folder, true).expect("private as it is");
    icacls(&folder, &["/grant", "*S-1-5-32-545:(RX)"]);
    assert!(is_refused(create_private_directory_as(&folder, true)));
}

/// Mutation: every existing folder refused to an elevated process, which would then never
/// find the state of the time before.
#[test]
fn an_elevated_process_uses_a_folder_that_is_private_already() {
    let parent = parent();
    let folder = parent.path().join("state");
    create_private_directory_as(&folder, true).expect("a new one");
    let before = permissions(&folder);
    create_private_directory_as(&folder, true).expect("the same again");
    assert_eq!(permissions(&folder), before);
}

/// The entries that were there are closed with the folder. Mutation: the folder alone.
#[test]
fn an_ordinary_process_closes_an_open_folder_and_what_is_in_it() {
    let parent = parent();
    let folder = parent.path().join("state");
    std::fs::create_dir(&folder).unwrap();
    open_to_all(&folder);
    let file = folder.join("session.toml");
    std::fs::write(&file, "").unwrap();
    assert!(permissions(&file).contains(";AU)"));
    create_private_directory_as(&folder, false).unwrap();
    assert_eq!(inherits_only_from(&file, &folder), Ok(()));
    assert!(!permissions(&folder).contains(";AU)"));
}

fn junction(link: &Path, target: &Path) {
    let made = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .args([link, target])
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
}

/// Mutation: the folder opened without `FILE_FLAG_OPEN_REPARSE_POINT`.
#[test]
fn an_elevated_process_does_not_go_through_a_junction() {
    let parent = parent();
    let (target, link) = (parent.path().join("target"), parent.path().join("state"));
    // Private, so that nothing but the link stands in the way of its being used.
    create_private_directory_as(&target, true).unwrap();
    junction(&link, &target);
    let before = permissions(&target);
    assert!(is_refused(create_private_directory_as(&link, true)));
    assert_eq!(permissions(&target), before);
    // Removed as the link it is, before the folder around it.
    std::fs::remove_dir(&link).unwrap();
}

/// A user who keeps their state elsewhere by a link has it private there. Mutation: the
/// link itself closed, which the way to its target does not ask.
#[test]
fn an_ordinary_process_closes_the_folder_a_junction_leads_to() {
    let parent = parent();
    let (target, link) = (parent.path().join("target"), parent.path().join("state"));
    std::fs::create_dir(&target).unwrap();
    open_to_all(&target);
    junction(&link, &target);
    create_private_directory_as(&link, false).unwrap();
    assert!(!permissions(&target).contains(";AU)"));
    std::fs::remove_dir(&link).unwrap();
}

/// The system's own folder is no place for a user's text, and is not the user's to close.
#[test]
fn a_folder_of_the_systems_is_refused() {
    let windows = std::env::var_os("SystemRoot").unwrap();
    assert!(is_refused(create_private_directory_as(
        Path::new(&windows),
        true
    )));
}

/// Whoever owns a folder may open it to anybody, whatever its permissions say now.
/// Mutation: only the permissions judged.
#[test]
fn a_folder_somebody_else_owns_is_not_private() {
    let parent = parent();
    let folder = parent.path().join("state");
    std::fs::create_dir(&folder).unwrap();
    let user = current_user_sid().unwrap();
    icacls(&folder, &["/setowner", &format!("*{user}")]);
    icacls(
        &folder,
        &[
            "/inheritance:r",
            "/grant",
            "*S-1-5-18:F",
            "/grant",
            "*S-1-5-32-544:F",
            // An owner may do little else than read this, unless told.
            "/grant",
            "*S-1-3-4:RX",
        ],
    );
    let opened = OpenOptions::new()
        .access_mode(READ_CONTROL)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(&folder)
        .unwrap();
    assert_eq!(let_in(&opened, &user).unwrap(), None);
    // To another user this one is a stranger, and has no more than the ownership.
    assert_eq!(let_in(&opened, "S-1-5-21-1-1-1-1001").unwrap(), Some(user));
}

/// No list at all is no protection at all. Mutation: it is taken for an empty one.
#[test]
fn a_folder_without_a_list_of_permissions_is_everybodys() {
    // SAFETY: null is one of the two that the function takes.
    assert!(unsafe { stranger_in(std::ptr::null_mut(), |_| true) }.is_some());
}

/// Who may use the folders around it could put another in its place. Mutation: a folder this
/// process has made is not judged.
#[test]
fn an_elevated_process_does_not_use_a_folder_it_made_among_others() {
    let parent = parent();
    icacls(parent.path(), &["/grant", "*S-1-5-32-545:(OI)(CI)RX"]);
    let folder = parent.path().join("state");
    assert!(is_refused(create_private_directory_as(&folder, true)));
    create_private_directory_as(&parent.path().join("own"), false).expect("the control");
}

/// Mutations: a folder that is not there counted as refused, or found usable for good; a
/// refused one forgotten; one judged twice.
#[test]
fn a_folder_is_judged_once_and_the_refusal_is_known() {
    let parent = parent();
    let folder = parent.path().join("state");
    assert!(is_usable_as(&folder, true), "it may be made");
    std::fs::create_dir(&folder).unwrap();
    open_to_all(&folder);
    assert!(is_usable_as(&folder, false));
    assert!(!is_usable_as(&folder, true));
    let (_, why) = refused_folder().expect("it is known");
    assert!(why.contains("may use it"), "{why}");
    icacls(&folder, &["/reset"]);
    assert!(!is_usable_as(&folder, true), "judged again");
}

/// Mutation: a folder counted as usable because the judging failed.
#[test]
fn what_cannot_be_judged_is_refused() {
    let parent = parent();
    let file = parent.path().join("a file");
    std::fs::write(&file, b"").unwrap();
    assert!(!is_usable_as(&file, true));
    assert!(!is_usable_as(&file, true), "nor the second time");
}

/// Mutation: a folder its maker owns, who could open it again.
#[test]
fn a_folder_of_the_administrators_is_theirs_alone() {
    /// The token of an administrator who has not asked for the rights.
    const LIMITED: u32 = 3;
    const ERROR_INVALID_OWNER: i32 = 1307;
    let parent = parent();
    let folder = parent.path().join("theirs");
    let ours = parent.path().join("ours");
    let made = create_administrators_directory_at(&folder, "O:BA");
    if elevation_type() == LIMITED {
        // Only an administrator can give a folder to the administrators.
        let refusal = made.expect_err("made by one who is none");
        assert_eq!(refusal.raw_os_error(), Some(ERROR_INVALID_OWNER));
        assert!(!folder.exists());
    }
    create_administrators_directory_at(&ours, "").unwrap();
    let sddl = directory_dacl_sddl(&ours).expect("its owner may read that");
    assert!(sddl.starts_with("D:P"), "{sddl}");
    assert_eq!(sddl.matches("(A;").count(), 2, "{sddl}");
    for who in [";;;SY)", ";;;BA)"] {
        assert!(sddl.contains(who), "{sddl}");
    }
    icacls(&ours, &["/reset"]);
}

/// What anybody else can change, or made, is not among the folders kept for somebody.
/// Mutation: a link, or an open folder, counts as kept.
#[test]
fn only_what_is_kept_from_others_is_found() {
    let place = parent();
    let at = |name: &str| place.path().join(name);
    for name in ["ours-kept", "ours-open", "other"] {
        std::fs::create_dir(at(name)).unwrap();
    }
    open_to_all(&at("ours-open"));
    std::fs::write(at("ours-file"), b"").unwrap();
    junction(&at("ours-link"), &at("other"));
    let found = |owner: &str| kept_for(place.path(), owner, |name| name.starts_with("ours-"));
    let user = current_user_sid().unwrap();
    assert_eq!(found(&user).unwrap(), [at("ours-kept")]);
    assert!(
        found(ADMINISTRATORS).unwrap().is_empty(),
        "they let the user in"
    );
}
