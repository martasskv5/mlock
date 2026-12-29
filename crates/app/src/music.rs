//! Follows and controls the media players through `playerctl`.

use std::{
    io::{BufRead, BufReader},
    os::unix::process::CommandExt,
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
};

use anyhow::{Context, Result};
use mlock_core::{
    music::{Button, Track},
    widgets::Music,
};
use smithay_client_toolkit::reexports::calloop::channel::Sender;

use crate::controls;

/// Separated by control characters, which no title should contain.
const FORMAT: &str = "{{status}}\x1f{{playerInstance}}\x1f{{position}}\x1f{{mpris:length}}\
    \x1f{{mpris:artUrl}}\x1f{{title}}\x1f{{artist}}\x1e";
const RESTART: Duration = Duration::from_secs(5);

/// Sends every change, and the position once a second while something plays.
pub fn spawn(widget: &Music, tracks: Sender<Option<Track>>, notices: Sender<String>) -> Result<()> {
    let players = widget.players.join(",");
    thread::Builder::new().name("music".into()).spawn(move || {
        loop {
            match follow(&players) {
                Ok(mut child) => {
                    let result = forward(&mut child, &tracks);
                    // Ended by itself, or nobody listens.
                    drop(child.kill());
                    drop(child.wait());
                    if result.is_none() || tracks.send(None).is_err() {
                        return;
                    }
                }
                Err(error) => {
                    log::error!("{error:#}");
                    drop(notices.send("The music needs playerctl".into()));
                    return;
                }
            }
            thread::sleep(RESTART);
        }
    })?;
    Ok(())
}

fn follow(players: &str) -> Result<Child> {
    let mut command = Command::new("playerctl");
    if !players.is_empty() {
        command.args(["--player", players]);
    }
    command
        .args(["--follow", "metadata", "--format", FORMAT])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // It would only notice that we are gone when the next song starts.
    // SAFETY: plain syscall without pointers.
    unsafe {
        command.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }
    command.spawn().context("playerctl")
}

/// Returns `None` once nobody listens.
fn forward(child: &mut Child, tracks: &Sender<Option<Track>>) -> Option<()> {
    let mut output = BufReader::new(child.stdout.take()?);
    let mut record = Vec::new();
    // It prints an empty line when the last player is gone.
    while output.read_until(b'\n', &mut record).unwrap_or(0) > 0 {
        let is_complete = record.ends_with(b"\x1e\n") || record == b"\n";
        // A title may span several lines.
        if is_complete || record.len() > 64 * 1024 {
            tracks.send(parse(&String::from_utf8_lossy(&record))).ok()?;
            record.clear();
        }
    }
    Some(())
}

fn parse(record: &str) -> Option<Track> {
    let mut fields = record.trim_end_matches(['\n', '\x1e']).split('\x1f');
    let mut next = || fields.next();
    let is_playing = match next()? {
        "Playing" => true,
        "Paused" => false,
        _ => return None,
    };
    let player = next()?.to_owned();
    let seconds = |micros: &str| (micros.parse::<i64>().unwrap_or(0).max(0) / 1_000_000) as u32;
    let track = Track {
        is_playing,
        player,
        position: seconds(next()?),
        length: seconds(next()?),
        cover: next()?.to_owned(),
        title: one_line(next()?),
        artist: one_line(next()?),
    };
    (!track.title.is_empty()).then_some(track)
}

fn one_line(text: &str) -> String {
    let words: Vec<_> = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect();
    words.join(" ").chars().take(200).collect()
}

pub fn control(button: Button, player: &str, notices: Sender<String>) {
    let action = match button {
        Button::Previous => "previous",
        Button::PlayPause => "play-pause",
        Button::Next => "next",
    };
    let args = ["playerctl", "--player", player, action];
    controls::run(&args, "Cannot control the player", notices);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_playerctl_prints() {
        let record =
            "Playing\x1fspotify\x1f147091093\x1f209680000\x1fhttps://a/b\x1fA\nSong\x1fBand\x1e\n";
        let track = parse(record).unwrap();
        assert_eq!((track.position, track.length), (147, 209));
        assert_eq!(
            (track.title.as_str(), track.artist.as_str()),
            ("A Song", "Band")
        );
        assert!(track.is_playing && track.player == "spotify");
        // A stream knows neither its length nor a cover.
        let track = parse("Paused\x1fmpv\x1f\x1f\x1f\x1fRadio\x1f\x1e\n").unwrap();
        assert!(!track.is_playing && track.length == 0 && track.cover.is_empty());
        for nothing in [
            "\n",
            "",
            "Stopped\x1fmpv\x1f\x1f\x1f\x1fA\x1f\x1e\n",
            "Playing\x1fmpv",
        ] {
            assert_eq!(parse(nothing), None, "{nothing:?}");
        }
    }
}
