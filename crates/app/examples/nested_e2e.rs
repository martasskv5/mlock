//! End-to-end checks inside a nested compositor, driven by a virtual keyboard.
//!
//! `lock` locks the compositor and changes the background through the settings popover, `greeter`
//! logs in through a mock greetd after picking a user and a session there. Both type a wrong and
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
use mlock_core::{
    AuthStep, Config, PromptKind, Secret, accounts, sessions,
    widgets::{Corner, Music, Widgets},
};
use smithay_client_toolkit::reexports::{
    client::{
        Connection, Dispatch, EventQueue, QueueHandle, delegate_noop,
        globals::{GlobalListContents, registry_queue_init},
        protocol::{
            wl_keyboard::{KeyState, KeymapFormat},
            wl_output::{self, Transform, WlOutput},
            wl_pointer::ButtonState,
            wl_registry::{self, WlRegistry},
            wl_seat::{self, WlSeat},
        },
    },
    protocols_misc::zwp_virtual_keyboard_v1::client::{
        zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1 as Manager,
        zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1 as VirtualKeyboard,
    },
    protocols_wlr::virtual_pointer::v1::client::{
        zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1 as PointerManager,
        zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1 as VirtualPointer,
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
        Some("greeter") => greeter(&config, false),
        Some("relogin") => greeter(&config, true),
        _ => bail!("usage: nested_e2e lock|greeter|relogin [CONFIG]"),
    }
}

fn lock(config: &Path) -> Result<()> {
    // The gear opens the popover; the third background is always a shader.
    let home = std::env::home_dir();
    let (mut config, errors) = Config::load(&[config], home.as_deref());
    ensure!(errors.is_empty(), "{errors:?}");
    let lines: &[_] = if config.widgets.settings.visible {
        &["ab\n", "*", "@", "vvv\n", "!", "abc\n"]
    } else {
        &["ab\n", "*", ",", "vvv\n", "!", "abc\n"]
    };
    // With the default look, because the typist has to find its button.
    config.widgets.music = Music {
        visible: true,
        ..Music::default()
    };
    let typist = Typist::spawn(lines, &config.widgets)?;
    // A wrong key press must not suspend the machine.
    config.lock.power_actions.clear();
    mlock::run(
        Mode::Lock,
        config,
        Box::new(ScriptedBackend::default()),
        Some("tester".into()),
        None,
    )?;
    println!("unlocked cleanly");
    typist.join().expect("the typist panicked")
}

/// With `is_second`, expects what an earlier run chose and types nothing but the password.
fn greeter(config: &Path, is_second: bool) -> Result<()> {
    let socket = Path::new(&std::env::var("XDG_RUNTIME_DIR")?).join("greetd.sock");
    let listener = UnixListener::bind(&socket)?;
    let server = thread::spawn(move || mock_greetd(&listener, is_second));
    // The first listed user is preselected. Escape asks for a name instead. Then the popover picks
    // the first listed user again and the last session.
    let lines: &[_] = if is_second {
        &["ab\n", "abc\n"]
    } else {
        &["!", "cab\n", ",", "v\n", "^\n", "!", "ab\n", "abc\n"]
    };
    let typist = Typist::spawn(lines, &Widgets::default())?;
    // SAFETY: the other threads do not touch the environment.
    unsafe { std::env::set_var("GREETD_SOCK", &socket) };
    mlock::start(Mode::Greeter, Some(config), None)?;
    server.join().expect("the mock greetd panicked")?;
    println!("session started");
    typist.join().expect("the typist panicked")
}

/// Serves one greeter: refuses the first password, accepts `PASSWORD`, expects a session start.
fn mock_greetd(listener: &UnixListener, is_second: bool) -> Result<()> {
    let (mut stream, _) = listener.accept()?;
    let mut denied = false;
    let listed = accounts::load().first().map(|user| user.name.clone());
    let users: Vec<_> = listed
        .clone()
        .into_iter()
        .chain(["cab".to_owned()])
        .chain(listed)
        .skip(if is_second { 2 } else { 0 })
        .collect();
    let mut created = Vec::new();
    loop {
        let request = Request::read_from(&mut stream)?;
        println!("greetd got {request:?}");
        let response = match request {
            Request::CreateSession { username } => {
                created.push(username);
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
            Request::StartSession { cmd, env } => {
                Response::Success.write_to(&mut stream)?;
                ensure!(denied, "the wrong password was never sent");
                created.dedup();
                ensure!(
                    created == users,
                    "logged in {created:?} instead of {users:?}"
                );
                let session = sessions::load().pop();
                let session = session.ok_or_else(|| anyhow::anyhow!("no sessions installed"))?;
                ensure!(cmd == session.command, "wrong command {cmd:?}");
                let desktop = format!("XDG_SESSION_DESKTOP={}", session.id);
                ensure!(env.contains(&desktop), "wrong environment {env:?}");
                return Ok(());
            }
        };
        response.write_to(&mut stream)?;
    }
}

/// A virtual keyboard and mouse, driven by text: `abc` and newline are themselves, `,` is
/// `Ctrl+,`, `^` Up, `v` Down, `!` Escape, `@` clicks the settings gear
/// and `*` the button that pauses the music.
struct Typist {
    queue: EventQueue<Client>,
    client: Client,
    keyboard: VirtualKeyboard,
    pointer: VirtualPointer,
    widgets: Widgets,
}

/// The position of each character is its evdev code minus one.
const KEYS: &str = "abc\n,^v!";

/// Size of the first output.
#[derive(Default)]
struct Client {
    width: u32,
    height: u32,
    /// Set for a nested niri, which applies this to the virtual pointer as well.
    is_flipped: bool,
}

impl Typist {
    fn connect(widgets: Widgets) -> Result<Self> {
        let conn = Connection::connect_to_env()?;
        let (globals, mut queue) = registry_queue_init::<Client>(&conn)?;
        let qh = queue.handle();
        let seat: WlSeat = globals.bind(&qh, 1..=7, ())?;
        let manager: Manager = globals.bind(&qh, 1..=1, ())?;
        let keyboard = manager.create_virtual_keyboard(&seat, &qh, ());
        let output: WlOutput = globals.bind(&qh, 1..=4, ())?;
        let pointers: PointerManager = globals.bind(&qh, 2..=2, ())?;
        let pointer =
            pointers.create_virtual_pointer_with_output(Some(&seat), Some(&output), &qh, ());
        let mut client = Client::default();
        let keymap = keymap()?;
        keyboard.keymap(
            KeymapFormat::XkbV1.into(),
            std::os::fd::AsFd::as_fd(&keymap),
            keymap.metadata()?.len() as u32,
        );
        queue.roundtrip(&mut client)?;
        Ok(Self {
            queue,
            client,
            keyboard,
            pointer,
            widgets,
        })
    }

    /// Types `lines` one after another, leaving time for the UI to appear and react.
    fn spawn(
        lines: &'static [&'static str],
        widgets: &Widgets,
    ) -> Result<thread::JoinHandle<Result<()>>> {
        let mut typist = Self::connect(widgets.clone())?;
        Ok(thread::spawn(move || {
            for (index, line) in lines.iter().enumerate() {
                // Generous at first: keys typed before the window has focus are lost.
                let pause = if index == 0 { 3000 } else { 800 };
                thread::sleep(Duration::from_millis(pause));
                typist.type_line(line, index == 0)?;
            }
            Ok(())
        }))
    }

    /// Clicks where the configuration puts the gear.
    fn click_gear(&mut self) -> Result<()> {
        let (width, height) = (self.client.width as f32, self.client.height as f32);
        let gear = &self.widgets.settings;
        let distance = (gear.margin + gear.size * gear.scale / 2.0) * self.unit();
        let is_left = matches!(gear.anchor, Corner::TopLeft | Corner::BottomLeft);
        let is_top = matches!(gear.anchor, Corner::TopLeft | Corner::TopRight);
        let x = if is_left { distance } else { width - distance } as u32;
        let y = if is_top { distance } else { height - distance } as u32;
        self.click(x, y)
    }

    /// Clicks in the middle between the cover and the right edge of the card.
    fn click_pause(&mut self) -> Result<()> {
        let (width, height) = (self.client.width as f32, self.client.height as f32);
        let unit = self.unit();
        self.click(
            (width / 2.0 + 60.0 * unit) as u32,
            (height - 70.0 * unit) as u32,
        )
    }

    /// Pixels per authored one.
    fn unit(&self) -> f32 {
        let (width, height) = (self.client.width as f32, self.client.height as f32);
        self.widgets.scale * (height / 1080.0).min(width / 1000.0).max(0.3)
    }

    fn click(&mut self, x: u32, y: u32) -> Result<()> {
        let y = if self.client.is_flipped {
            self.client.height - y
        } else {
            y
        };
        // Twice, because only a motion after the pointer entered shows the cursor.
        for x in [x - 1, x] {
            self.pointer
                .motion_absolute(0, x, y, self.client.width, self.client.height);
            self.pointer.frame();
            self.queue.roundtrip(&mut self.client)?;
            thread::sleep(Duration::from_millis(50));
        }
        for state in [ButtonState::Pressed, ButtonState::Released] {
            self.pointer.button(0, 0x110, state);
            self.pointer.frame();
            self.queue.roundtrip(&mut self.client)?;
            thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }

    fn type_line(&mut self, text: &str, hold_first: bool) -> Result<()> {
        for (index, key) in text.chars().enumerate() {
            if key == '@' {
                self.click_gear()?;
                continue;
            }
            if key == '*' {
                self.click_pause()?;
                continue;
            }
            let Some(code) = KEYS.find(key) else {
                bail!("no key types {key:?}");
            };
            // Control is bit 2 of every XKB modifier mask.
            let modifiers = if key == ',' { 4 } else { 0 };
            self.keyboard.modifiers(modifiers, 0, 0, 0);
            for state in [KeyState::Pressed, KeyState::Released] {
                self.keyboard.key(0, code as u32 + 1, state.into());
                self.queue.roundtrip(&mut self.client)?;
                // Hold the first key past the repeat delay: held text must not repeat.
                let hold = hold_first && index == 0 && state == KeyState::Pressed;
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
    // Named after the process, because niri does not announce the keymap of a virtual keyboard to a
    // new client if an earlier virtual keyboard had the same one.
    let id = std::process::id();
    let keymap = format!(
        "xkb_keymap {{
xkb_keycodes {{ minimum = 8; maximum = 255; <A> = 9; <B> = 10; <C> = 11; <RET> = 12;
    <COM> = 13; <UP> = 14; <DOWN> = 15; <ESC> = 16; }};
xkb_types {{ include \"complete\" }};
xkb_compatibility {{ include \"complete\" }};
xkb_symbols {{ name[1] = \"mlock test {id}\"; key <A> {{ [a] }}; key <B> {{ [b] }}; key <C> {{ [c] }}; key <RET> {{ [Return] }};
    key <COM> {{ [comma] }}; key <UP> {{ [Up] }}; key <DOWN> {{ [Down] }}; key <ESC> {{ [Escape] }}; }};
}};\0"
    );
    file.write_all(keymap.as_bytes())?;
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
impl Dispatch<WlOutput, ()> for Client {
    fn event(
        client: &mut Self,
        _: &WlOutput,
        event: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_output::Event::Mode { width, height, .. } => {
                (client.width, client.height) = (width as u32, height as u32);
            }
            wl_output::Event::Geometry { transform, .. } => {
                client.is_flipped = transform
                    .into_result()
                    .is_ok_and(|t| t == Transform::Flipped180);
            }
            _ => {}
        }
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
delegate_noop!(Client: ignore PointerManager);
delegate_noop!(Client: ignore VirtualPointer);
