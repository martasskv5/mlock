//! Loads the pictures of the image widgets and the covers of songs off the UI thread.

use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, SystemTime},
};

use anyhow::{Context, Result, bail, ensure};
use mlock_core::widgets::{Image, Widgets};
use mlock_render::wallpaper::{Picture, decode_cover};
use smithay_client_toolkit::reexports::calloop::channel::Sender;

use crate::labels::{self, RETRY, TIMEOUT};

const MAX_BYTES: u64 = 32 << 20;
/// Pictures are loaded larger than on a 1080p output, so that they stay sharp on others.
const OVERSIZE: f32 = 2.0;
const MAX_SIDE: f32 = 2048.0;

pub enum Loaded {
    /// By the name of the widget; `None` if there is nothing to show any more.
    Widget(String, Option<Picture>),
    /// By its address; `None` if it cannot be loaded.
    Cover(String, Option<Picture>),
}

/// Keeps loading the pictures of the image widgets, each in a thread of its own.
pub fn spawn(widgets: &Widgets, loaded: &Sender<Loaded>) -> Result<()> {
    for (name, image) in &widgets.images {
        if !image.visible {
            continue;
        }
        let (name, image, loaded) = (name.clone(), image.clone(), loaded.clone());
        let unit = widgets.scale * image.scale;
        let size = (pixels(image.width * unit), pixels(image.height * unit));
        thread::Builder::new()
            .name("image".into())
            .spawn(move || keep_loading(&name, &image, size, &loaded))?;
    }
    Ok(())
}

fn pixels(length: f32) -> u32 {
    (length * OVERSIZE).clamp(1.0, MAX_SIDE).round() as u32
}

fn keep_loading(name: &str, image: &Image, (width, height): (u32, u32), loaded: &Sender<Loaded>) {
    let mut last: Option<(PathBuf, Option<SystemTime>)> = None;
    loop {
        let path = if image.command.is_empty() {
            Ok(image.path.clone())
        } else {
            labels::output(&image.command, TIMEOUT)
                .map(|text| text.lines().next().unwrap_or_default().trim().into())
        };
        let result = path.and_then(|path: PathBuf| {
            if path.as_os_str().is_empty() {
                // Nothing to show right now.
                return Ok(last.take().map(|_| None));
            }
            let time = fs::metadata(&path).and_then(|data| data.modified()).ok();
            let version = Some((path, time));
            if last == version {
                return Ok(None);
            }
            last = version;
            let (path, _) = last.as_ref().context("just set")?;
            let picture = decode_cover(&read(path)?, width, height)
                .with_context(|| path.display().to_string())?;
            Ok(Some(Some(picture)))
        });
        let has_failed = result.is_err();
        let change = result.unwrap_or_else(|error| {
            log::warn!("image `{name}`: {error:#}");
            None
        });
        if let Some(picture) = change
            && loaded
                .send(Loaded::Widget(name.to_owned(), picture))
                .is_err()
        {
            return;
        }
        let interval = Duration::from_secs(image.interval.into());
        thread::sleep(match (image.command.is_empty(), interval.is_zero()) {
            (true, _) => return,
            (false, true) if has_failed => RETRY,
            (false, true) => return,
            (false, false) => interval,
        });
    }
}

/// Only regular files, because a pipe could block for ever.
fn read(path: &Path) -> Result<Vec<u8>> {
    let context = || path.display().to_string();
    ensure!(
        fs::metadata(path).with_context(context)?.is_file(),
        "{} is not a file",
        path.display()
    );
    read_all(File::open(path).with_context(context)?)
}

fn read_all(source: impl Read) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    source.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= MAX_BYTES, "it is too large");
    Ok(bytes)
}

/// Answers each address with its picture, `side` authored pixels large. Skips outdated addresses.
pub fn spawn_covers(side: f32, loaded: Sender<Loaded>) -> Result<mpsc::Sender<String>> {
    let (addresses, addresses_rx) = mpsc::channel::<String>();
    let side = pixels(side);
    thread::Builder::new()
        .name("covers".into())
        .spawn(move || {
            while let Ok(address) = addresses_rx.recv() {
                let address = addresses_rx.try_iter().last().unwrap_or(address);
                let picture = fetch(&address)
                    .and_then(|bytes| Ok(decode_cover(&bytes, side, side)?))
                    .inspect_err(|error| log::warn!("cannot show the cover: {error:#}"));
                if loaded.send(Loaded::Cover(address, picture.ok())).is_err() {
                    return;
                }
            }
        })?;
    Ok(addresses)
}

/// Players choose the address, so it may be anything.
fn fetch(address: &str) -> Result<Vec<u8>> {
    if let Some(path) = address.strip_prefix("file://") {
        return read(Path::new(&percent_decode(path)));
    }
    if !address.starts_with("https://") && !address.starts_with("http://") {
        bail!("unknown kind of address");
    }
    let mut child = Command::new("curl")
        .args(["--silent", "--fail", "--location", "--max-time", "10"])
        .args(["--proto", "=http,https", "--proto-redir", "=http,https"])
        .args(["--url", address])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("curl")?;
    let output = child.stdout.take().context("no output")?;
    // Dropping the output ends curl if it sends too much.
    let bytes = read_all(output);
    let status = child.wait()?;
    let bytes = bytes?;
    ensure!(status.success(), "curl: {status}");
    Ok(bytes)
}

fn percent_decode(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [first, tail @ ..] = rest {
        let escaped = (*first == b'%')
            .then(|| std::str::from_utf8(tail.get(..2)?).ok())
            .flatten()
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        bytes.push(escaped.unwrap_or(*first));
        rest = if escaped.is_some() { &tail[2..] } else { tail };
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_addresses() {
        assert_eq!(percent_decode("/a%20b/%C3%A9.png"), "/a b/é.png");
        assert_eq!(percent_decode("100%/%zz%4"), "100%/%zz%4");
    }

    #[test]
    fn refuses_what_is_no_file() {
        assert!(read(Path::new("/dev/zero")).is_err());
        assert!(read(Path::new("/")).is_err());
        for address in ["", "/etc/passwd", "ftp://a/b", "-o/tmp/x", "data:,x"] {
            assert!(fetch(address).is_err(), "{address}");
        }
        assert!(
            fetch(concat!(
                "file://",
                env!("CARGO_MANIFEST_DIR"),
                "/Cargo%2Etoml"
            ))
            .is_ok()
        );
    }
}
