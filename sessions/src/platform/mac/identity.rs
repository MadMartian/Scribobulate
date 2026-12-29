//! A running copy's identity on macOS: the lock and socket named after its session.
//!
//! A move takes the new pair while still holding the old, and never by the code a launch
//! uses, which would hand this process's arguments to whoever holds the pair. The old pair
//! goes at commit: whoever had connected to it and was not answered hears so, finds the
//! lock free and starts a copy of its own under the old name.

use std::fs::File;
use std::path::PathBuf;

use super::single_instance::{lock_for_claim, paths, Guard, Served};
use crate::identity::ClaimError;
use crate::name::SessionName;

/// The lock and socket a running copy answers on, and the means to change them.
pub struct Identity {
    app: gio::Application,
    served: Served,
    held: Named,
}

/// A pair held, and the key of the session it is named after.
struct Named {
    key: Option<String>,
    #[allow(dead_code)] // held for its drop, which lets the lock go and unlinks the socket
    guard: Guard,
}

/// A pair claimed and not yet moved to: [`commit`](Claim::commit) gives up the one held
/// before, dropping it gives this one back.
#[must_use]
pub struct Claim<'a> {
    identity: &'a mut Identity,
    /// `None` when the pair is the one held already, or once committed.
    taken: Option<Named>,
}

impl Identity {
    /// The identity of `app`, which holds `guard`, from the launch that elected it, as the
    /// session this process is.
    pub fn new(app: &gio::Application, guard: Guard, served: Served) -> Self {
        Self {
            app: app.clone(),
            served,
            held: Named {
                key: crate::current().map(|name| name.key().to_owned()),
                guard,
            },
        }
    }

    /// Take the pair of the session `name` beside the one held, and listen on it. Changes
    /// nothing when it fails.
    pub fn claim(&mut self, name: Option<&SessionName>) -> Result<Claim<'_>, ClaimError> {
        let key = name.map(|name| name.key().to_owned());
        if self.holds(&key) {
            return Ok(Claim {
                identity: self,
                taken: None,
            });
        }
        let pair = paths(name)
            .ok_or_else(|| ClaimError::Unavailable("there is no folder for the socket".into()))?;
        self.claim_at(key, pair)
    }

    /// Whether the pair of the session `key` is this process's already. One that started
    /// without the lock holds none, whatever it is named.
    fn holds(&self, key: &Option<String>) -> bool {
        self.held.guard.holds_lock() && *key == self.held.key
    }

    fn claim_at(
        &mut self,
        key: Option<String>,
        (lock_path, sock_path): (PathBuf, PathBuf),
    ) -> Result<Claim<'_>, ClaimError> {
        let unavailable = |why: &std::io::Error| ClaimError::Unavailable(why.to_string());
        let lock = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|e| unavailable(&e))?;
        if !lock_for_claim(&lock).map_err(|e| unavailable(&e))? {
            return Err(ClaimError::Held);
        }
        let guard = Guard::take_over(&self.app, lock, sock_path, self.served)
            .ok_or_else(|| ClaimError::Unavailable("the socket cannot be listened on".into()))?;
        Ok(Claim {
            identity: self,
            taken: Some(Named { key, guard }),
        })
    }
}

impl Claim<'_> {
    /// Answer on the claimed pair only.
    pub fn commit(mut self) {
        if let Some(taken) = self.taken.take() {
            self.identity.held = taken;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;
    use std::path::Path;

    const SERVED: Served = Served {
        told: |_, _| {},
        has_window: |_| false,
    };

    /// Run `body` with a main context of this test's own as the thread's.
    fn on_a_main_context(body: impl FnOnce(&glib::MainContext)) {
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| body(&context))
            .expect("the context is this thread's");
    }

    /// The descriptors `context` waits on that are closed.
    fn closed_descriptors(context: &glib::MainContext) -> Vec<i32> {
        let raw = context.as_ptr();
        let mut waits = [glib::ffi::GPollFD {
            fd: -1,
            events: 0,
            revents: 0,
        }; 64];
        let (mut priority, mut timeout) = (0, 0);
        // SAFETY: a live context this thread owns, a buffer of the length stated, and a
        // system call that only asks about a number.
        unsafe {
            glib::ffi::g_main_context_prepare(raw, &mut priority);
            let count = glib::ffi::g_main_context_query(
                raw,
                i32::MAX,
                &mut timeout,
                waits.as_mut_ptr(),
                waits.len() as i32,
            );
            waits[..count as usize]
                .iter()
                .map(|wait| wait.fd)
                .filter(|&fd| libc::fcntl(fd, libc::F_GETFD) == -1)
                .collect()
        }
    }

    fn identity() -> Identity {
        let app = gio::Application::new(
            Some("org.example.sessions.mac"),
            gio::ApplicationFlags::HANDLES_OPEN,
        );
        Identity::new(&app, Guard::default(), SERVED)
    }

    fn pair(dir: &Path, name: &str) -> (PathBuf, PathBuf) {
        (
            dir.join(format!("{name}.lock")),
            dir.join(format!("{name}.sock")),
        )
    }

    /// Whether another process would be refused the lock and find a listener.
    fn is_answering((lock, sock): &(PathBuf, PathBuf)) -> (bool, bool) {
        let lock = File::options()
            .read(true)
            .open(lock)
            .expect("the lock file");
        let locked = lock.try_lock().is_err();
        (locked, UnixStream::connect(sock).is_ok())
    }

    /// TDD 8.22: the new pair answers, the old one is let go only at commit, and a claim
    /// dropped leaves the old one answering. Mutation: a `commit` that keeps the old
    /// guard, or no commit at all.
    #[test]
    fn a_claim_takes_the_new_pair_beside_the_old_and_commit_gives_up_the_old() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (pair(dir.path(), "a"), pair(dir.path(), "b"));
        let mut identity = identity();
        identity
            .claim_at(Some("a".into()), a.clone())
            .expect("free")
            .commit();
        assert_eq!(is_answering(&a), (true, true));

        let abandoned = identity
            .claim_at(Some("b".into()), b.clone())
            .expect("free");
        assert_eq!(is_answering(&a), (true, true), "both while claimed");
        assert_eq!(is_answering(&b), (true, true));
        drop(abandoned);
        assert_eq!(is_answering(&a), (true, true));
        assert_eq!(is_answering(&b), (false, false));

        identity
            .claim_at(Some("b".into()), b.clone())
            .expect("free again")
            .commit();
        assert_eq!(is_answering(&b), (true, true));
        assert_eq!(is_answering(&a), (false, false));
    }

    /// TDD 8.22: claiming the name of a copy that holds no lock asks for it like any other.
    /// Mutation: `holds` without `holds_lock`.
    #[test]
    fn a_copy_without_the_lock_holds_no_pair() {
        let dir = tempfile::tempdir().unwrap();
        let mut identity = identity();
        assert!(!identity.holds(&None));
        identity
            .claim_at(Some("a".into()), pair(dir.path(), "a"))
            .expect("free")
            .commit();
        assert!(identity.holds(&Some("a".into())));
    }

    /// TDD 8.22: the main loop goes on after a move, and must not be left waiting on the
    /// socket given up; a launch that reached it unanswered still hears that nobody is
    /// there. Mutation: closing the socket at once.
    #[test]
    fn a_socket_given_up_is_closed_once_the_main_loop_has_let_go_of_it() {
        on_a_main_context(|context| {
            let dir = tempfile::tempdir().unwrap();
            let (a, b) = (pair(dir.path(), "a"), pair(dir.path(), "b"));
            let mut identity = identity();
            let mut to = |key: &str, pair: &(PathBuf, PathBuf)| {
                identity
                    .claim_at(Some(key.into()), pair.clone())
                    .expect("free")
                    .commit();
            };
            to("a", &a);
            while context.iteration(false) {}
            let mut launch = UnixStream::connect(&a.1).expect("it listens");
            to("b", &b);
            assert_eq!(closed_descriptors(context), [0; 0]);
            while context.iteration(false) {}
            assert_eq!(closed_descriptors(context), [0; 0]);

            launch
                .set_read_timeout(Some(std::time::Duration::from_secs(10)))
                .or_else(|e| match e.kind() {
                    // macOS refuses once the peer has hung up.
                    std::io::ErrorKind::InvalidInput => Ok(()),
                    _ => Err(e),
                })
                .unwrap();
            let heard = std::io::Read::read(&mut launch, &mut [0]);
            assert!(
                !matches!(&heard, Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
                "left waiting"
            );
            assert_eq!(heard.unwrap_or(0), 0);
        });
    }

    /// TDD 8.22. Mutation: a claim that goes on without the lock.
    #[test]
    fn a_held_pair_is_refused_and_nothing_changes() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (pair(dir.path(), "a"), pair(dir.path(), "b"));
        let mut identity = identity();
        identity
            .claim_at(Some("a".into()), a.clone())
            .expect("free")
            .commit();
        let holder = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&b.0)
            .unwrap();
        holder.try_lock().unwrap();

        let refused = identity.claim_at(Some("b".into()), b.clone());
        assert_eq!(refused.err(), Some(ClaimError::Held));
        assert_eq!(is_answering(&a), (true, true));
        assert!(!b.1.exists(), "no socket of this process's");
    }

    /// A claim no launch could reach fails whole: with its lock taken and nothing to
    /// listen on, the lock is let go and the old pair still answers. Mutation: a claim
    /// that goes on without a listener.
    #[test]
    fn a_claim_that_cannot_listen_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (pair(dir.path(), "a"), pair(dir.path(), "b"));
        let mut identity = identity();
        identity
            .claim_at(Some("a".into()), a.clone())
            .expect("free")
            .commit();
        std::fs::create_dir_all(b.1.join("in the way")).unwrap();

        let refused = identity.claim_at(Some("b".into()), b.clone());

        assert!(
            matches!(refused.err(), Some(ClaimError::Unavailable(_))),
            "unavailable"
        );
        let lock = File::options()
            .read(true)
            .open(&b.0)
            .expect("the lock file");
        assert!(lock.try_lock().is_ok(), "the lock is free");
        assert_eq!(is_answering(&a), (true, true));
    }
}
