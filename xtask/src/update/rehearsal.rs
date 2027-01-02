//! Rehearsing an update with real installers and nothing published (`tests/MANUAL-TEST.md`
//! §32): a throwaway key (`rehearsal-key`), the version a rehearsal build is given
//! (`rehearsal-version`), and the server its copies ask (`rehearse`).
//!
//! The key comes first, because its public half is built into the installers that are then
//! signed for with it. It is written outside the repository or not at all.

use super::{hex, manifest, read_key, rehearsed, signed_with, Installer, Version};
use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub(crate) const KEY_USAGE: &str = "cargo xtask rehearsal-key <new file outside the repository>";
pub(crate) const VERSION_USAGE: &str = "cargo xtask rehearsal-version <version>";
pub(crate) const SERVE_USAGE: &str =
    "cargo xtask rehearse <version> <directory of its installers> <key file> [kilobytes a second]";

/// The variable that makes a build a rehearsal, holding the public key (`build.rs`).
const KEY_VARIABLE: &str = "SCRIB_REHEARSAL_KEY";
/// How often a slowed download is sent a piece.
const PIECES_A_SECOND: u64 = 10;

/// `rehearsal-key`: write a new private key and give its public half.
pub(crate) fn make_key(args: &[String]) -> Result<String, String> {
    let [file] = args else {
        return Err(format!("usage: {KEY_USAGE}"));
    };
    let file = Path::new(file);
    refuse_inside(&repository()?, file)?;
    let key = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
        .map_err(|_| "the system gives no random numbers".to_owned())?;
    let public = Ed25519KeyPair::from_pkcs8(key.as_ref())
        .map_err(|_| "the new key does not read back".to_owned())?;
    let mut options = std::fs::File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(file)
        .and_then(|mut out| out.write_all(key.as_ref()))
        .map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(hex(public.public_key().as_ref()))
}

pub(super) fn repository() -> Result<PathBuf, String> {
    let xtask = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = xtask.parent().ok_or("xtask has no parent directory")?;
    root.canonicalize()
        .map_err(|e| format!("{}: {e}", root.display()))
}

fn refuse_inside(repository: &Path, file: &Path) -> Result<(), String> {
    let folder = match file.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder,
        _ => Path::new("."),
    };
    let folder = folder
        .canonicalize()
        .map_err(|e| format!("{}: {e}", folder.display()))?;
    if folder.starts_with(repository) {
        return Err("a key is never written into the repository".to_owned());
    }
    Ok(())
}

/// `rehearsal-version`: give this checkout the version its rehearsal installers are to
/// have, where every packaging script reads it. For the workflow's own checkout: it
/// refuses without the variable that makes the build a rehearsal.
pub(crate) fn set_version(args: &[String]) -> Result<String, String> {
    let [version] = args else {
        return Err(format!("usage: {VERSION_USAGE}"));
    };
    if std::env::var(KEY_VARIABLE).map_or(true, |key| key.is_empty()) {
        return Err(format!(
            "{KEY_VARIABLE} is not set, so this is no rehearsal"
        ));
    }
    let version: Version = version.parse()?;
    let root = repository()?;
    for (file, before) in [
        (
            "Cargo.toml",
            "[package]\nname = \"scribobulate\"\nversion = \"",
        ),
        (
            "Cargo.lock",
            "[[package]]\nname = \"scribobulate\"\nversion = \"",
        ),
    ] {
        let path = root.join(file);
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{file}: {e}"))?;
        let text = with_version(&text.replace("\r\n", "\n"), before, version)
            .ok_or_else(|| format!("{file}: found no version of the application"))?;
        std::fs::write(&path, text).map_err(|e| format!("{file}: {e}"))?;
    }
    Ok(version.to_string())
}

/// `text` with `version` in place of what follows `before` up to the closing quote.
fn with_version(text: &str, before: &str, version: Version) -> Option<String> {
    let (start, rest) = text.split_once(before)?;
    let (_, rest) = rest.split_once('"')?;
    Some(format!("{start}{before}{version}\"{rest}"))
}

/// What is served: the content of each address.
type Files = BTreeMap<String, Vec<u8>>;

/// `rehearse`: sign for the installers of `version` found in a directory, and serve them
/// and the manifest, to this machine alone, until stopped.
pub(crate) fn serve(args: &[String]) -> Result<(), String> {
    let (version, folder, key, rate) = match args {
        [version, folder, key] => (version, folder, key, None),
        [version, folder, key, rate] => {
            let rate: u64 = rate.parse().map_err(|_| format!("{rate}: not a number"))?;
            (version, folder, key, Some(rate.max(1)))
        }
        _ => return Err(format!("usage: {SERVE_USAGE}")),
    };
    let files = files(
        version.parse()?,
        Path::new(folder),
        &read_key(Path::new(key))?,
    )?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, rehearsed::PORT))
        .map_err(|e| format!("port {}: {e}", rehearsed::PORT))?;
    for (address, content) in &files {
        println!("rehearse: serving {address} ({} bytes)", content.len());
    }
    println!("rehearse: waiting for a rehearsal copy; Ctrl+C ends this");
    let files = Arc::new(files);
    for stream in listener.incoming().flatten() {
        let files = Arc::clone(&files);
        std::thread::spawn(move || match answer(stream, &files, rate) {
            Ok(line) => println!("rehearse: {line}"),
            Err(e) => println!("rehearse: a connection ended early: {e}"),
        });
    }
    Ok(())
}

/// The installers of `version` in `folder`, whichever there are, and their manifest.
fn files(version: Version, folder: &Path, signer: &Ed25519KeyPair) -> Result<Files, String> {
    let mut files = Files::new();
    let mut installers = Vec::new();
    for kind in super::kinds::EVERY {
        let name = kind.name(version);
        match std::fs::read(folder.join(&name)) {
            Ok(content) => {
                installers.push(Installer::describing(&name, &content));
                files.insert(format!("/{name}"), content);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{name}: {e}")),
        }
    }
    if installers.is_empty() {
        let folder = folder.display();
        return Err(format!("{folder} holds no installer of version {version}"));
    }
    let public = hex(signer.public_key().as_ref());
    let manifest = signed_with(version, installers, signer, &[&public])?;
    files.insert(format!("/{}", manifest::FILE_NAME), manifest);
    Ok(files)
}

/// Answer one request, at `rate` kilobytes a second if given. What was asked and answered.
fn answer(stream: TcpStream, files: &Files, rate: Option<u64>) -> std::io::Result<String> {
    let mut reader = BufReader::new(stream.try_clone()?.take(MAX_REQUEST_BYTES));
    let mut request = String::new();
    reader.read_line(&mut request)?;
    // The rest of it is read, so that closing the connection does not reset it.
    let mut line = String::new();
    while reader.read_line(&mut line)? > 2 {
        line.clear();
    }
    let asked = request.split(' ').nth(1).unwrap_or_default();
    let (status, content) = match files.get(asked) {
        Some(content) => ("200 OK", content.as_slice()),
        None => ("404 Not Found", &[][..]),
    };
    let mut stream = stream;
    let length = content.len();
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
    )?;
    match rate {
        None => stream.write_all(content)?,
        Some(rate) => {
            let piece = usize::try_from(rate * 1000 / PIECES_A_SECOND).unwrap_or(usize::MAX);
            for piece in content.chunks(piece) {
                stream.write_all(piece)?;
                std::thread::sleep(Duration::from_millis(1000 / PIECES_A_SECOND));
            }
        }
    }
    // Said outright, not left to closing: on Windows a process started meanwhile inherits the
    // connection, which then ends with that process, and as a reset.
    stream.shutdown(Shutdown::Write)?;
    Ok(format!("{asked:?}: {status}"))
}

/// The most of a request that is read.
const MAX_REQUEST_BYTES: u64 = 16 * 1024;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_made_outside_the_repository_and_never_over_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("key").to_string_lossy().into_owned();
        let public = make_key(std::slice::from_ref(&file)).unwrap();
        let read = read_key(Path::new(&file)).unwrap();
        assert_eq!(hex(read.public_key().as_ref()), public);
        assert!(make_key(&[file]).is_err(), "written over");

        let inside = repository().unwrap().join("xtask").join("throwaway.key");
        let refused = make_key(&[inside.to_string_lossy().into_owned()]);
        assert!(refused.unwrap_err().contains("never written"));
        assert!(!inside.exists());
    }

    #[test]
    fn only_the_applications_own_version_is_changed() {
        let before = "[package]\nname = \"scribobulate\"\nversion = \"";
        let text = format!("[other]\nversion = \"1.4.0\"\n{before}1.4.0\"\nedition = \"2021\"\n");
        let changed = with_version(&text, before, "9.0.1".parse().unwrap()).unwrap();
        assert_eq!(
            changed,
            format!("[other]\nversion = \"1.4.0\"\n{before}9.0.1\"\nedition = \"2021\"\n")
        );
        // The two files as they are now.
        let root = repository().unwrap();
        for (file, table) in [("Cargo.toml", "[package]"), ("Cargo.lock", "[[package]]")] {
            let text = std::fs::read_to_string(root.join(file)).unwrap();
            let text = text.replace("\r\n", "\n");
            let before = format!("{table}\nname = \"scribobulate\"\nversion = \"");
            // One that no rehearsal has: this test runs in their builds too.
            let changed = with_version(&text, &before, "98.7.6".parse().unwrap());
            assert!(changed.is_some_and(|new| new != text), "{file}");
        }
    }

    /// The installers of that version alone, and what the application reads of them.
    #[test]
    fn what_is_served_is_signed_for() {
        let dir = tempfile::tempdir().unwrap();
        let signer = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let signer = Ed25519KeyPair::from_pkcs8(signer.as_ref()).unwrap();
        let version: Version = "9.0.1".parse().unwrap();
        assert!(
            files(version, dir.path(), &signer).is_err(),
            "nothing there"
        );
        let name = super::super::kinds::EVERY[0].name(version);
        std::fs::write(dir.path().join(&name), b"setup").unwrap();
        std::fs::write(dir.path().join("notes.txt"), b"not served").unwrap();
        let files = files(version, dir.path(), &signer).unwrap();
        assert_eq!(files.len(), 2);

        let public = hex(signer.public_key().as_ref());
        let signed = &files[&format!("/{}", manifest::FILE_NAME)];
        let read = manifest::open(signed, &[&public]).unwrap();
        assert_eq!(read.version, "9.0.1");
        assert_eq!(read.installers, [Installer::describing(&name, b"setup")]);
    }

    #[test]
    fn a_request_is_answered_and_anything_else_is_not_found() {
        let files = Files::from([("/a".to_owned(), b"content".to_vec())]);
        let ask = |request: &str, rate| {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            write!(client, "GET {request} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
            answer(listener.accept().unwrap().0, &files, rate).unwrap();
            let mut answer = String::new();
            client.read_to_string(&mut answer).unwrap();
            answer
        };
        for rate in [None, Some(1)] {
            let answer = ask("/a", rate);
            assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
            assert!(answer.ends_with("\r\n\r\ncontent"), "{answer}");
        }
        assert!(ask("/../Cargo.toml", None).starts_with("HTTP/1.1 404"));
    }
}
