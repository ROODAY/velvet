//! Prompts. Labels go to stderr, so stdout stays the command's output.
//!
//! Off a terminal every answer is the next line of stdin, in prompt order
//! (scripts and tests feed them that way).

use anyhow::{Context, Result};
use std::io::{BufRead, IsTerminal, Write};

/// The next line of stdin without its line ending; empty at the end of input.
fn read_line() -> Result<String> {
    let mut s = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut s)
        .context("cannot read from stdin")?;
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

/// A hidden answer read from stdin even on a terminal (`--key-stdin`).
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
