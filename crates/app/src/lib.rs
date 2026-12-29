//! Glue between the UI core, the renderer, the authentication backends and Wayland.

mod backdrop;
pub mod cli;
mod controls;
mod preview;
mod saved;
mod sessions;
mod wayland;
mod wiping_alloc;
mod worker;

use std::{
    ffi::CStr,
    io, iter,
    mem::MaybeUninit,
    path::{Path, PathBuf},
    ptr,
};

use anyhow::{Context, Result, bail};
use mlock_auth::{AuthBackend, GreetdBackend, PamBackend};
use mlock_core::{Config, SessionCapabilities, accounts, config::CONFIG_PATH};

use cli::Mode;
use saved::Saved;

/// Runs `mode` with its real backend.
///
/// Reads `config_path`, or without one the system's configuration and the user's on top of it. The
/// greeter runs as a user of its own and gets only the former.
pub fn start(mode: Mode, config_path: Option<&Path>) -> Result<()> {
    let system = Path::new(CONFIG_PATH);
    let user = (mode.capabilities() == SessionCapabilities::LOCK)
        .then(user_config_path)
        .flatten();
    let paths = match config_path {
        Some(path) => vec![path],
        None => iter::once(system).chain(user.as_deref()).collect(),
    };
    let home = absolute_var("HOME");
    let config = match Config::load(&paths, home.as_deref()) {
        Ok(config) => config,
        // A typo in the theme must not leave the session unlocked or the machine without a login.
        Err(error) if !matches!(mode, Mode::Preview(_)) => {
            log::error!("{error}; ignoring this configuration");
            // A mistake in the user's file leaves the system's.
            match config_path {
                None => Config::load(&[system], home.as_deref()).unwrap_or_default(),
                Some(_) => Config::default(),
            }
        }
        Err(error) => return Err(error.into()),
    };
    let (backend, username): (Box<dyn AuthBackend>, _) = match mode {
        Mode::Lock => (
            Box::new(PamBackend::new(&config.lock.pam_service)?),
            Some(current_user()?),
        ),
        Mode::Greeter => {
            let socket = std::env::var_os("GREETD_SOCK")
                .context("GREETD_SOCK is not set; --greeter must be started by greetd")?;
            let backend = GreetdBackend::connect(Path::new(&socket))
                .with_context(|| format!("cannot connect to greetd at {socket:?}"))?;
            (Box::new(backend), greeter_user(mode, &config))
        }
        Mode::Preview(capabilities) => {
            let username = if capabilities == SessionCapabilities::LOCK {
                Some(current_user()?)
            } else {
                greeter_user(mode, &config)
            };
            (Box::new(preview::PreviewBackend), username)
        }
    };
    run(mode, config, backend, username)
}

fn user_config_path() -> Option<PathBuf> {
    let dir =
        absolute_var("XDG_CONFIG_HOME").or_else(|| Some(absolute_var("HOME")?.join(".config")));
    Some(dir?.join("mlock/config.toml"))
}

/// The value of an environment variable that holds an absolute path.
fn absolute_var(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

/// Who most likely wants to log in: the last user, the configured one, or the first listed.
fn greeter_user(mode: Mode, config: &Config) -> Option<String> {
    let mut users = accounts::load().into_iter().map(|user| user.name);
    let last = Saved::load(mode).user;
    // The account may be gone by now.
    last.filter(|last| users.clone().any(|user| user == *last))
        .or_else(|| config.greeter.default_user.clone())
        .or_else(|| users.next())
}

/// Runs `mode` with a caller-supplied backend and returns after the unlock or session start.
pub fn run(
    mode: Mode,
    config: Config,
    backend: Box<dyn AuthBackend>,
    username: Option<String>,
) -> Result<()> {
    if !matches!(mode, Mode::Preview(_)) {
        forbid_memory_dumps();
    }
    wayland::run(mode, config, backend, username)
}

/// Keeps the password out of core dumps and away from other processes of the same user.
fn forbid_memory_dumps() {
    // SAFETY: plain syscall without pointers.
    if unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) } != 0 {
        log::warn!("cannot disable core dumps: {}", io::Error::last_os_error());
    }
}

/// The name of the real user; unlike `$USER` it cannot be spoofed.
fn current_user() -> Result<String> {
    let mut entry = MaybeUninit::<libc::passwd>::uninit();
    let mut buffer = vec![0; 16 * 1024];
    let mut found = ptr::null_mut();
    // SAFETY: every pointer is valid for the call and `buffer.len()` is its real size.
    let status = unsafe {
        libc::getpwuid_r(
            libc::getuid(),
            entry.as_mut_ptr(),
            buffer.as_mut_ptr(),
            buffer.len(),
            &mut found,
        )
    };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status)).context("cannot look up the user");
    }
    if found.is_null() {
        bail!("the current user has no account entry");
    }
    // SAFETY: `found` points to `entry`, which getpwuid_r filled with pointers into `buffer`.
    let name = unsafe { CStr::from_ptr((*found).pw_name) };
    Ok(name.to_str().context("the user name is not UTF-8")?.into())
}
