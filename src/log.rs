//! Writes the viewer's messages to stderr.
//!
//! The viewer outlives the terminal it was started from, and `eprintln!`
//! panics once what stderr leads to is gone. A message nobody can read is no
//! reason to close the window, so one that cannot be written is let go.

use std::fmt::Arguments;
use std::io::Write;

/// Logs a message, formatted as `eprintln!` does.
macro_rules! log {
    ($($message:tt)*) => {
        $crate::log::write(format_args!($($message)*))
    };
}

pub fn write(message: Arguments) {
    let _ = writeln!(std::io::stderr(), "{message}");
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};

    /// Set for the copy of the tests that logs to nowhere.
    const CHILD: &str = "MELKKIPDF_LOG_TEST_CHILD";

    #[test]
    fn logging_to_a_closed_pipe_does_not_panic() {
        if std::env::var_os(CHILD).is_some() {
            log!("Nobody reads page {}.", 1);
            return;
        }
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let name = "log::tests::logging_to_a_closed_pipe_does_not_panic";
        let status = Command::new(std::env::current_exe().unwrap())
            // Uncaptured, or the test harness takes the message itself.
            .args(["--exact", name, "--nocapture"])
            .env(CHILD, "1")
            .stdout(Stdio::null())
            .stderr(writer)
            .status()
            .unwrap();
        assert!(status.success(), "logging to a closed pipe ended with {status}");
    }
}
