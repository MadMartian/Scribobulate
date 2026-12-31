//! One update with every part real but the platform: two built editors, the built Manager
//! and an installer that runs (TDD 32.33, 32.34, 33.21). Each half is tested against a
//! stand-in for the other in its own crate; here is what the two say to each other, and that
//! an editor's process ends for the update as it says it does.
//!
//! The reader's click is this test's: it joins as a further editor of the everyday session.
//! No document is unsaved, as nobody is there to answer.
//!
//! Linux, whose debug builds have a platform to drive
//! (`updater/src/platform/update/driven.rs`). Needs what `editor_starts_manager.rs` needs,
//! and is `harness = false` as that is.

#[cfg(not(target_os = "linux"))]
fn main() {
    support::testsymlink::skipped("TDD 33.21", "only Linux has an installer to drive");
}

#[cfg(target_os = "linux")]
fn main() {
    use sessions::messages::{Address, FromManager, Notice, Say, Tell, Version, Who};
    use std::cell::RefCell;
    use std::io::{Read, Write};
    use std::os::unix::fs::DirBuilderExt;
    use std::path::Path;
    use std::process::{Child, Command, Stdio};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    const NEW: Version = Version {
        major: 98,
        minor: 0,
        patch: 0,
    };

    /// Ends the editor however the test ends.
    struct Editor(Child);
    impl Drop for Editor {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// Ends every Manager and every editor one started, however the test ends: they are
    /// nobody's children. Known by this test's own folder in their environment.
    struct Strays(std::path::PathBuf);
    impl Drop for Strays {
        fn drop(&mut self) {
            let ours = format!("XDG_STATE_HOME={}", self.0.display()).into_bytes();
            let mine = std::process::id().to_string();
            for process in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
                let pid = process.file_name().to_string_lossy().into_owned();
                let Ok(environment) = std::fs::read(process.path().join("environ")) else {
                    continue;
                };
                if pid != mine && environment.split(|b| *b == 0).any(|one| one == ours) {
                    let _ = Command::new("kill").args(["-KILL", &pid]).status();
                }
            }
        }
    }

    let editor = Path::new(env!("CARGO_BIN_EXE_scribobulate"));
    let manager = editor.with_file_name(sessions::manager::PROGRAM);
    assert!(manager.is_file(), "build it: cargo build -p manager");

    let home = tempfile::tempdir().unwrap();
    let state_home = home.path().join("state");
    let strays = Strays(state_home.clone());
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(home.path().join("run"))
        .unwrap();
    let app_state = state_home.join("scribobulate");
    let log = app_state.join("session-manager.log");
    let said = |what: &str| {
        let log = std::fs::read_to_string(&log).unwrap_or_default();
        log.matches(what).count()
    };

    let installed = home.path().join("installed");
    let installer = format!(
        "while kill -0 \"$1\" 2>/dev/null; do sleep 0.02; done\n\
         cp '{}' '{}'\n",
        app_state.join("restart.toml").display(),
        installed.display()
    );
    let signer = updater::testing::Signer::new();
    let manifest = signer.manifest_with("98.0.0", installer.as_bytes());
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/m", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut request = [0; 2048];
            let read = stream.read(&mut request).unwrap_or(0);
            let line = String::from_utf8_lossy(&request[..read]).into_owned();
            let is_installer = line.lines().next().is_some_and(|l| l.contains("setup"));
            let body = if is_installer {
                installer.as_bytes()
            } else {
                &manifest
            };
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(body);
        }
    });
    let start = |args: &[&str]| {
        Editor(
            Command::new(editor)
                .args(args)
                .env("XDG_STATE_HOME", &state_home)
                .env("XDG_CONFIG_HOME", home.path().join("config"))
                .env("XDG_RUNTIME_DIR", home.path().join("run"))
                .env("SCRIB_UPDATE_TEST_ADDRESS", &address)
                .env("SCRIB_UPDATE_TEST_KEY", signer.public_key())
                .env("SCRIB_UPDATE_TEST_INSTALLER", "1")
                .stdin(Stdio::null())
                .spawn()
                .unwrap(),
        )
    };

    let context = glib::MainContext::new();
    context
        .with_thread_default(|| {
            let wait = |what: &str, held: &mut dyn FnMut() -> bool| {
                let deadline = Instant::now() + Duration::from_secs(60);
                loop {
                    while context.iteration(false) {}
                    if held() {
                        return;
                    }
                    assert!(
                        Instant::now() < deadline,
                        "never {what}; the log:\n{}",
                        std::fs::read_to_string(&log).unwrap_or_default()
                    );
                    std::thread::sleep(Duration::from_millis(20));
                }
            };
            let mut everyday = start(&[]);
            wait("everyday", &mut || said("session (everyday): open") == 1);
            let mut work = start(&["--instance", "work"]);
            wait("work", &mut || said("session work: open") == 1);

            let heard: Arc<Mutex<Vec<Tell>>> = Arc::default();
            let hear = Arc::clone(&heard);
            let link = RefCell::new(Some(
                Address::of(&app_state)
                    .unwrap()
                    .join(Who::Everyday, move |from| {
                        if let FromManager::Told(tell) = from {
                            hear.lock().unwrap().push(tell);
                        }
                    })
                    .unwrap(),
            ));
            let say = |say: Say| link.borrow().as_ref().unwrap().say(&say).unwrap();
            let told = |tell: &Tell| heard.lock().unwrap().contains(tell);
            say(Say::Check);
            wait("the offer", &mut || {
                let is_offer = |tell: &Tell| {
                    matches!(tell, Tell::Notice(Notice::Updatable { version: NEW, .. }))
                };
                heard.lock().unwrap().iter().any(is_offer)
            });
            say(Say::Update(NEW));
            wait("the question", &mut || told(&Tell::AskUnsaved));
            say(Say::Asking);
            // Both have had the time to answer, and one session has not.
            std::thread::sleep(Duration::from_secs(1));
            for editor in [&mut everyday, &mut work] {
                assert!(editor.0.try_wait().unwrap().is_none(), "closed unagreed");
            }
            say(Say::Ready);
            wait("the word to close", &mut || told(&Tell::Close));
            link.take();
            for (name, editor) in [("everyday", &mut everyday), ("work", &mut work)] {
                let mut ended = None;
                wait(name, &mut || {
                    ended = editor.0.try_wait().unwrap();
                    ended.is_some()
                });
                assert!(ended.unwrap().success(), "{name}");
            }
            wait("the installer", &mut || installed.exists());
            assert_eq!(said("called off"), 0);

            // As the installer starts it.
            let _everyday = start(&[]);
            wait("work to be back", &mut || said("session work: open") == 2);
            assert_eq!(said("session (everyday): open"), 2);
            assert!(!app_state.join("restart.toml").exists());
        })
        .expect("the context is this test's");
    drop(strays);
    println!("test an_update_closes_two_real_sessions_and_both_come_back ... ok");
}
