//! Takes a picture of every output before the screen is locked.

use std::{
    fs::File,
    io::Read,
    os::fd::{AsFd, FromRawFd},
    sync::mpsc,
    thread,
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use mlock_render::wallpaper::Picture;
use smithay_client_toolkit::reexports::{
    client::{
        Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop,
        globals::{GlobalListContents, registry_queue_init},
        protocol::{
            wl_buffer::WlBuffer,
            wl_output::{self, Transform, WlOutput},
            wl_registry::{self, WlRegistry},
            wl_shm::{Format, WlShm},
            wl_shm_pool::WlShmPool,
        },
    },
    protocols_wlr::screencopy::v1::client::{
        zwlr_screencopy_frame_v1::{self, Flags, ZwlrScreencopyFrameV1},
        zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
    },
};

/// Locking does not wait longer than this for the pictures.
const TIMEOUT: Duration = Duration::from_millis(700);
/// No output is larger than that.
const MAX_SIDE: u32 = 16384;

#[derive(Clone)]
pub struct Capture {
    /// Name of the output, like `DP-1`.
    pub output: String,
    pub picture: Picture,
}

/// Returns nothing if the compositor cannot do it, or takes too long.
pub fn desktop() -> Vec<Capture> {
    let (sender, receiver) = mpsc::channel();
    // With a connection of its own, so that a compositor that never answers cannot hold up the lock.
    let thread = thread::Builder::new()
        .name("capture".into())
        .spawn(move || drop(sender.send(capture())));
    let result = match thread {
        Ok(_) => receiver
            .recv_timeout(TIMEOUT)
            .context("the compositor took too long")
            .flatten(),
        Err(error) => Err(error.into()),
    };
    result.unwrap_or_else(|error| {
        log::warn!("cannot capture the desktop: {error:#}");
        Vec::new()
    })
}

fn capture() -> Result<Vec<Capture>> {
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<Client>(&conn)?;
    let qh = queue.handle();
    let shm: WlShm = globals.bind(&qh, 1..=1, ())?;
    let manager: ZwlrScreencopyManagerV1 = globals
        .bind(&qh, 1..=3, ())
        .context("it does not support wlr-screencopy")?;
    let mut client = Client {
        shm,
        has_buffer_done: manager.version() >= 3,
        is_upright: globals
            .contents()
            .with_list(|list| list.iter().any(|g| g.interface.starts_with("hyprland_"))),
        shots: Vec::new(),
    };
    let outputs: Vec<WlOutput> = globals.contents().with_list(|list| {
        list.iter()
            .filter(|global| global.interface == WlOutput::interface().name)
            .enumerate()
            .map(|(index, global)| {
                let version = global.version.min(4);
                globals.registry().bind(global.name, version, &qh, index)
            })
            .collect()
    });
    client.shots.resize_with(outputs.len(), Shot::default);
    for (index, output) in outputs.iter().enumerate() {
        manager.capture_output(0, output, &qh, index);
    }
    while client.shots.iter().any(|shot| shot.result.is_none()) {
        queue.blocking_dispatch(&mut client)?;
    }
    let is_upright = client.is_upright;
    let captures: Vec<_> = client
        .shots
        .into_iter()
        .filter_map(|shot| {
            let picture = shot.picture().inspect_err(|error| log::warn!("{error:#}"));
            let transform = shot.transform.filter(|_| !is_upright);
            Some(Capture {
                picture: upright(picture.ok()?, transform.unwrap_or(Transform::Normal)),
                output: shot.name,
            })
        })
        .collect();
    ensure!(!captures.is_empty(), "no output could be captured");
    Ok(captures)
}

struct Client {
    shm: WlShm,
    /// Whether the end of the list of buffer types is announced.
    has_buffer_done: bool,
    /// Hyprland undoes the transform of the output by itself, unlike the others.
    is_upright: bool,
    /// One for each output.
    shots: Vec<Shot>,
}

#[derive(Default)]
struct Shot {
    name: String,
    transform: Option<Transform>,
    layout: Option<Layout>,
    memory: Option<File>,
    is_upside_down: bool,
    /// Whether it worked, once that is known.
    result: Option<bool>,
}

#[derive(Clone, Copy)]
struct Layout {
    format: Format,
    width: u32,
    height: u32,
    stride: u32,
}

impl Shot {
    fn copy(&mut self, shm: &WlShm, frame: &ZwlrScreencopyFrameV1, qh: &QueueHandle<Client>) {
        match self.create_buffer(shm, qh) {
            Ok(buffer) => {
                frame.copy(&buffer);
                buffer.destroy();
            }
            Err(error) => {
                log::warn!("{error:#}");
                self.result = Some(false);
            }
        }
    }

    fn create_buffer(&mut self, shm: &WlShm, qh: &QueueHandle<Client>) -> Result<WlBuffer> {
        let layout = self.layout.context("no usable pixel format")?;
        let Layout {
            width,
            height,
            stride,
            ..
        } = layout;
        ensure!(
            (1..=MAX_SIDE).contains(&width)
                && (1..=MAX_SIDE).contains(&height)
                && (width * 4..=MAX_SIDE * 8).contains(&stride),
            "unusable size {width}x{height}"
        );
        let size = i32::try_from(u64::from(stride) * u64::from(height))?;
        // SAFETY: the name is a valid C string, and the new descriptor belongs to nobody else.
        let memory = unsafe {
            let fd = libc::memfd_create(c"mlock-capture".as_ptr(), libc::MFD_CLOEXEC);
            ensure!(fd >= 0, "{}", std::io::Error::last_os_error());
            File::from_raw_fd(fd)
        };
        memory.set_len(size as u64)?;
        let pool = shm.create_pool(memory.as_fd(), size, qh, ());
        let (width, height, stride) = (width as i32, height as i32, stride as i32);
        let buffer = pool.create_buffer(0, width, height, stride, layout.format, qh, ());
        pool.destroy();
        self.memory = Some(memory);
        Ok(buffer)
    }

    fn picture(&self) -> Result<Picture> {
        ensure!(self.result == Some(true), "{} was not captured", self.name);
        let (layout, mut memory) = self.layout.zip(self.memory.as_ref()).context("no buffer")?;
        let mut bytes = Vec::new();
        memory.read_to_end(&mut bytes)?;
        let is_bgr = matches!(layout.format, Format::Xrgb8888 | Format::Argb8888);
        let mut rows: Vec<_> = bytes
            .chunks_exact(layout.stride as usize)
            .take(layout.height as usize)
            .map(|row| &row[..layout.width as usize * 4])
            .collect();
        if self.is_upside_down {
            rows.reverse();
        }
        let mut rgba = rows.concat();
        for pixel in rgba.as_chunks_mut::<4>().0 {
            if is_bgr {
                pixel.swap(0, 2);
            }
            pixel[3] = 255;
        }
        Ok(Picture {
            rgba,
            width: layout.width,
            height: layout.height,
        })
    }
}

/// Undoes the transform of an output: pictures are taken the way its panel is mounted.
fn upright(picture: Picture, transform: Transform) -> Picture {
    let (quarters, is_flipped) = match transform {
        Transform::_90 => (1, false),
        Transform::_180 => (2, false),
        Transform::_270 => (3, false),
        Transform::Flipped => (0, true),
        Transform::Flipped90 => (1, true),
        Transform::Flipped180 => (2, true),
        Transform::Flipped270 => (3, true),
        _ => return picture,
    };
    let (width, height) = if quarters % 2 == 1 {
        (picture.height, picture.width)
    } else {
        (picture.width, picture.height)
    };
    let pixels = picture.rgba.as_chunks::<4>().0;
    let mut rgba = Vec::with_capacity(picture.rgba.len());
    for y in 0..height {
        for x in 0..width {
            let x = if is_flipped { width - 1 - x } else { x };
            let (from_x, from_y) = match quarters {
                1 => (height - 1 - y, x),
                2 => (width - 1 - x, height - 1 - y),
                3 => (y, width - 1 - x),
                _ => (x, y),
            };
            rgba.extend(pixels[from_y as usize * picture.width as usize + from_x as usize]);
        }
    }
    Picture {
        rgba,
        width,
        height,
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, usize> for Client {
    fn event(
        client: &mut Self,
        frame: &ZwlrScreencopyFrameV1,
        event: zwlr_screencopy_frame_v1::Event,
        index: &usize,
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        use zwlr_screencopy_frame_v1::Event;
        let shot = &mut client.shots[*index];
        match event {
            Event::Buffer {
                format: WEnum::Value(format),
                width,
                height,
                stride,
            } => {
                let is_known = matches!(
                    format,
                    Format::Xrgb8888 | Format::Argb8888 | Format::Xbgr8888 | Format::Abgr8888
                );
                if is_known && shot.layout.is_none() {
                    shot.layout = Some(Layout {
                        format,
                        width,
                        height,
                        stride,
                    });
                }
                if !client.has_buffer_done {
                    shot.copy(&client.shm, frame, qh);
                }
            }
            Event::BufferDone => shot.copy(&client.shm, frame, qh),
            Event::Flags {
                flags: WEnum::Value(flags),
            } => shot.is_upside_down = flags.contains(Flags::YInvert),
            Event::Ready { .. } => shot.result = Some(true),
            Event::Failed => shot.result = Some(false),
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, usize> for Client {
    fn event(
        client: &mut Self,
        _: &WlOutput,
        event: wl_output::Event,
        index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let shot = &mut client.shots[*index];
        match event {
            wl_output::Event::Name { name } => shot.name = name,
            wl_output::Event::Geometry { transform, .. } => {
                shot.transform = transform.into_result().ok();
            }
            _ => {}
        }
    }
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

delegate_noop!(Client: ZwlrScreencopyManagerV1);
delegate_noop!(Client: WlShmPool);
delegate_noop!(Client: ignore WlShm);
delegate_noop!(Client: ignore WlBuffer);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_pictures_upright() {
        // `ab` over `cd` over `ef`, one byte repeated for each pixel.
        let picture = |text: &str, width, height| Picture {
            rgba: text.bytes().flat_map(|byte| [byte; 4]).collect(),
            width,
            height,
        };
        for (transform, expected, width) in [
            (Transform::Normal, "abcdef", 2),
            (Transform::_180, "fedcba", 2),
            (Transform::Flipped, "badcfe", 2),
            (Transform::Flipped180, "efcdab", 2),
        ] {
            let turned = upright(picture("abcdef", 2, 3), transform);
            assert_eq!(turned.rgba, picture(expected, 2, 3).rgba, "{transform:?}");
            assert_eq!(turned.width, width);
        }
        for transform in [Transform::_90, Transform::_270, Transform::Flipped90] {
            let turned = upright(picture("abcdef", 2, 3), transform);
            assert_eq!((turned.width, turned.height), (3, 2));
        }
    }
}
