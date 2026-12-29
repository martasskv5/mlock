//! End-to-end checks inside a nested compositor, driven by a virtual keyboard.
//!
//! `lock` locks the compositor, `greeter` logs in through a mock greetd. Both type a wrong and
//! then the right password. Neither runs against a real session, PAM or greetd; see
//! `scripts/nested-test.sh`.

use std::{
    os::unix::net::UnixListener,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use anyhow::{Result, bail, ensure};
use greetd_ipc::{AuthMessageType, ErrorType, Request, Response, codec::SyncCodec};
use mlock::cli::Mode;
use mlock_auth::{AuthBackend, AuthError};
use mlock_core::{AuthStep, Config, PromptKind, Secret};
use smithay_client_toolkit::reexports::{
    client::{
        Connection, Dispatch, EventQueue, QueueHandle, delegate_noop,
        globals::{GlobalListContents, registry_queue_init},
        protocol::{
            wl_keyboard::{KeyState, KeymapFormat},
            wl_registry::{self, WlRegistry},
            wl_seat::{self, WlSeat},
        },
    },
    protocols_misc::zwp_virtual_keyboard_v1::client::{
        zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1 as Manager,
        zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1 as VirtualKeyboard,
    },
};

const PASSWORD: &str = "abc";

/// Accepts `PASSWORD`; panics (and so fails the run) if it is asked something unexpected.
#[derive(Default)]
struct ScriptedBackend {
    denied: bool,
}

impl AuthBackend for ScriptedBackend {
    fn begin(&mut self, _: &str) -> Result<AuthStep, AuthError> {
        Ok(AuthStep::Prompt {
            kind: PromptKind::Secret,
            message: "Password: ".into(),
        })
    }

    fn respond(&mut self, response: Option<Secret>) -> Result<AuthStep, AuthError> {
        let response = response.ok_or(AuthError::OutOfOrder)?;
        if *response == PASSWORD {
            println!("right password after denial: {}", self.denied);
            return Ok(AuthStep::Authenticated);
        }
        println!("denied {:?}", *response);
        self.denied = true;
        Ok(AuthStep::Denied {
            message: "Authentication failed".into(),
        })
    }

    fn cancel(&mut self) -> Result<(), AuthError> {
        Ok(())
    }

    fn start_session(&mut self, _: &[String], _: &[String]) -> Result<(), AuthError> {
        Err(AuthError::Unsupported)
    }
}

fn main() -> Result<()> {
    env_logger::init();
    // The nested compositor runs with a private runtime directory. In there the real session's
    // socket has no name, so a relative display cannot reach it.
    let runtime = std::env::var("XDG_RUNTIME_DIR").unwrap_or_default();
    // Resolved, because /var/run is a symlink to /run.
    let resolved = Path::new(&runtime).canonicalize()?;
    let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_default();
    ensure!(
        !resolved.starts_with("/run")
            && !display.is_empty()
            && !display.contains('/')
            && std::env::var_os("WAYLAND_SOCKET").is_none(),
        "refusing to lock `{display}` in `{runtime}`: use scripts/nested-test.sh"
    );

    // Exits with an error instead of leaving a stuck test behind.
    thread::spawn(|| {
        thread::sleep(Duration::from_secs(30));
        eprintln!("timed out ");
        std::process::exit(1);
    });
    let config = PathBuf::from(std::env::args().nth(2).unwrap_or_default());
    match std::env::args().nth(1).as_deref() {
        Some("lock") => lock(&config),
        Some("greeter") => greeter(&config),
        _ => bail!("usage: nested_e2e lock|greeter [CONFIG]"),
    }
}

fn lock(config: &Path) -> Result<()> {
    let typist = Typist::spawn(&["ab", PASSWORD])?;
    mlock::run(
        Mode::Lock,
        Config::load(config)?,
        Box::new(ScriptedBackend::default()),
        Some("tester".into()),
    )?;
    println!("unlocked cleanly");
    typist.join().expect("the typist panicked")
}

fn greeter(config: &Path) -> Result<()> {
    let socket = Path::new(&std::env::var("XDG_RUNTIME_DIR")?).join("greetd.sock");
    let listener = UnixListener::bind(&socket)?;
    let server = thread::spawn(move || mock_greetd(&listener));
    // The username comes first, because the default config names no user.
    let typist = Typist::spawn(&["cab", "ab", PASSWORD])?;
    // SAFETY: the other threads do not touch the environment.
    unsafe { std::env::set_var("GREETD_SOCK", &socket) };
    mlock::start(Mode::Greeter, config)?;
    server.join().expect("the mock greetd panicked")?;
    println!("session started");
    typist.join().expect("the typist panicked")
}

/// Serves one greeter: refuses the first password, accepts `PASSWORD`, expects a session start.
fn mock_greetd(listener: &UnixListener) -> Result<()> {
    let (mut stream, _) = listener.accept()?;
    let mut denied = false;
    loop {
        let request = Request::read_from(&mut stream)?;
        println!("greetd got {request:?}");
        let response = match request {
            Request::CreateSession { username } => {
                ensure!(username == "cab", "unexpected user {username}");
                Response::AuthMessage {
                    auth_message_type: AuthMessageType::Secret,
                    auth_message: "Password: ".into(),
                }
            }
            Request::PostAuthMessageResponse { response }
                if response.as_deref() == Some(PASSWORD) =>
            {
                Response::Success
            }
            Request::PostAuthMessageResponse { .. } => {
                denied = true;
                Response::Error {
                    error_type: ErrorType::AuthError,
                    description: "AUTH_ERR".into(),
                }
            }
            Request::CancelSession => Response::Success,
            Request::StartSession { cmd, .. } => {
                Response::Success.write_to(&mut stream)?;
                ensure!(denied, "the wrong password was never sent");
                ensure!(cmd == Config::default().greeter.command, "wrong command");
                return Ok(());
            }
        };
        response.write_to(&mut stream)?;
    }
}

/// A virtual keyboard whose evdev codes 1, 2, 3 type `abc` and 4 is Enter.
struct Typist {
    queue: EventQueue<Client>,
    keyboard: VirtualKeyboard,
}

struct Client;

impl Typist {
    fn connect() -> Result<Self> {
        let conn = Connection::connect_to_env()?;
        let (globals, mut queue) = registry_queue_init::<Client>(&conn)?;
        let qh = queue.handle();
        let seat: WlSeat = globals.bind(&qh, 1..=7, ())?;
        let manager: Manager = globals.bind(&qh, 1..=1, ())?;
        let keyboard = manager.create_virtual_keyboard(&seat, &qh, ());
        let keymap = keymap()?;
        keyboard.keymap(
            KeymapFormat::XkbV1.into(),
            std::os::fd::AsFd::as_fd(&keymap),
            keymap.metadata()?.len() as u32,
        );
        queue.roundtrip(&mut Client)?;
        Ok(Self { queue, keyboard })
    }

    /// Types `lines` one after another, leaving time for the UI to appear and react.
    fn spawn(lines: &'static [&'static str]) -> Result<thread::JoinHandle<Result<()>>> {
        let mut typist = Self::connect()?;
        Ok(thread::spawn(move || {
            for line in lines {
                thread::sleep(Duration::from_millis(1500));
                typist.type_line(line)?;
            }
            Ok(())
        }))
    }

    fn type_line(&mut self, text: &str) -> Result<()> {
        let codes = text.bytes().map(|b| u32::from(b - b'a' + 1)).chain([4]);
        for (index, code) in codes.enumerate() {
            for state in [KeyState::Pressed, KeyState::Released] {
                self.keyboard.key(0, code, state.into());
                self.queue.roundtrip(&mut Client)?;
                // Hold the first key past the repeat delay: held text must not repeat.
                let hold = index == 0 && state == KeyState::Pressed;
                thread::sleep(Duration::from_millis(if hold { 900 } else { 40 }));
            }
        }
        Ok(())
    }
}

fn keymap() -> Result<std::fs::File> {
    use std::io::Write;
    let path = std::env::temp_dir().join(format!("mlock-keymap-{}", std::process::id()));
    let mut file = std::fs::File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)?;
    std::fs::remove_file(&path)?;
    file.write_all(
        b"xkb_keymap {
xkb_keycodes { minimum = 8; maximum = 255; <A> = 9; <B> = 10; <C> = 11; <RET> = 12; };
xkb_types { include \"complete\" };
xkb_compatibility { include \"complete\" };
xkb_symbols { key <A> { [a] }; key <B> { [b] }; key <C> { [c] }; key <RET> { [Return] }; };
};\0",
    )?;
    Ok(file)
}

impl Dispatch<WlRegistry, GlobalListContents> for Client {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<WlSeat, ()> for Client {
    fn event(
        _: &mut Self,
        _: &WlSeat,
        _: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
delegate_noop!(Client: ignore Manager);
delegate_noop!(Client: ignore VirtualKeyboard);
