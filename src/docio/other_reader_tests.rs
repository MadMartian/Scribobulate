//! The unit tests of the readers beside the document text readers: raw bytes, HTML import and
//! file stamps.

use super::*;

fn drive<F: std::future::Future>(fut: F) -> F::Output {
    gtk::glib::MainContext::new().block_on(fut)
}

/// The raw-bytes reader is filtered like the text readers, so the digest it feeds is
/// comparable with the in-memory baseline, and it refuses what they refuse.
#[test]
fn the_bytes_reader_repairs_and_refuses_like_the_text_readers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.md");
    std::fs::write(&path, b"\xEF\xBB\xBFone\rtwo\r\n").unwrap();
    let bytes = drive(read_document_bytes(path.clone())).expect("read");
    assert_eq!(bytes, b"one\ntwo\r\n");

    std::fs::write(&path, b"a\0b").unwrap();
    assert!(drive(read_document_bytes(path)).is_err(), "a NUL");
    assert!(
        drive(read_document_bytes(dir.path().to_path_buf())).is_err(),
        "not a regular file"
    );
    assert_eq!(
        drive(read_document_bytes(dir.path().join("absent.md")))
            .expect_err("nothing there")
            .kind(),
        std::io::ErrorKind::NotFound
    );
}

#[test]
fn an_html_file_is_imported_as_markdown() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("page.html");
    std::fs::write(&path, "<h1>Title</h1><p>Body</p>").unwrap();
    let markdown = drive(import_html(path)).expect("read").expect("converted");
    assert!(markdown.starts_with("# Title"), "{markdown:?}");
    assert!(markdown.contains("Body"));
    assert!(drive(import_html(dir.path().to_path_buf())).is_err());
}

/// What `window::rewatch` compares: a changed file has a changed stamp, and a folder
/// keeps its identity while it stays the same folder. Where the host's monitor
/// follows the path there is no identity to ask for.
#[test]
fn a_stamp_moves_with_the_file_and_a_folder_answers_for_itself() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.md");
    std::fs::write(&path, "a").unwrap();
    let before = drive(file_stamp(path.clone())).expect("stamped");
    std::fs::write(&path, "longer").unwrap();
    assert!(drive(file_stamp(path)).expect("stamped") != before);

    let folder = || drive(folder_identity(dir.path().to_path_buf()));
    if crate::platform::doc_monitor_is_bound_to_its_folder() {
        assert!(folder().expect("identified") == folder().expect("identified"));
    } else {
        assert_eq!(
            folder().expect_err("not asked here").kind(),
            std::io::ErrorKind::Unsupported
        );
    }
}
