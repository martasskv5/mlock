//! End-to-end check of `ext-session-lock-v1` inside a nested compositor.
//!
//! Locks the compositor, types a wrong and then the right password
//! through a virtual keyboard, and exits once unlocked. It refuses to run against a real
//! session. PAM is not involved. See `scripts/nested-lock-test.sh`.

use std::{path::Path, thread, time::Duration};

use anyhow::{Result, ensure};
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
    let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_default();
    ensure!(
        !runtime.is_empty()
            && !Path::new(&runtime).starts_with("/run")
            && !display.is_empty()
            && !display.contains('/')
            && std::env::var_os("WAYLAND_SOCKET").is_none(),
        "refusing to lock `{display}` in `{runtime}`: use scripts/nested-lock-test.sh"
    );

    // Exits with an error instead of leaving a stuck test behind.
    thread::spawn(|| {
        thread::sleep(Duration::from_secs(30));
        eprintln!("timed out while locked");
        std::process::exit(1);
    });
    let mut typist = Typist::connect()?;
    let typist = thread::spawn(move || {
        thread::sleep(Duration::from_millis(1500));
        typist.type_line("ab")?;
        thread::sleep(Duration::from_millis(1500));
        typist.type_line(PASSWORD)
    });
    mlock::run(
        Mode::Lock,
        Config::default(),
        Box::new(ScriptedBackend::default()),
        Some("tester".into()),
    )?;
    println!("unlocked cleanly");
    typist.join().expect("the typist panicked")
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

    fn type_line(&mut self, text: &str) -> Result<()> {
        let codes = text.bytes().map(|b| u32::from(b - b'a' + 1)).chain([4]);
        for code in codes {
            for state in [KeyState::Pressed, KeyState::Released] {
                self.keyboard.key(0, code, state.into());
                self.queue.roundtrip(&mut Client)?;
                thread::sleep(Duration::from_millis(40));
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
