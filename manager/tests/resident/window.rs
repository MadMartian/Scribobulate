//! The Manager's window as an editor asks for it, and what the Manager is without it. What
//! is in the window is `manager/src/window/tests.rs`'s, which has a display.

#[cfg(target_os = "linux")]
use sessions::messages::{Say, Tell, Who};

#[cfg(target_os = "linux")]
use super::updates::{is_greeted, join, on_a_main_loop};
#[cfg(target_os = "linux")]
use super::{ready, stays, wait_for, Rig};

/// What the Manager may use while nobody has asked for its window (TDD 33.10).
#[cfg(target_os = "linux")]
const MOST: u64 = 8 << 20;

/// The memory that is `pid`'s alone, in bytes: what ending it would give back.
#[cfg(target_os = "linux")]
fn memory_of(pid: u32) -> u64 {
    let rollup = std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).unwrap();
    let kilobytes: u64 = rollup
        .lines()
        .filter(|line| line.starts_with("Private_"))
        .map(|line| {
            let number = line.split_whitespace().nth(1).unwrap();
            number.parse::<u64>().unwrap()
        })
        .sum();
    kilobytes << 10
}

/// TDD 33.10. Mutation: GTK started with the Manager.
#[test]
fn a_manager_nobody_asked_for_a_window_is_small() {
    #[cfg(not(target_os = "linux"))]
    support::testsymlink::skipped("TDD 33.10", "the memory is read from Linux's /proc");
    #[cfg(target_os = "linux")]
    {
        let rig = Rig::new();
        let work = rig.open("work");
        let manager = rig.manager_of(&["work"]);
        // Let what it does at its start be done.
        stays(manager);
        let used = memory_of(manager);
        println!("the Manager's own memory: {} KB", used >> 10);
        assert!(used <= MOST, "{} KB", used >> 10);
        assert_eq!(rig.said("GTK started"), 0);
        work.quit();
    }
}

/// TDD 33.10. Mutations: nothing answered; the Manager ending with the window it could not
/// show, or kept by it once the last session closes.
#[test]
fn a_window_that_cannot_be_shown_is_answered_and_ends_nothing() {
    #[cfg(not(target_os = "linux"))]
    support::testsymlink::skipped("TDD 33.10", "GTK has a display always but on Linux");
    #[cfg(target_os = "linux")]
    on_a_main_loop(|wait| {
        let rig = Rig::new();
        let mut command = rig.stand_in("work");
        command.env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY");
        let work = ready(command.spawn().unwrap());
        let manager = rig.manager_of(&["work"]);
        let (link, heard) = join(&rig, Who::Separate);
        wait("it to join", &mut || is_greeted(&heard));
        link.say(&Say::Manage(None)).unwrap();
        wait("the answer", &mut || {
            heard.lock().unwrap().contains(&Tell::Window(false))
        });
        stays(manager);
        drop(link);
        work.quit();
        wait_for("it to end", || !super::alive(manager));
        assert_eq!(rig.said("held up"), 0, "its main thread ended by itself");
    });
}
