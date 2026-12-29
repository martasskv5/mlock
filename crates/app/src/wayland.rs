//! The Wayland client: outputs, input and the session lock lifecycle.

use std::{
    collections::BTreeMap,
    mem,
    ptr::NonNull,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use mlock_auth::{AuthBackend, faillock};
use mlock_core::{
    Action, Animation, AuthStep, Config, Key, SessionCapabilities, UiState,
    config::BackgroundConfig,
    layout::{LiveTexts, build_scene, image_key},
    menu::{Choice, Menu, Target},
    music::{Button, COVER, COVER_SIZE},
};
use mlock_render::{Backdrop, FrameOutcome, OutputSurface, Renderer, VideoFrame, rwh};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, FrameCallbackData},
    delegate_dispatch2, delegate_registry,
    output::{OutputHandler, OutputState},
    reexports::{
        calloop::{
            EventLoop, LoopHandle, channel,
            timer::{TimeoutAction, Timer},
        },
        calloop_wayland_source::WaylandSource,
        client::{
            Connection, Proxy, QueueHandle,
            globals::registry_queue_init,
            protocol::{
                wl_keyboard::WlKeyboard,
                wl_output::{Transform, WlOutput},
                wl_pointer::WlPointer,
                wl_seat::WlSeat,
                wl_surface::WlSurface,
            },
        },
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        keyboard::{KeyEvent, KeyboardHandler, Keymap, Keysym, Modifiers, RawModifiers},
        pointer::{
            CursorIcon, PointerEvent, PointerEventKind, PointerHandler, ThemeSpec, ThemedPointer,
        },
    },
    session_lock::{
        SessionLock, SessionLockHandler, SessionLockState, SessionLockSurface,
        SessionLockSurfaceConfigure,
    },
    shell::{
        WaylandSurface,
        xdg::{
            XdgShell,
            window::{Window, WindowConfigure, WindowDecorations, WindowHandler},
        },
    },
    shm::{Shm, ShmHandler},
};
use zeroize::Zeroize;

use crate::{
    backdrop, capture,
    cli::Mode,
    controls::{self, LayoutSwitcher, Preset},
    images::{self, Loaded as LoadedImage},
    labels, music,
    ready::Ready,
    saved::{Override, Saved, background_key},
    sessions::{self, Launch},
    video::Playback,
    worker::{self, Reply, Request, Requests},
};

const PREVIEW_SIZE: (u32, u32) = (1280, 720);
/// `BTN_LEFT` of linux/input-event-codes.h.
const LEFT_BUTTON: u32 = 0x110;

pub fn run(
    mode: Mode,
    config: Config,
    backend: Box<dyn AuthBackend>,
    username: Option<String>,
    ready: Option<Ready>,
) -> Result<()> {
    // Everything that can fail does so before the session is locked.
    let renderer = Renderer::new()?;
    let conn = Connection::connect_to_env().context("cannot connect to the Wayland compositor")?;
    let (globals, mut queue) = registry_queue_init::<App>(&conn)?;
    let qh = queue.handle();
    let mut event_loop: EventLoop<'static, App> = EventLoop::try_new()?;
    let (requests, replies) = worker::spawn(backend)?;
    // The greeter has no desktop to show.
    let desktop = if config.background.desktop && mode != Mode::Greeter {
        capture::desktop()
    } else {
        Vec::new()
    };
    let (video_frames, video_frames_rx) = channel::channel();
    let (backdrop_requests, backdrops) = backdrop::spawn(desktop, video_frames)?;
    let (notices, notices_rx) = channel::channel();
    let (outputs, outputs_rx) = channel::channel();
    labels::spawn(&config.widgets.labels, &outputs)?;
    let (loaded_images, images_rx) = channel::channel();
    images::spawn(&config.widgets, &loaded_images)?;
    let (tracks, tracks_rx) = channel::channel();
    let shows_music = config.widgets.music.visible && mode != Mode::Greeter;
    if shows_music {
        music::spawn(&config.widgets.music, tracks, notices.clone())?;
    }
    let side = COVER_SIZE * config.widgets.scale * config.widgets.music.scale;
    let covers = images::spawn_covers(side, loaded_images)?;
    let capabilities = mode.capabilities();
    let (state, first_action) = UiState::new(capabilities, username);
    let saved = Saved::load(mode);
    let (launches, mut launch) = sessions::load(&config.greeter);
    if let Some(command) = saved
        .session
        .as_ref()
        .and_then(|s| s.get(&config.greeter.command))
        && let Some(index) = launches.iter().position(|l| l.command == *command)
    {
        launch = index;
    }
    let (presets, mut preset) = controls::presets(&config.background);
    if let Some(key) = saved
        .background
        .as_ref()
        .and_then(|b| b.get(&background_key(&config.background)))
        && let Some(index) = presets
            .iter()
            .position(|p| background_key(&p.config) == *key)
    {
        preset = index;
    }
    let background = &presets[preset].config;
    if !background.is_plain() {
        backdrop_requests.send(background.clone())?;
    }
    let mut menu = Menu::new(controls::sections(
        capabilities,
        &config,
        (&launches, launch),
        (&presets, preset),
    ));
    menu.select_user(state.username());

    let mut app = App {
        views: Vec::new(),
        renderer,
        lock: None,
        unlock_when_locked: false,
        ready,
        covers,
        backdrop_outputs: Vec::new(),
        video: None,
        next_frame: None,
        exit: None,
        mode,
        live: LiveTexts::now(&config.widgets, &BTreeMap::new()),
        label_outputs: BTreeMap::new(),
        animation: Animation::new(
            config.background.pause_after(),
            config.animation.background(),
            Instant::now(),
        ),
        config,
        state,
        menu,
        active_surface: None,
        launches,
        launch,
        presets,
        saved,
        backdrop_requests,
        notices,
        layout_switcher: LayoutSwitcher::detect(),
        layouts: Vec::new(),
        layout: 0,
        requests,
        last_step: Instant::now(),
        modifiers: Modifiers::default(),
        keyboards: Vec::new(),
        pointers: Vec::new(),
        loop_handle: event_loop.handle(),
        compositor: CompositorState::bind(&globals, &qh)?,
        outputs: OutputState::new(&globals, &qh),
        seats: SeatState::new(&globals, &qh),
        shm: Shm::bind(&globals, &qh)?,
        registry: RegistryState::new(&globals),
        qh: qh.clone(),
        conn: conn.clone(),
    };
    // Learn about the outputs before creating surfaces for them.
    queue.roundtrip(&mut app)?;

    let handle = event_loop.handle();
    handle
        .insert_source(replies, |event, _, app| match event {
            channel::Event::Msg(reply) => app.on_reply(reply),
            channel::Event::Closed => {
                app.state.fail("The authentication thread stopped");
                app.redraw_all();
            }
        })
        .map_err(|e| anyhow!("{e}"))?;
    handle
        .insert_source(backdrops, |event, _, app| {
            if let channel::Event::Msg(loaded) = event {
                app.on_backdrop(loaded);
            }
        })
        .map_err(|e| anyhow!("{e}"))?;
    handle
        .insert_source(video_frames_rx, |event, _, app| {
            if let channel::Event::Msg((id, frame)) = event
                && app.video.as_ref().is_some_and(|video| video.id == id)
            {
                app.next_frame = Some(frame);
                if app.take_video_frame() {
                    app.flush_redraws();
                }
            }
        })
        .map_err(|e| anyhow!("{e}"))?;
    handle
        .insert_source(notices_rx, |event, _, app| {
            if let channel::Event::Msg(notice) = event {
                app.state.notify(&notice);
                app.redraw_all();
            }
        })
        .map_err(|e| anyhow!("{e}"))?;
    handle
        .insert_source(outputs_rx, |event, _, app| {
            if let channel::Event::Msg((name, output)) = event {
                app.label_outputs.insert(name, output);
                app.on_tick();
            }
        })
        .map_err(|e| anyhow!("{e}"))?;
    handle
        .insert_source(images_rx, |event, _, app| {
            if let channel::Event::Msg(image) = event {
                app.on_image(image);
            }
        })
        .map_err(|e| anyhow!("{e}"))?;
    handle
        .insert_source(tracks_rx, |event, _, app| {
            if let channel::Event::Msg(track) = event {
                app.on_track(track);
            }
        })
        .map_err(|e| anyhow!("{e}"))?;
    handle
        .insert_source(Timer::immediate(), |_, _, app| {
            app.on_tick();
            TimeoutAction::ToDuration(until_next_second())
        })
        .map_err(|e| anyhow!("{e}"))?;

    // Kept alive because dropping them would destroy their globals.
    let lock_state = SessionLockState::new(&globals, &qh);
    let xdg_shell;
    if mode == Mode::Lock {
        app.check_presentation(&qh)?;
        app.lock = Some(
            lock_state
                .lock(&qh)
                .context("the compositor does not support ext-session-lock-v1")?,
        );
        for output in app.outputs.outputs().collect::<Vec<_>>() {
            app.add_lock_surface(&qh, output);
        }
    } else {
        xdg_shell = XdgShell::bind(&globals, &qh)?;
        app.add_window(&qh, &xdg_shell);
    }
    app.check_fonts();
    app.update_attempts();
    app.perform(first_action);

    WaylandSource::new(conn, queue)
        .insert(handle)
        .map_err(|e| anyhow!("{e}"))?;
    let result = loop {
        if let Err(error) = event_loop.dispatch(None, &mut app) {
            break Err(error).context("the event loop failed");
        }
        if let Some(result) = app.exit.take() {
            break result;
        }
    };
    // Still set only if authentication never succeeded. SCTK would send `destroy` on drop, which
    // is a protocol error for an active lock; dying without it keeps the session locked.
    mem::forget(app.lock.take());
    result
}

fn until_next_second() -> Duration {
    let elapsed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    Duration::from_nanos(u64::from(1_000_000_000 - elapsed.min(999_999_999)))
}

enum Role {
    Lock(SessionLockSurface),
    Window(Window),
}

impl Role {
    fn wl_surface(&self) -> &WlSurface {
        match self {
            Self::Lock(surface) => surface.wl_surface(),
            Self::Window(window) => window.wl_surface(),
        }
    }
}

/// One surface on screen. The swapchain comes first because it must be dropped before the
/// `wl_surface` it presents to.
struct View {
    swapchain: Option<OutputSurface>,
    role: Role,
    /// The output a lock surface belongs to.
    output: Option<WlOutput>,
    /// Name of that output, like `DP-1`.
    name: Option<String>,
    /// The widgets of other outputs are hidden in it.
    config: Config,
    /// Logical size; `None` until the first configure, before which nothing may be committed.
    size: Option<(u32, u32)>,
    scale: u32,
    /// A frame callback is outstanding, so the compositor does not want a new frame yet.
    frame_pending: bool,
    /// A frame callback was requested and has not fired; it may still wait for its commit.
    callback_requested: bool,
    needs_redraw: bool,
}

struct App {
    // Dropped first: the swapchains need the renderer and the connection.
    views: Vec<View>,
    renderer: Renderer,

    lock: Option<SessionLock>,
    /// Authentication finished before the compositor confirmed the lock.
    unlock_when_locked: bool,
    /// Taken when the session is locked.
    ready: Option<Ready>,
    /// Addresses of covers to load.
    covers: std::sync::mpsc::Sender<String>,
    /// Which output each image of the backdrop belongs to, if there are several.
    backdrop_outputs: Vec<String>,
    video: Option<Playback>,
    /// Of `video`, not shown yet. It plays on once this is taken.
    next_frame: Option<VideoFrame>,
    exit: Option<Result<()>>,

    mode: Mode,
    live: LiveTexts,
    /// By the name of the label.
    label_outputs: BTreeMap<String, String>,
    animation: Animation,
    config: Config,
    state: UiState,
    menu: Menu,
    /// Where the user is looking, judging by the pointer and the keyboard focus. The popover
    /// shows there and nowhere else.
    active_surface: Option<WlSurface>,
    /// Sessions to choose from; `launch` is the chosen one.
    launches: Vec<Launch>,
    launch: usize,
    presets: Vec<Preset>,
    saved: Saved,
    backdrop_requests: std::sync::mpsc::Sender<BackgroundConfig>,
    notices: channel::Sender<String>,
    layout_switcher: Option<LayoutSwitcher>,
    /// Names of the keyboard's layouts; `layout` is the active one.
    layouts: Vec<String>,
    layout: u32,
    requests: Requests,
    last_step: Instant,

    modifiers: Modifiers,
    keyboards: Vec<(WlSeat, WlKeyboard)>,
    pointers: Vec<(WlSeat, ThemedPointer)>,
    loop_handle: LoopHandle<'static, App>,
    compositor: CompositorState,
    outputs: OutputState,
    seats: SeatState,
    shm: Shm,
    registry: RegistryState,
    qh: QueueHandle<App>,
    conn: Connection,
}

impl App {
    // --- Authentication ---

    fn on_reply(&mut self, reply: Reply) {
        self.advance_animations();
        match reply {
            Reply::Step(step) => {
                let is_denial = matches!(step, AuthStep::Denied { .. });
                let action = self.state.apply(step);
                self.perform(action);
                if is_denial {
                    self.update_attempts();
                }
            }
            Reply::SessionStarted => {
                self.remember_login();
                self.exit = Some(Ok(()));
            }
            Reply::Failed(message) => self.state.fail(&message),
        }
        self.menu.select_user(self.state.chosen_user());
        self.redraw_all();
    }

    /// Tells the user how many wrong passwords are left, or how long none is accepted.
    fn update_attempts(&mut self) {
        // The greeter may not read what the system remembers about others.
        if self.mode == Mode::Lock
            && let Some(username) = self.state.username()
        {
            let action = self.state.set_attempts(faillock::attempts(username));
            self.perform(action);
        }
    }

    fn perform(&mut self, action: Option<Action>) {
        let request = match action {
            None => return,
            Some(Action::Begin(username)) => Request::Begin(username),
            Some(Action::Respond(response)) => Request::Respond(response),
            Some(Action::Cancel) => Request::Cancel,
            Some(Action::Finish) => return self.leave(),
        };
        self.request(request);
    }

    /// Animates the widgets away before finishing, if configured.
    fn leave(&mut self) {
        let duration = self.config.animation.leave();
        if duration.is_zero() {
            return self.finish();
        }
        // A timer, because frames stop while the monitor is off.
        let timer = self
            .loop_handle
            .insert_source(Timer::from_duration(duration), |_, _, app| {
                app.finish();
                TimeoutAction::Drop
            });
        match timer {
            Ok(_) => self.state.leave(),
            Err(error) => {
                log::error!("{error}; not animating");
                self.finish();
            }
        }
    }

    /// Reached solely through `Action::Finish`, so only after a successful authentication.
    fn finish(&mut self) {
        if self.mode == Mode::Lock {
            return self.unlock();
        }
        let launch = self.launches[self.launch].clone();
        self.request(Request::StartSession {
            command: launch.command,
            env: launch.env,
        });
    }

    fn request(&mut self, request: Request) {
        if self.requests.send(request).is_err() {
            self.state.fail("The authentication thread stopped");
        }
    }

    fn remember_login(&mut self) {
        self.saved.user = self.state.username().map(Into::into);
        let command = &self.launches[self.launch].command;
        self.saved.session = Override::new(command, &self.config.greeter.command);
        if let Err(error) = self.saved.store(self.mode) {
            log::warn!("cannot remember the login: {error}");
        }
    }

    /// The only place that unlocks. Reached solely through `Action::Finish`, which
    /// `UiState::apply` returns for nothing but `AuthStep::Authenticated`.
    fn unlock(&mut self) {
        match self.lock.take() {
            Some(lock) if lock.is_locked() => {
                lock.unlock();
                // `unlock_and_destroy` must reach the compositor before we disconnect, or it
                // would treat us as crashed and keep the session locked.
                self.exit = Some(
                    self.conn
                        .roundtrip()
                        .map(drop)
                        .context("the connection broke while unlocking"),
                );
            }
            pending => {
                self.lock = pending;
                self.unlock_when_locked = true;
            }
        }
    }

    // --- Surfaces ---

    /// Creates and drops a swapchain on a throwaway surface, so a broken GPU setup is reported
    /// instead of locking the session behind a blank screen.
    fn check_presentation(&mut self, qh: &QueueHandle<Self>) -> Result<()> {
        let surface = self.compositor.create_surface(qh);
        let (display, window) = raw_handles(&self.conn, &surface)?;
        // SAFETY: the swapchain is dropped at the end of this statement, before the surface.
        let result = unsafe { self.renderer.create_surface(display, window, 64, 64) }.map(drop);
        surface.destroy();
        result.context("cannot present to this compositor")
    }

    fn add_lock_surface(&mut self, qh: &QueueHandle<Self>, output: WlOutput) {
        let Some(lock) = &self.lock else { return };
        if self
            .views
            .iter()
            .any(|v| v.output.as_ref() == Some(&output))
        {
            return;
        }
        let scale = self
            .outputs
            .info(&output)
            .map_or(1, |info| info.scale_factor.max(1) as u32);
        let surface = self.compositor.create_surface(qh);
        let role = Role::Lock(lock.create_lock_surface(surface, &output, qh));
        self.views
            .push(View::new(role, Some(output), scale, self.config.clone()));
        self.assign_widgets();
    }

    /// Decides anew which output shows which widget.
    fn assign_widgets(&mut self) {
        for view in &mut self.views {
            let info = view.output.as_ref().and_then(|o| self.outputs.info(o));
            view.name = info.and_then(|info| info.name);
        }
        let connected: Vec<_> = self.views.iter().filter_map(|v| v.name.clone()).collect();
        for view in &mut self.views {
            let widgets = &self.config.widgets;
            view.config.widgets = widgets.on_monitor(view.name.as_deref(), &connected);
            view.needs_redraw = true;
        }
    }

    fn add_window(&mut self, qh: &QueueHandle<Self>, xdg_shell: &XdgShell) {
        let surface = self.compositor.create_surface(qh);
        let decorations = match self.mode {
            Mode::Preview(_) => WindowDecorations::RequestServer,
            _ => WindowDecorations::None,
        };
        let window = xdg_shell.create_window(surface, decorations, qh);
        window.set_app_id("mlock");
        window.set_title("mlock");
        if self.mode == Mode::Greeter {
            window.set_fullscreen(None);
        }
        window.commit();
        self.views.push(View::new(
            Role::Window(window),
            None,
            1,
            self.config.clone(),
        ));
    }

    fn view_index(&self, surface: &WlSurface) -> Option<usize> {
        self.views
            .iter()
            .position(|view| view.role.wl_surface() == surface)
    }

    fn configure(&mut self, qh: &QueueHandle<Self>, surface: &WlSurface, size: (u32, u32)) {
        if let Some(index) = self.view_index(surface) {
            self.views[index].size = Some(size);
            // The configure is only complete once a buffer of the new size is committed, so do
            // not wait for the outstanding frame callback.
            self.draw(qh, index);
        }
    }

    // --- Drawing ---

    fn advance_animations(&mut self) {
        let now = Instant::now();
        self.animation.step(now);
        let dt = (now - self.last_step).as_secs_f32();
        self.state.step(dt);
        self.menu.step(dt);
        self.live.music.step(dt);
        self.last_step = now;
    }

    /// Also loads the figlet fonts.
    fn check_fonts(&mut self) {
        let widgets = &self.config.widgets;
        let home = std::env::home_dir();
        let figlets = self.live.load_figlets(widgets, home.as_deref());
        let fonts = widgets
            .fonts()
            .into_iter()
            .filter_map(|(font, axes)| self.renderer.font_problem(font, axes));
        if let Some(problem) = figlets.into_iter().chain(fonts).next() {
            log::warn!("{problem}");
            self.state.notify(&problem);
        }
    }

    fn on_backdrop(&mut self, loaded: backdrop::Loaded) {
        if let Some(problem) = loaded.problem {
            self.state.notify(problem);
        }
        self.backdrop_outputs = loaded.outputs;
        self.video = loaded.video;
        self.next_frame = None;
        let mut is_shader = matches!(loaded.backdrop, Backdrop::Shader(_));
        // There is nothing to fade in without a backdrop.
        let mut dim = match loaded.backdrop {
            Backdrop::None => 1.0,
            _ => self.config.background.dim,
        };
        // On error the renderer draws the plain background.
        if let Err(error) = self.renderer.set_backdrop(loaded.backdrop) {
            log::error!("{error}; using the plain background");
            self.state.notify("The background cannot be shown");
            (is_shader, dim) = (false, 1.0);
            self.video = None;
        }
        self.animation.reveal(is_shader, dim, Instant::now());
        self.redraw_all();
    }

    /// Hands the next frame of the video to the renderer, unless nobody would see it: after a while
    /// without input, or while the monitors are off. Returns whether the views are outdated now.
    fn take_video_frame(&mut self) -> bool {
        let is_visible = |view: &View| view.size.is_some() && !view.frame_pending;
        if self.animation.is_paused(Instant::now()) || !self.views.iter().any(is_visible) {
            return false;
        }
        let (Some(video), Some(frame)) = (&self.video, self.next_frame.take()) else {
            return false;
        };
        self.renderer.update_video(&frame);
        // Fails if the video has stopped, and then this frame stays.
        drop(video.buffers.send(frame.planes));
        for view in &mut self.views {
            view.needs_redraw = true;
        }
        true
    }

    fn on_image(&mut self, image: LoadedImage) {
        match image {
            LoadedImage::Widget(name, picture) => {
                self.renderer.set_image(&image_key(&name), picture.as_ref());
            }
            LoadedImage::Cover(address, picture) => {
                let track = self.live.music.track();
                if track.is_none_or(|track| track.cover != address) {
                    return;
                }
                self.renderer.set_image(COVER, picture.as_ref());
                self.live.music.set_has_cover(picture.is_some());
            }
        }
        self.redraw_all();
    }

    fn on_track(&mut self, track: Option<mlock_core::music::Track>) {
        let old = self.live.music.track().map(|track| track.cover.clone());
        let new = track.as_ref().map(|track| track.cover.clone());
        // Otherwise the fade would skip the time since the last frame.
        self.advance_animations();
        if !self.live.music.set_track(track) {
            return;
        }
        if let Some(cover) = new.filter(|new| !new.is_empty() && old.as_ref() != Some(new))
            && self.covers.send(cover).is_err()
        {
            log::error!("cannot load covers any more");
        }
        self.redraw_all();
    }

    /// Marks every view as outdated; `flush_redraws` draws those the compositor is ready for.
    fn redraw_all(&mut self) {
        for view in &mut self.views {
            view.needs_redraw = true;
        }
        self.flush_redraws();
    }

    fn flush_redraws(&mut self) {
        let qh = self.qh.clone();
        for index in 0..self.views.len() {
            let view = &self.views[index];
            if view.needs_redraw && !view.frame_pending {
                self.draw(&qh, index);
            }
        }
    }

    fn draw(&mut self, qh: &QueueHandle<Self>, index: usize) {
        let view = &mut self.views[index];
        let Some((width, height)) = view.size else {
            return;
        };
        let (width, height) = (
            width.max(1).saturating_mul(view.scale),
            height.max(1).saturating_mul(view.scale),
        );
        view.needs_redraw = false;
        let shows_popover = self.active_surface.as_ref() == Some(view.role.wl_surface());
        let mut inputs = self.animation.inputs(self.state.typing_energy());
        let own_image = self
            .backdrop_outputs
            .iter()
            .position(|output| Some(output) == view.name.as_ref());
        inputs.image = own_image.unwrap_or(0);
        let scene = build_scene(
            &self.state,
            (&self.menu, shows_popover),
            &view.config,
            &self.live,
            inputs,
            width,
            height,
        );
        match view.present(qh, &self.conn, &mut self.renderer, &scene, width, height) {
            Ok(FrameOutcome::Presented) => view.frame_pending = true,
            // Retried by the next tick. A callback of an earlier frame may never come, for example
            // while the compositor waits for the new size, so do not wait for it.
            Ok(FrameOutcome::Skipped) => {
                view.frame_pending = false;
                view.needs_redraw = true;
            }
            // Keep running: typing the password blindly still unlocks, exiting never would.
            Err(error) => {
                log::error!("cannot draw: {error:#}");
                view.swapchain = None;
                view.frame_pending = false;
                view.needs_redraw = true;
            }
        }
    }

    fn on_tick(&mut self) {
        let was_locked_out = self.state.is_locked_out();
        if was_locked_out {
            self.update_attempts();
        }
        let widgets = &self.config.widgets;
        if self.live.refresh(widgets, &self.label_outputs) || was_locked_out {
            self.redraw_all();
        } else {
            self.flush_redraws();
        }
    }

    // --- Input ---

    /// Only Backspace repeats. A compositor hiccup delays key releases, and repeating text would
    /// then silently corrupt the password.
    fn on_repeat(&mut self, event: KeyEvent) {
        if event.keysym == Keysym::BackSpace {
            self.on_key(event);
        }
    }

    fn on_key(&mut self, mut event: KeyEvent) {
        self.animation.on_input(Instant::now());
        self.take_video_frame();
        self.advance_animations();
        self.hide_cursors();
        let mut text = event.utf8.take();
        if self.on_menu_key(event.keysym) {
            text.zeroize();
            self.redraw_all();
            return;
        }
        self.menu.clear_focus();
        let keys: &mut dyn Iterator<Item = Key> = match event.keysym {
            Keysym::Return | Keysym::KP_Enter | Keysym::ISO_Enter => {
                &mut std::iter::once(Key::Enter)
            }
            Keysym::Escape => &mut std::iter::once(Key::Escape),
            Keysym::BackSpace if self.modifiers.ctrl => &mut std::iter::once(Key::ClearLine),
            Keysym::BackSpace => &mut std::iter::once(Key::Backspace),
            Keysym::u | Keysym::U if self.modifiers.ctrl => &mut std::iter::once(Key::ClearLine),
            _ if self.modifiers.ctrl || self.modifiers.logo => &mut std::iter::empty(),
            _ => &mut text.as_deref().unwrap_or_default().chars().map(Key::Text),
        };
        let actions: Vec<_> = keys.filter_map(|key| self.state.on_key(key)).collect();
        if let Some(mut text) = text {
            text.zeroize();
        }
        for action in actions {
            self.perform(Some(action));
        }
        self.menu.select_user(self.state.chosen_user());
        self.redraw_all();
    }

    /// Handles the keys that belong to the popover. Everything else still reaches the password
    /// field, so typing blindly works no matter what is open.
    fn on_menu_key(&mut self, keysym: Keysym) -> bool {
        if self.modifiers.ctrl && keysym == Keysym::comma {
            self.toggle_menu();
            return true;
        }
        if !self.menu.is_open() {
            return false;
        }
        match keysym {
            Keysym::Escape => self.menu.close(),
            Keysym::Down | Keysym::Tab => self.menu.move_focus(true),
            Keysym::Up | Keysym::ISO_Left_Tab => self.menu.move_focus(false),
            Keysym::Return | Keysym::KP_Enter | Keysym::ISO_Enter if self.menu.has_focus() => {
                let choice = self.menu.activate_focused();
                self.choose(choice);
            }
            _ => return false,
        }
        true
    }

    fn toggle_menu(&mut self) {
        if self.active_surface.is_none() {
            self.active_surface = self.views.first().map(|v| v.role.wl_surface().clone());
        }
        self.menu.toggle();
    }

    fn choose(&mut self, choice: Option<Choice>) {
        let Some(choice) = choice else { return };
        log::info!("chose {choice:?}");
        let is_preview = matches!(self.mode, Mode::Preview(_));
        match choice {
            Choice::User(name) => {
                let action = self.state.select_user(&name);
                self.perform(action);
                self.menu.select_user(self.state.chosen_user());
            }
            Choice::Session(index) => {
                self.launch = index;
                self.menu.select(&choice);
            }
            Choice::Background(index) => {
                self.menu.select(&choice);
                let config = self.presets[index].config.clone();
                if self.backdrop_requests.send(config).is_err() {
                    self.state.notify("The background cannot be changed");
                }
                self.saved.background = Override::new(
                    &background_key(&self.presets[index].config),
                    &background_key(&self.config.background),
                );
                if let Err(error) = self.saved.store(self.mode) {
                    log::error!("cannot save the background: {error}");
                    self.state.notify("The background cannot be saved");
                }
            }
            // Stands in for real changes to the system.
            _ if is_preview => {}
            // The check mark follows once the compositor has switched.
            Choice::KeyboardLayout(group) => {
                if let Some(switcher) = self.layout_switcher {
                    switcher.switch(group, self.notices.clone());
                }
            }
            Choice::Power(action) => controls::power(action, self.notices.clone()),
        }
    }

    fn update_layouts(&mut self) {
        if self.layout_switcher.is_some() && self.mode.capabilities() == SessionCapabilities::LOCK {
            let section = controls::layout_section(&self.layouts, self.layout);
            self.menu.set_section(controls::LAYOUT_SECTION, section);
            self.redraw_all();
        }
    }

    // --- Pointer ---

    fn hide_cursors(&self) {
        for (_, pointer) in &self.pointers {
            // Fails if the pointer never entered, which is fine.
            let _ = pointer.hide_cursor();
        }
    }

    fn on_pointer(&mut self, pointer: &WlPointer, event: &PointerEvent) {
        let Some(index) = self.view_index(&event.surface) else {
            return;
        };
        let view = &self.views[index];
        let Some((width, height)) = view.size else {
            return;
        };
        let scale = view.scale;
        let size = (width.saturating_mul(scale), height.saturating_mul(scale));
        let point = (
            event.position.0 as f32 * scale as f32,
            event.position.1 as f32 * scale as f32,
        );
        let is_active = self.active_surface.as_ref() == Some(&event.surface);
        // Otherwise an animation started below would skip the time since the last frame.
        self.advance_animations();
        let config = &self.views[index].config;
        let target = self.menu.target_at(config, size, is_active, point);
        let button = (target == Target::Outside && !self.menu.is_open())
            .then(|| self.live.music.button_at(config, size, point))
            .flatten();
        let mut changed = false;
        match event.kind {
            PointerEventKind::Motion { .. } => {
                changed = self.menu.set_hover(target) | self.live.music.set_hover(button);
                self.show_cursor(pointer, target, button.is_some());
                // An open popover stays where it is until it is asked for elsewhere.
                if !self.menu.is_visible() {
                    self.active_surface = Some(event.surface.clone());
                }
            }
            PointerEventKind::Leave { .. } => {
                changed = self.menu.set_hover(Target::Outside) | self.live.music.set_hover(None);
            }
            PointerEventKind::Press {
                button: LEFT_BUTTON,
                ..
            } => {
                changed = true;
                match target {
                    Target::Gear if self.menu.is_open() && !is_active => {
                        self.active_surface = Some(event.surface.clone());
                    }
                    Target::Gear => {
                        self.active_surface = Some(event.surface.clone());
                        self.toggle_menu();
                    }
                    Target::Item(position) => {
                        let choice = self.menu.activate(position);
                        self.choose(choice);
                    }
                    Target::Panel => {}
                    Target::Outside => {
                        self.menu.close();
                        if let Some(button) = button {
                            self.control_music(button);
                        }
                    }
                }
            }
            PointerEventKind::Axis { vertical, .. }
                if vertical.absolute != 0.0
                    && matches!(target, Target::Item(_) | Target::Panel) =>
            {
                let down = vertical.absolute > 0.0;
                self.menu.scroll(config, size, point.1, down);
                let target = self.menu.target_at(config, size, is_active, point);
                self.menu.set_hover(target);
                changed = true;
            }
            _ => {}
        }
        if changed {
            self.redraw_all();
        }
    }

    fn control_music(&self, button: Button) {
        // The music is not a part of the preview's pretence, so this works there too.
        if let Some(track) = self.live.music.track() {
            music::control(button, &track.player, self.notices.clone());
        }
    }

    fn show_cursor(&self, pointer: &WlPointer, target: Target, is_on_button: bool) {
        let icon = match target {
            Target::Gear | Target::Item(_) => CursorIcon::Pointer,
            _ if is_on_button => CursorIcon::Pointer,
            Target::Panel | Target::Outside => CursorIcon::Default,
        };
        for (_, themed) in &self.pointers {
            if themed.pointer() == pointer
                && let Err(error) = themed.set_cursor(&self.conn, icon)
            {
                log::debug!("cannot show the cursor: {error}");
            }
        }
    }
}

impl View {
    fn new(role: Role, output: Option<WlOutput>, scale: u32, config: Config) -> Self {
        Self {
            swapchain: None,
            role,
            output,
            name: None,
            config,
            size: None,
            scale,
            frame_pending: false,
            callback_requested: false,
            needs_redraw: true,
        }
    }

    fn present(
        &mut self,
        qh: &QueueHandle<App>,
        conn: &Connection,
        renderer: &mut Renderer,
        scene: &mlock_core::Scene,
        width: u32,
        height: u32,
    ) -> Result<FrameOutcome> {
        let surface = self.role.wl_surface();
        let swapchain = match &mut self.swapchain {
            Some(swapchain) => {
                renderer.resize(swapchain, width, height);
                swapchain
            }
            empty => {
                let (display, window) = raw_handles(conn, surface)?;
                // SAFETY: `View` drops the swapchain before the surface, and `App` drops its
                // views before the connection.
                let swapchain = unsafe { renderer.create_surface(display, window, width, height) }?;
                empty.insert(swapchain)
            }
        };
        // Both requests take effect with the commit Vulkan makes when presenting.
        surface.set_buffer_scale(self.scale as i32);
        if !self.callback_requested {
            surface.frame(qh, FrameCallbackData(surface.clone()));
            self.callback_requested = true;
        }
        Ok(renderer.render(swapchain, scene)?)
    }
}

fn raw_handles(
    conn: &Connection,
    surface: &WlSurface,
) -> Result<(rwh::RawDisplayHandle, rwh::RawWindowHandle)> {
    let display = NonNull::new(conn.backend().display_ptr().cast());
    let window = NonNull::new(surface.id().as_ptr().cast());
    let (Some(display), Some(window)) = (display, window) else {
        bail!("the Wayland connection is closed");
    };
    Ok((
        rwh::WaylandDisplayHandle::new(display).into(),
        rwh::WaylandWindowHandle::new(window).into(),
    ))
}

impl SessionLockHandler for App {
    fn locked(&mut self, _: &Connection, _: &QueueHandle<Self>, _: SessionLock) {
        log::info!("session locked");
        if let Some(ready) = self.ready.take() {
            ready.tell();
        }
        if self.unlock_when_locked {
            self.unlock();
        }
    }

    fn finished(&mut self, _: &Connection, _: &QueueHandle<Self>, lock: SessionLock) {
        // Before `locked` this means the request was refused and dropping the lock destroys it,
        // as the protocol asks. An active lock is left alone: only a password unlocks.
        if !lock.is_locked() {
            self.lock = None;
            self.views.clear();
        }
        self.exit = Some(Err(anyhow!(
            "the compositor refused or ended the lock; is another lockscreen running?"
        )));
    }

    fn configure(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        surface: SessionLockSurface,
        configure: SessionLockSurfaceConfigure,
        _: u32,
    ) {
        self.configure(qh, surface.wl_surface(), configure.new_size);
    }
}

impl WindowHandler for App {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window) {
        self.exit = Some(match self.mode {
            Mode::Preview(_) => Ok(()),
            _ => Err(anyhow!("the greeter window was closed")),
        });
    }

    fn configure(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        window: &Window,
        configure: WindowConfigure,
        _: u32,
    ) {
        let (width, height) = configure.new_size;
        let size = (
            width.map_or(PREVIEW_SIZE.0, |v| v.get()),
            height.map_or(PREVIEW_SIZE.1, |v| v.get()),
        );
        self.configure(qh, window.wl_surface(), size);
    }
}

impl CompositorHandler for App {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        surface: &WlSurface,
        factor: i32,
    ) {
        if let Some(index) = self.view_index(surface) {
            self.views[index].scale = factor.max(1) as u32;
            self.draw(qh, index);
        }
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: Transform,
    ) {
    }

    fn frame(&mut self, _: &Connection, qh: &QueueHandle<Self>, surface: &WlSurface, _: u32) {
        let Some(index) = self.view_index(surface) else {
            return;
        };
        self.views[index].frame_pending = false;
        self.views[index].callback_requested = false;
        let has_new_frame = self.take_video_frame();
        // Checked before stepping, so the settled end of an animation is drawn too.
        let entrance = self.config.widgets.entrance_end() as f32 / 1000.0;
        let animating = self.state.is_animating()
            || (self.config.animation.speed > 0.0
                && self.state.age() * self.config.animation.speed < entrance)
            || self.menu.is_animating()
            || self.live.music.is_animating()
            || self.animation.is_running(Instant::now());
        if animating {
            self.advance_animations();
            // An output that is off now must catch up when it wakes, even if everything has
            // settled by then.
            for view in &mut self.views {
                view.needs_redraw = true;
            }
        }
        if animating || self.views[index].needs_redraw {
            self.draw(qh, index);
        }
        if has_new_frame {
            self.flush_redraws();
        }
    }

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: &WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: &WlOutput,
    ) {
    }
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }

    fn new_output(&mut self, _: &Connection, qh: &QueueHandle<Self>, output: WlOutput) {
        self.add_lock_surface(qh, output);
    }

    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {
        self.assign_widgets();
        self.flush_redraws();
    }

    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, output: WlOutput) {
        self.views.retain(|v| v.output.as_ref() != Some(&output));
        self.assign_widgets();
        self.flush_redraws();
        let active = self.active_surface.take();
        self.active_surface = active.filter(|surface| self.view_index(surface).is_some());
        if self.active_surface.is_none() {
            self.menu.close();
            self.redraw_all();
        }
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }

    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlSeat) {}

    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: WlSeat,
        capability: Capability,
    ) {
        match capability {
            Capability::Keyboard if !self.keyboards.iter().any(|(s, _)| *s == seat) => {
                let keyboard = self.seats.get_keyboard_with_repeat(
                    qh,
                    &seat,
                    None,
                    self.loop_handle.clone(),
                    Box::new(|app, _, event| app.on_repeat(event)),
                );
                match keyboard {
                    Ok(keyboard) => self.keyboards.push((seat, keyboard)),
                    Err(error) => log::error!("cannot use the keyboard: {error}"),
                }
            }
            Capability::Pointer if !self.pointers.iter().any(|(s, _)| *s == seat) => {
                let cursor = self.compositor.create_surface(qh);
                let theme = ThemeSpec::System;
                let shm = self.shm.wl_shm();
                match self
                    .seats
                    .get_pointer_with_theme::<Self, ()>(qh, &seat, shm, cursor, theme)
                {
                    Ok(pointer) => self.pointers.push((seat, pointer)),
                    Err(error) => log::warn!("cannot use the pointer: {error}"),
                }
            }
            _ => {}
        }
    }

    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        seat: WlSeat,
        capability: Capability,
    ) {
        match capability {
            Capability::Keyboard => self.keyboards.retain(|(s, keyboard)| {
                if *s == seat {
                    keyboard.release();
                }
                *s != seat
            }),
            // Dropping releases it.
            Capability::Pointer => self.pointers.retain(|(s, _)| *s != seat),
            _ => {}
        }
    }

    fn remove_seat(&mut self, conn: &Connection, qh: &QueueHandle<Self>, seat: WlSeat) {
        for capability in [Capability::Keyboard, Capability::Pointer] {
            self.remove_capability(conn, qh, seat.clone(), capability);
        }
    }
}

impl KeyboardHandler for App {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        surface: &WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
        if !self.menu.is_visible() {
            self.active_surface = Some(surface.clone());
        }
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        _: &WlSurface,
        _: u32,
    ) {
    }

    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.on_key(event);
    }

    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.on_repeat(event);
    }

    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        _: u32,
        _: KeyEvent,
    ) {
    }

    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        _: u32,
        modifiers: Modifiers,
        _: RawModifiers,
        layout: u32,
    ) {
        self.modifiers = modifiers;
        if self.layout != layout {
            self.layout = layout;
            self.update_layouts();
        }
        if self.state.set_caps_lock(modifiers.caps_lock) {
            self.redraw_all();
        }
    }

    fn update_keymap(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        keymap: Keymap<'_>,
    ) {
        if self.layout_switcher.is_some() {
            self.layouts = controls::layout_names(keymap.as_string());
            self.update_layouts();
        }
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl PointerHandler for App {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        pointer: &WlPointer,
        events: &[PointerEvent],
    ) {
        if self.animation.on_input(Instant::now()) {
            self.redraw_all();
        }
        if self.take_video_frame() {
            self.flush_redraws();
        }
        for event in events {
            // Out of the way until the pointer moves.
            if let PointerEventKind::Enter { serial } = event.kind {
                pointer.set_cursor(serial, None, 0, 0);
            }
            self.on_pointer(pointer, event);
        }
    }
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

delegate_registry!(App);
delegate_dispatch2!(App);
