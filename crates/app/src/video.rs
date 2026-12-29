//! Plays a background video with `ffmpeg`, which hands over plain pictures through a pipe.
//!
//! A picture is only read once there is a buffer for it, and `ffmpeg` waits while the pipe is full. So
//! everything stands still, at no cost, as long as the user interface keeps the buffers.

use std::{
    ffi::OsString,
    io::{self, Read},
    os::{fd::AsRawFd, unix::process::CommandExt},
    path::Path,
    process::{Child, ChildStdout, Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail, ensure};
use mlock_render::{VideoFrame, wallpaper};
use smithay_client_toolkit::reexports::calloop::channel;

/// One is shown while the next is read.
const BUFFERS: usize = 2;
/// Tells a missing program from a broken video.
pub const NO_FFMPEG: &str = "The video needs ffmpeg";
/// A driver can hang without an error, and then the CPU has to take over. Longer than a graphics card
/// that was asleep needs for the first picture.
const GPU_PATIENCE: Duration = Duration::from_secs(5);
/// Of a header line; real ones have about 80.
const MAX_LINE: usize = 256;

/// A frame, and which video it belongs to.
pub type Frame = (u64, VideoFrame);

/// A playing video, which ends when this is dropped.
pub struct Playback {
    pub id: u64,
    /// Asks for the next frame, to be written into this buffer.
    pub buffers: mpsc::Sender<Vec<u8>>,
}

/// Starts the video and returns its first frame; the others go to `frames`, each when it is due.
/// Must be called from a thread that lives as long as the video may play.
pub fn play(
    path: &Path,
    blur: f32,
    use_gpu: bool,
    frames: channel::Sender<Frame>,
) -> Result<(VideoFrame, Playback)> {
    // Anything else could block forever.
    ensure!(path.metadata()?.is_file(), "not a file");
    let properties = probe(path);
    let gpu = if use_gpu { Decoder::gpu() } else { None };
    let commands = gpu
        .into_iter()
        .chain([Decoder::Cpu])
        .map(|decoder| Attempt {
            command: ffmpeg(path, blur, properties, decoder),
            patience: (decoder != Decoder::Cpu).then_some(GPU_PATIENCE),
        })
        .collect();
    play_output_of(commands, frames)
}

/// One way to play the video.
struct Attempt {
    command: Command,
    /// How long to wait for more output before giving up; forever if not set.
    patience: Option<Duration>,
}

/// Runs the first command that gives pictures, and the ones after it if it stops.
fn play_output_of(
    commands: Vec<Attempt>,
    frames: channel::Sender<Frame>,
) -> Result<(VideoFrame, Playback)> {
    static NEXT_ID: AtomicU64 = AtomicU64::new(0);
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let mut commands = commands.into_iter();
    let (mut stream, first) = open_next(&mut commands)?;
    let (buffers, empty) = mpsc::channel::<Vec<u8>>();
    for _ in 0..BUFFERS {
        buffers.send(Vec::new())?;
    }
    thread::Builder::new().name("video".into()).spawn(move || {
        let mut due = Instant::now();
        for buffer in empty {
            let size = (stream.width, stream.height);
            let next = stream.read(buffer).or_else(|error| {
                // The driver may give up, for example during sleep. This starts from the beginning.
                log::warn!("the video has stopped: {error:#}");
                // Frees its memory before the next one takes some.
                stream.stop();
                let frame;
                (stream, frame) = open_next(&mut commands)?;
                ensure!(size == (stream.width, stream.height), "another size");
                Ok(frame)
            });
            let frame = match next {
                Ok(frame) => frame,
                Err(error) => {
                    // The last frame stays.
                    log::error!("the video cannot go on: {error:#}");
                    return;
                }
            };
            // Not faster to make up for a pause.
            due = (due + stream.interval).max(Instant::now());
            thread::sleep(due.saturating_duration_since(Instant::now()));
            if frames.send((id, frame)).is_err() {
                return;
            }
        }
    })?;
    Ok((first, Playback { id, buffers }))
}

/// Skips the commands that give no picture. The error is that of the last one.
fn open_next(commands: &mut impl Iterator<Item = Attempt>) -> Result<(Stream, VideoFrame)> {
    let mut problem = anyhow!("nothing left to try");
    for command in commands {
        let opened = Stream::open(command).and_then(|mut stream| {
            let first = stream.read(Vec::new())?;
            Ok((stream, first))
        });
        match opened {
            Ok(opened) => return Ok(opened),
            Err(error) => {
                log::debug!("no picture: {error:#}");
                problem = error;
            }
        }
    }
    Err(problem)
}

/// What decodes the video and makes it smaller.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Decoder {
    Cpu,
    /// NVIDIA.
    Cuda,
    /// AMD and Intel.
    Vaapi,
}

impl Decoder {
    /// The one that fits the graphics card, if any. It may still not know the format of the video.
    fn gpu() -> Option<Self> {
        // First, because VA-API on NVIDIA is slower than the CPU.
        if Path::new("/dev/nvidia0").exists() {
            Some(Self::Cuda)
        } else if Path::new("/dev/dri/renderD128").exists() {
            Some(Self::Vaapi)
        } else {
            None
        }
    }
}

/// What has to be known before playing a video.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Properties {
    height: u32,
    /// Whether the file says how its colours are encoded.
    has_colour_space: bool,
}

/// Guesses if `ffprobe` cannot tell; `ffmpeg` reports what is wrong with the file.
fn probe(path: &Path) -> Properties {
    let output = Command::new("ffprobe")
        .args(["-v", "quiet", "-protocol_whitelist", "file"])
        .args(["-select_streams", "v:0", "-of", "default=nw=1"])
        .args(["-show_entries", "stream=height,color_space", "-i"])
        .arg(as_input(path))
        .stdin(Stdio::null())
        .output();
    let text = output.map_or_else(
        |_| String::new(),
        |output| String::from_utf8_lossy(&output.stdout).into_owned(),
    );
    let field = |name| {
        text.lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
    };
    Properties {
        height: field("height")
            .and_then(|h| h.parse().ok())
            .unwrap_or(wallpaper::HEIGHT),
        has_colour_space: field("color_space")
            .is_some_and(|c| !matches!(c, "unknown" | "reserved")),
    }
}

/// Keeps `ffmpeg` from taking a part of the name for a protocol.
fn as_input(path: &Path) -> OsString {
    let mut input = OsString::from("file:");
    input.push(path);
    input
}

fn ffmpeg(path: &Path, blur: f32, properties: Properties, decoder: Decoder) -> Command {
    // By convention, where the file says nothing.
    let matrix = match properties {
        Properties {
            has_colour_space: true,
            ..
        } => "auto",
        Properties { height: 720.., .. } => "bt709",
        _ => "bt601",
    };
    // Passes on most videos as they are, because every conversion costs more than decoding.
    // Never larger than the video or the screen. `sar` is for pixels that are not square.
    let scale = "min(1,max(1920/(iw*sar),1080/ih))";
    let (width, height) = (wallpaper::WIDTH, wallpaper::HEIGHT);
    // The GPU does the same first, so that the following has nothing left to scale. Fails if the video
    // did not get to the GPU because that cannot decode it.
    let on_gpu = |name: &str, format: &str| {
        format!(
            "scale_{name}=w='trunc(iw*{scale}/2)*2':h='trunc(ih*{scale}/2)*2':format={format},\
            hwdownload,format={format},"
        )
    };
    let (hwaccel, mut filter) = match decoder {
        Decoder::Cpu => (None, String::new()),
        Decoder::Cuda => (Some("cuda"), on_gpu("cuda", "yuv420p")),
        Decoder::Vaapi => (Some("vaapi"), on_gpu("vaapi", "nv12")),
    };
    filter += &format!(
        "scale=w='trunc(iw*sar*{scale}/2)*2':h='trunc(ih*{scale}/2)*2'\
        :in_color_matrix={matrix}:out_color_matrix=bt709:out_range=tv,setsar=1,\
        crop=w='min(iw,{width})':h='min(ih,{height})'"
    );
    // Like for a wallpaper.
    let sigma = blur / 2.0;
    if sigma > 0.0 {
        // Blurring a small picture takes less time and looks the same.
        let shrink = (sigma / 3.0).clamp(1.0, 8.0);
        let sigma = sigma / shrink;
        filter += &format!(
            ",scale=w='max(2,trunc(iw/{shrink}/2)*2)':h='max(2,trunc(ih/{shrink}/2)*2)':flags=area,\
            gblur=sigma={sigma}"
        );
    }
    filter += ",fps='min(source_fps,60)',format=yuv420p";

    // Each takes memory, and one is enough for most.
    let threads = if decoder == Decoder::Cpu && properties.height > wallpaper::HEIGHT {
        "4"
    } else {
        "1"
    };
    let mut command = Command::new("ffmpeg");
    command
        // Failing on the GPU is nothing to report.
        .args([
            "-nostdin",
            "-v",
            if hwaccel.is_some() { "quiet" } else { "error" },
        ])
        // A playlist must not make it open connections.
        .args(["-protocol_whitelist", "file"]);
    if let Some(name) = hwaccel {
        command.args(["-hwaccel", name, "-hwaccel_output_format", name]);
    }
    command
        .args(["-threads", threads, "-stream_loop", "-1", "-i"])
        .arg(as_input(path))
        .args(["-map", "0:v:0", "-filter_threads", "1", "-vf", &filter])
        .args(["-f", "yuv4mpegpipe", "-"]);
    command
}

/// Pictures in the YUV4MPEG2 format.
struct Stream {
    /// Set until stopped.
    child: Option<Child>,
    output: Output,
    width: u32,
    height: u32,
    interval: Duration,
}

impl Stream {
    fn open(attempt: Attempt) -> Result<Self> {
        let Attempt {
            mut command,
            patience,
        } = attempt;
        command.stdin(Stdio::null()).stdout(Stdio::piped());
        // SAFETY: plain syscall without pointers.
        unsafe {
            command.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            });
        }
        let mut child = command.spawn().context(NO_FFMPEG)?;
        let pipe = child.stdout.take().context("no output")?;
        let mut stream = Self {
            child: Some(child),
            output: Output { pipe, patience },
            width: 0,
            height: 0,
            interval: Duration::ZERO,
        };
        let header = read_line(&mut stream.output)?;
        (stream.width, stream.height, stream.interval) = parse_header(&header)?;
        Ok(stream)
    }

    /// Reads the next picture into `planes`.
    fn read(&mut self, mut planes: Vec<u8>) -> Result<VideoFrame> {
        let line = read_line(&mut self.output)?;
        ensure!(line.starts_with("FRAME"), "unexpected `{line}`");
        planes.resize(VideoFrame::len(self.width, self.height), 0);
        self.output.read_exact(&mut planes)?;
        Ok(VideoFrame {
            planes,
            width: self.width,
            height: self.height,
        })
    }
}

impl Stream {
    /// Nothing can be read after this.
    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            drop(child.kill());
            // One that hangs in the driver may never end, and must not hold up the next.
            drop(thread::Builder::new().spawn(move || child.wait()));
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.stop();
    }
}

/// A pipe that gives up if nothing comes.
struct Output {
    pipe: ChildStdout,
    patience: Option<Duration>,
}

impl Read for Output {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if let Some(patience) = self.patience {
            let mut poll = libc::pollfd {
                fd: self.pipe.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            let timeout = patience.as_millis().try_into().unwrap_or(libc::c_int::MAX);
            // SAFETY: points to one valid entry, as announced.
            match unsafe { libc::poll(&raw mut poll, 1, timeout) } {
                0 => return Err(io::ErrorKind::TimedOut.into()),
                -1 => return Err(io::Error::last_os_error()),
                _ => {}
            }
        }
        self.pipe.read(buffer)
    }
}

fn read_line(input: &mut impl Read) -> Result<String> {
    let mut line = Vec::new();
    loop {
        let mut byte = [0];
        match input.read_exact(&mut byte) {
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => bail!("no more pictures"),
            result => result?,
        }
        if byte == *b"\n" {
            return Ok(String::from_utf8_lossy(&line).into_owned());
        }
        ensure!(line.len() < MAX_LINE, "the header is too long");
        line.push(byte[0]);
    }
}

/// Returns width, height, and the time between two frames.
fn parse_header(line: &str) -> Result<(u32, u32, Duration)> {
    let mut fields = line.split(' ');
    ensure!(
        fields.next() == Some("YUV4MPEG2"),
        "not a video but `{line}`"
    );
    let (mut width, mut height, mut interval) = (0, 0, None);
    for field in fields {
        let Some((tag, value)) = field.split_at_checked(1) else {
            continue;
        };
        match tag {
            "W" => width = value.parse()?,
            "H" => height = value.parse()?,
            "F" => {
                let (frames, seconds) = value.split_once(':').context("no frame rate")?;
                let (frames, seconds): (f64, f64) = (frames.parse()?, seconds.parse()?);
                interval = Some(seconds / frames).filter(|i| i.is_finite() && *i > 0.0);
            }
            "C" => ensure!(value.starts_with("420"), "unexpected colours {value}"),
            _ => {}
        }
    }
    ensure!(
        (1..=wallpaper::WIDTH).contains(&width) && (1..=wallpaper::HEIGHT).contains(&height),
        "unexpected size {width}x{height}"
    );
    // Within reason, so that a broken file neither floods nor stops everything.
    let interval = interval.unwrap_or(0.04).clamp(0.01, 10.0);
    Ok((width, height, Duration::from_secs_f64(interval)))
}

#[cfg(test)]
mod tests {
    use smithay_client_toolkit::reexports::calloop::EventLoop;

    use super::*;

    fn script(text: &str) -> Attempt {
        let mut command = Command::new("sh");
        command.args(["-c", text]);
        attempt(command)
    }

    fn attempt(command: Command) -> Attempt {
        Attempt {
            command,
            patience: None,
        }
    }

    /// Frames of 2x2 pixels, which count from 0.
    const COUNT: &str = r#"printf 'YUV4MPEG2 W2 H2 F50:1 Ip C420jpeg\n'
        for i in 0 1 2 3 4 5 6 7; do printf "FRAME\n\\00${i}aaaaa"; done"#;

    /// Collects what arrives within `time`.
    fn collect(frames: channel::Channel<Frame>, time: Duration) -> Vec<Frame> {
        let mut event_loop: EventLoop<Vec<Frame>> = EventLoop::try_new().unwrap();
        event_loop
            .handle()
            .insert_source(frames, |event, _, all| {
                if let channel::Event::Msg(frame) = event {
                    all.push(frame);
                }
            })
            .unwrap();
        let mut all = Vec::new();
        let end = Instant::now() + time;
        while Instant::now() < end {
            event_loop
                .dispatch(Some(Duration::from_millis(5)), &mut all)
                .unwrap();
        }
        all
    }

    #[test]
    fn reads_headers() {
        let line = "YUV4MPEG2 W1920 H1080 F30000:1001 Ip A1:1 C420mpeg2 XYSCSS=420MPEG2";
        let (width, height, interval) = parse_header(line).unwrap();
        assert_eq!((width, height), (1920, 1080));
        assert_eq!(interval.as_micros(), 33366);
        for bad in [
            "",
            "RIFF",
            "YUV4MPEG2 F30:1",
            "YUV4MPEG2 W99999 H2 F1:1",
            "YUV4MPEG2 W2 H2 F1:1 C444",
            "YUV4MPEG2 W2 Hx F1:1",
        ] {
            assert!(parse_header(bad).is_err(), "{bad}");
        }
        let odd_rate = parse_header("YUV4MPEG2 W2 H2 F0:0").unwrap();
        assert_eq!(odd_rate.2, Duration::from_millis(40));
    }

    #[test]
    fn frames_come_in_order_and_only_when_there_is_a_buffer() {
        let (sender, frames) = channel::channel();
        let (first, playback) = play_output_of(vec![script(COUNT)], sender).unwrap();
        assert_eq!(first.planes, b"\x00aaaaa");
        playback.buffers.send(Vec::new()).unwrap();
        let all = collect(frames, Duration::from_millis(300));
        let numbers: Vec<_> = all.iter().map(|(_, frame)| frame.planes[0]).collect();
        // The two it starts with, and the one given to it.
        assert_eq!(numbers, [1, 2, 3]);
        assert!(all.iter().all(|(id, _)| *id == playback.id));
    }

    #[test]
    fn the_next_command_takes_over() {
        let (sender, frames) = channel::channel();
        let three = COUNT.replace(" 3 4 5 6 7", "");
        let commands = vec![script("exit 1"), script(&three), script(COUNT)];
        let (first, playback) = play_output_of(commands, sender).unwrap();
        assert_eq!(first.planes[0], 0);
        playback.buffers.send(Vec::new()).unwrap();
        playback.buffers.send(Vec::new()).unwrap();
        let all = collect(frames, Duration::from_millis(400));
        let numbers: Vec<_> = all.iter().map(|(_, frame)| frame.planes[0]).collect();
        assert_eq!(numbers, [1, 2, 0, 1]);
    }

    #[test]
    fn a_command_that_hangs_is_given_up() {
        let hang = |text: &str| Attempt {
            patience: Some(Duration::from_millis(150)),
            ..script(&format!("{text}\nexec sleep 60"))
        };
        let (sender, frames) = channel::channel();
        let two = COUNT.replace(" 2 3 4 5 6 7", "");
        // At the start, in the middle of a picture, and after one.
        let commands = vec![
            hang(""),
            hang("printf 'YUV4MPEG2 W2 H2 F50:1\\nFRAME\\nab'"),
            hang(&two),
            script(COUNT),
        ];
        let start = Instant::now();
        let (first, playback) = play_output_of(commands, sender).unwrap();
        assert_eq!(first.planes[0], 0);
        assert!(start.elapsed() < Duration::from_secs(2));
        playback.buffers.send(Vec::new()).unwrap();
        let all = collect(frames, Duration::from_millis(600));
        let numbers: Vec<_> = all.iter().map(|(_, frame)| frame.planes[0]).collect();
        assert_eq!(numbers, [1, 0, 1]);
    }

    #[test]
    fn what_is_no_video_is_an_error() {
        let play = |command| play_output_of(vec![command], channel::channel().0).map(|_| ());
        assert!(play(script("exit 1")).is_err());
        assert!(play(script("echo nonsense")).is_err());
        assert!(play(script("printf 'YUV4MPEG2 W2 H2 F50:1\\nFRAME\\nab'")).is_err());
        let error = play(attempt(Command::new("/nonexistent"))).unwrap_err();
        assert_eq!(error.downcast_ref(), Some(&NO_FFMPEG));
        let (sender, _frames) = channel::channel();
        assert!(super::play(Path::new("/dev/zero"), 0.0, false, sender).is_err());
    }

    #[test]
    fn dropping_the_playback_ends_the_program() {
        let dir = tempfile::tempdir().unwrap();
        let pid = dir.path().join("pid");
        let text = format!("echo $$ >{}\n{COUNT}\nexec sleep 60", pid.display());
        let (sender, frames) = channel::channel();
        let (_, playback) = play_output_of(vec![script(&text)], sender).unwrap();
        let pid = std::fs::read_to_string(pid).unwrap();
        let process = Path::new("/proc").join(pid.trim());
        assert!(process.exists());
        drop(playback);
        drop(collect(frames, Duration::from_millis(300)));
        let start = Instant::now();
        while process.exists() {
            assert!(start.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Needs the real program, unlike the others.
    #[test]
    fn ffmpeg_accepts_the_arguments() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a: 'video'.mkv");
        let made = Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i"])
            .args(["color=c=0xC04020:s=2400x1000:r=100:d=0.1", "-c:v", "ffv1"])
            .arg(&path)
            .status();
        if !made.is_ok_and(|status| status.success()) {
            eprintln!("skipped: no ffmpeg");
            return;
        }
        let properties = probe(&path);
        assert_eq!(properties.height, 1000);
        assert!(!properties.has_colour_space);
        for (blur, size) in [(0.0, (1920, 1000)), (60.0, (240, 124))] {
            let mut stream =
                Stream::open(attempt(ffmpeg(&path, blur, properties, Decoder::Cpu))).unwrap();
            assert_eq!((stream.width, stream.height), size);
            assert_eq!(stream.interval.as_micros(), 16666, "at most 60 fps");
            // More than the file has, because it repeats.
            for _ in 0..20 {
                stream.read(Vec::new()).unwrap();
            }
            let frame = stream.read(Vec::new()).unwrap();
            // This orange in the encoding that a video of this size has if it does not say.
            assert!(frame.planes[0].abs_diff(98) <= 3, "{}", frame.planes[0]);
        }
    }

    /// Where there is a GPU that can; elsewhere this only shows that the CPU takes over.
    #[test]
    fn the_gpu_gives_the_same_picture_as_the_cpu() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mp4");
        let made = Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i"])
            .args(["color=c=0xC04020:s=2400x1000:r=25:d=0.4,format=yuv420p"])
            .args(["-c:v", "libx264"])
            .arg(&path)
            .status();
        if !made.is_ok_and(|status| status.success()) {
            eprintln!("skipped: no ffmpeg with x264");
            return;
        }
        for blur in [0.0, 60.0] {
            let [cpu, gpu] = [false, true]
                .map(|use_gpu| play(&path, blur, use_gpu, channel::channel().0).unwrap().0);
            assert_eq!((cpu.width, cpu.height), (gpu.width, gpu.height));
            let differs = |(a, b): (&u8, &u8)| a.abs_diff(*b) > 2;
            assert!(!cpu.planes.iter().zip(&gpu.planes).any(differs));
        }
    }
}
