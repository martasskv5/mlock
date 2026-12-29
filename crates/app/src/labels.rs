//! Commands whose output is shown in a label.

use std::{
    collections::BTreeMap,
    io::Read,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Result, bail};
use mlock_core::widgets::Label;
use smithay_client_toolkit::reexports::calloop::channel::Sender;

pub const TIMEOUT: Duration = Duration::from_secs(15);
pub const RETRY: Duration = Duration::from_secs(60);
const MAX_CHARS: usize = 200;
const MAX_LINES: usize = 60;

/// Keeps running the commands of `labels`, each in a thread of its own, and sends the name of the
/// label with every output.
pub fn spawn(labels: &BTreeMap<String, Label>, outputs: &Sender<(String, String)>) -> Result<()> {
    for (name, label) in labels {
        if label.command.is_empty() || !label.visible {
            continue;
        }
        let (name, command) = (name.clone(), label.command.clone());
        let run = if label.multiline { run_multiline } else { run };
        let interval = Duration::from_secs(label.interval.into());
        let outputs = outputs.clone();
        thread::Builder::new().name("label".into()).spawn(move || {
            loop {
                // The network is often not up yet right after waking from sleep.
                let pause = match run(&command, TIMEOUT) {
                    Ok(text) => {
                        if outputs.send((name.clone(), text)).is_err() || interval.is_zero() {
                            return;
                        }
                        interval
                    }
                    Err(error) => {
                        log::warn!("the command of label `{name}` failed: {error}");
                        if interval.is_zero() {
                            RETRY
                        } else {
                            interval.min(RETRY)
                        }
                    }
                };
                thread::sleep(pause);
            }
        })?;
    }
    Ok(())
}

/// Returns the output on a single line.
pub fn run(command: &[String], timeout: Duration) -> Result<String> {
    let text = output(command, timeout)?;
    let words: Vec<_> = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect();
    Ok(words.join(" ").chars().take(MAX_CHARS).collect())
}

/// Returns the output with its lines and spaces.
pub fn run_multiline(command: &[String], timeout: Duration) -> Result<String> {
    let text = output(command, timeout)?.replace('\t', "    ");
    let lines: Vec<String> = text
        .trim_end()
        .lines()
        .take(MAX_LINES)
        .map(|line| {
            let line = line.trim_end().chars().filter(|c| !c.is_control());
            line.take(MAX_CHARS).collect()
        })
        .collect();
    Ok(lines.join("\n"))
}

/// Returns the output as it is, up to 4 KiB.
pub fn output(command: &[String], timeout: Duration) -> Result<String> {
    let [program, args @ ..] = command else {
        bail!("it is empty");
    };
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() > timeout {
            child.kill()?;
            child.wait()?;
            bail!("it took too long");
        }
        thread::sleep(Duration::from_millis(50));
    };
    if !status.success() {
        bail!("{status}");
    }
    let mut output = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        stdout.take(4096).read_to_end(&mut output)?;
    }
    Ok(String::from_utf8_lossy(&output).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(script: &str) -> Result<String> {
        let command = ["sh", "-c", script].map(String::from);
        run(&command, Duration::from_millis(300))
    }

    #[test]
    fn returns_the_output_on_one_line() {
        assert_eq!(sh("printf ' a\\n b\\t'").unwrap(), "a b");
        assert_eq!(sh("true").unwrap(), "");
    }

    #[test]
    fn can_keep_the_lines() {
        let command = ["printf", "\n  a\tb \n\nc\r\n\n"].map(String::from);
        assert_eq!(run_multiline(&command, TIMEOUT).unwrap(), "\n  a    b\n\nc");
    }

    #[test]
    fn reports_failures_and_ends_slow_commands() {
        assert!(sh("echo partial; exit 1").is_err());
        assert!(sh("exec sleep 5").is_err());
        assert!(run(&["/nonexistent".into()], TIMEOUT).is_err());
    }
}
