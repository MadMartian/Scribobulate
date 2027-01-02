//! What `/proc` says of another process.

/// Whether `pid` has begun to end: it runs nothing any more and answers nobody.
///
/// After a crash the system writes the process's memory down first, or hands it to a program
/// that does (`core(5)`), and only then closes what the process had open. Until then it keeps
/// its connection to the session bus and its locks; about 30 seconds were MEASURED with
/// Ubuntu's crash reporter.
///
/// `false` where it cannot be told, as of a process this one cannot see.
pub fn is_ending(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/status"))
        .is_ok_and(|status| tells_of_an_end(&status))
}

/// [`is_ending`], of the text of `/proc/<pid>/status`. The kernel says `CoreDumping` since 4.15.
fn tells_of_an_end(status: &str) -> bool {
    status
        .lines()
        .filter_map(|line| line.split_once(':'))
        .any(|(field, value)| match field {
            "CoreDumping" => value.trim() == "1",
            // Ended, and not yet asked about by the process that started it; or going.
            "State" => value.trim_start().starts_with(['Z', 'X']),
            _ => false,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TDD 8.7a. A core is not written here: the system's crash reporter would take it up.
    /// Mutations: either field not looked at; a stopped process taken for one that ends.
    #[test]
    fn a_process_whose_core_is_written_is_ending_and_a_frozen_one_is_not() {
        let status = |state: &str, dumping: &str| {
            format!("Name:\tscribobulate\nState:\t{state}\nPid:\t7\nCoreDumping:\t{dumping}\n")
        };
        assert!(tells_of_an_end(&status("D (disk sleep)", "1")));
        assert!(tells_of_an_end(&status("Z (zombie)", "0")));
        for runs in ["R (running)", "S (sleeping)", "T (stopped)"] {
            assert!(!tells_of_an_end(&status(runs, "0")), "{runs}");
        }
        assert!(!tells_of_an_end("Name:\tZ\nState:\tS (sleeping)\n"));
    }

    /// The system's own words, for a process that runs and for the same one once ended.
    #[test]
    fn the_system_tells_a_process_that_has_ended() {
        assert!(!is_ending(std::process::id()));
        let mut child = std::process::Command::new("/bin/cat")
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        assert!(!is_ending(child.id()));
        drop(child.stdin.take());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !is_ending(child.id()) {
            assert!(std::time::Instant::now() < deadline, "never said to end");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        child.wait().unwrap();
        assert!(!is_ending(child.id()), "nobody has that number now");
    }
}
