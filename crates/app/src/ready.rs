//! Tells whoever started the lockscreen that the screen is locked.

use std::{
    fs::File,
    io::{Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::process::CommandExt,
    },
    path::Path,
    process::{Command, Stdio},
};

use anyhow::{Context, Result, bail};

/// The end that waits reads a newline once the screen is locked, or nothing if it never was.
pub struct Ready(File);

impl Ready {
    pub(crate) fn tell(mut self) {
        // Whoever waited may have given up.
        if let Err(error) = self.0.write_all(b"\n") {
            log::warn!("cannot report that the screen is locked: {error}");
        }
    }
}

/// Takes over a file descriptor given on the command line.
pub fn from_fd(fd: Option<i32>) -> Result<Option<Ready>> {
    let Some(fd) = fd else { return Ok(None) };
    // Commands of the widgets must not hold it open. This also finds out whether it is one.
    // SAFETY: plain syscall without pointers.
    if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
        return Err(std::io::Error::last_os_error()).with_context(|| format!("--ready-fd {fd}"));
    }
    // SAFETY: it is open, and called first thing in `main`, so nothing else in here owns it.
    Ok(Some(Ready(unsafe { File::from_raw_fd(fd) })))
}

/// Starts the lockscreen as a process of its own and returns once the screen is locked.
pub fn daemonize(config: Option<&Path>) -> Result<()> {
    let (mut reader, writer) = std::io::pipe()?;
    let fd = writer.as_raw_fd();
    let mut command = Command::new(std::env::current_exe()?);
    command.args(["--lock", "--ready-fd", &fd.to_string()]);
    if let Some(config) = config {
        command.arg("--config").arg(config);
    }
    command.stdin(Stdio::null()).stdout(Stdio::null());
    // SAFETY: both are async-signal-safe and `fd` stays open until after the fork.
    unsafe {
        command.pre_exec(move || {
            // Survives the terminal and the script it was started from.
            libc::setsid();
            if libc::fcntl(fd, libc::F_SETFD, 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = command.spawn().context("cannot start the lockscreen")?;
    drop(writer);
    if reader.read(&mut [0])? == 0 {
        let status = child.wait()?;
        bail!("the screen was not locked ({status})");
    }
    Ok(())
}
