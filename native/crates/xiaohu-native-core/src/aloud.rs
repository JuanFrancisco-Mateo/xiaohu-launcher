//! Lines for whoever started this program, on its two outputs. `println!` and `eprintln!` end the program in the middle of its work once whoever held the
//! other end of the pipe is gone: a launcher that was closed, a script that has ended. (1 Jan 2027: the game did not come back from "Tune my PC". It had the
//! pipes of a script from its first start on, and printed into them as the third one began.) What is said here ends nothing: a line nobody hears is lost,
//! and the log's file has what matters.
//!
//! What the player's programs say goes this way; `println!` is for tests and tools.
use std::fmt::Arguments;
use std::io::Write;

/// A line on the standard output.
pub fn out(line: Arguments) {
    say(std::io::stdout().lock(), line);
}

/// A line on the standard error.
pub fn err(line: Arguments) {
    say(std::io::stderr().lock(), line);
}

/// Without an end of the line: a question.
pub fn ask(text: Arguments) {
    let mut to = std::io::stdout().lock();
    let _ = to.write_fmt(text).and_then(|()| to.flush());
}

fn say(mut to: impl Write, line: Arguments) {
    // (No text is made for it: some of these lines say that there is no memory.)
    let _ = to.write_fmt(format_args!("{line}\n")).and_then(|()| to.flush());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Error, ErrorKind, Read};
    use std::process::{Command, Stdio};

    /// The other end is gone.
    struct Gone;

    impl Write for Gone {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(Error::from(ErrorKind::BrokenPipe))
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Err(Error::from(ErrorKind::BrokenPipe))
        }
    }

    #[test]
    fn a_line_nobody_hears_ends_nothing() {
        say(Gone, format_args!("a line"));
        let mut heard = Vec::new();
        say(&mut heard, format_args!("{} and {}", 1, "two"));
        assert_eq!(heard, b"1 and two\n");
    }

    /// Set in the process [`a_pipe_that_was_closed_ends_nothing`] starts, and with what that ends once it came through.
    const ALONE: &str = "XIAOHU_NATIVE_TEST_ALOUD_ALONE";
    const THROUGH: i32 = 7;

    /// With a real pipe of Windows', whose other end is closed before anything is said.
    #[test]
    fn a_pipe_that_was_closed_ends_nothing() {
        if std::env::var_os(ALONE).is_some() {
            // (Until the one that started this has closed its end, which it does before it closes this.)
            let _ = std::io::stdin().read_to_end(&mut Vec::new());
            assert!(std::io::stderr().write_all(b"x").is_err(), "the pipe is closed");
            err(format_args!("a line nobody hears"));
            // (And `eprintln!` would have ended it: what this file is for.)
            assert!(std::panic::catch_unwind(|| eprintln!("a line nobody hears")).is_err());
            std::process::exit(THROUGH);
        }
        let mut other = Command::new(std::env::current_exe().unwrap());
        other.args(["--exact", "aloud::tests::a_pipe_that_was_closed_ends_nothing", "--nocapture", "--test-threads=1"]).env(ALONE, "1");
        let mut other = other.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap();
        drop(other.stderr.take());
        drop(other.stdin.take());
        assert_eq!(other.wait().unwrap().code(), Some(THROUGH));
    }
}
