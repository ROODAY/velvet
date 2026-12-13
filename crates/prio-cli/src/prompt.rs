//! Prompts. Labels go to stderr, so stdout stays the command's output.
//!
//! Off a terminal every answer is the next line of stdin, in prompt order
//! (scripts and tests feed them that way).

use anyhow::{Context, Result};
use std::io::{BufRead, IsTerminal, Write};

/// The next line of stdin without its line ending. The end of input is an
/// error, not an empty answer.
fn read_line() -> Result<String> {
    let mut s = String::new();
    let n = std::io::stdin()
        .lock()
        .read_line(&mut s)
        .context("cannot read from stdin")?;
    if n == 0 {
        anyhow::bail!("no answer: stdin ended");
    }
    let end = s.trim_end_matches(['\r', '\n']).len();
    s.truncate(end);
    Ok(s)
}

fn label(text: &str) {
    eprint!("{text}");
    let _ = std::io::stderr().flush();
}

/// A visible answer (an email address).
pub fn line(text: &str) -> Result<String> {
    label(text);
    Ok(read_line()?.trim().to_string())
}

/// A hidden answer: typed without echo on a terminal, else the next line
/// of stdin.
pub fn secret(text: &str) -> Result<String> {
    if std::io::stdin().is_terminal() {
        return rpassword::prompt_password(text).context("cannot read the answer");
    }
    stdin_secret(text)
}

pub fn stdin_is_terminal() -> bool {
    std::io::stdin().is_terminal()
}

/// Whether this process can open its terminal (`/dev/tty`, or `CONIN$` on
/// Windows), whatever stdin is.
fn has_tty() -> bool {
    #[cfg(windows)]
    let path = "CONIN$";
    #[cfg(not(windows))]
    let path = "/dev/tty";
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .is_ok()
}

/// A hidden answer typed on the terminal even when stdin is piped; `None`
/// when there is no terminal.
pub fn tty_secret(text: &str) -> Result<Option<String>> {
    if !has_tty() {
        return Ok(None);
    }
    rpassword::prompt_password(text)
        .map(Some)
        .context("cannot read the answer")
}

/// A hidden answer read from stdin.
pub fn stdin_secret(text: &str) -> Result<String> {
    label(text);
    let answer = read_line()?;
    if !std::io::stdin().is_terminal() {
        eprintln!();
    }
    Ok(answer)
}

/// Yes or no. `yes` (a `--yes` flag) answers yes. Otherwise it asks on a
/// terminal (`y` or `yes`), and off a terminal it is no.
pub fn confirm(question: &str, yes: bool) -> Result<bool> {
    if yes {
        return Ok(true);
    }
    if !std::io::stdin().is_terminal() {
        return Ok(false);
    }
    label(&format!("{question} [y/N] "));
    let answer = read_line()?.trim().to_lowercase();
    Ok(answer == "y" || answer == "yes")
}

/// Yes or no, asked even off a terminal (the answer is then the next line
/// of stdin): for a choice that isn't destructive, such as keeping a weak
/// password. Anything but `y` or `yes` is no.
pub fn ask(question: &str) -> Result<bool> {
    ask_labelled(&format!("{question} [y/N] "))
}

/// [`ask`], with `shown` (a line to add somewhere) on a line of its own
/// between the question and `[y/N]`.
pub fn ask_about(question: &str, shown: &str) -> Result<bool> {
    ask_labelled(&format!("{question}\n{shown}\n[y/N] "))
}

fn ask_labelled(text: &str) -> Result<bool> {
    label(text);
    let answer = read_line()?.trim().to_lowercase();
    if !std::io::stdin().is_terminal() {
        eprintln!();
    }
    Ok(answer == "y" || answer == "yes")
}
