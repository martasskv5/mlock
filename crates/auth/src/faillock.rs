//! Reads what `pam_faillock` remembers about wrong passwords, to tell the user before and while it
//! refuses them. Nothing here takes part in the decision.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use mlock_core::Attempts;

/// Size of one record: 52 bytes of source, two reserved, a 16-bit status and a 64-bit time.
const RECORD: usize = 64;
const IS_VALID: u16 = 1;

struct Settings {
    dir: PathBuf,
    /// Failures until the lockout; 0 for never.
    deny: u32,
    /// Seconds in which these must happen.
    fail_interval: u64,
    /// Seconds that the lockout lasts; 0 for ever.
    unlock_time: u64,
}

impl Settings {
    /// The options in the format of faillock.conf, with the module's defaults for the rest.
    fn parse(text: &str) -> Self {
        let mut settings = Self {
            dir: "/var/run/faillock".into(),
            deny: 3,
            fail_interval: 900,
            unlock_time: 600,
        };
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or_default();
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "dir" => settings.dir = value.into(),
                "deny" => settings.deny = value.parse().unwrap_or(settings.deny),
                "fail_interval" => {
                    settings.fail_interval = value.parse().unwrap_or(settings.fail_interval);
                }
                "unlock_time" if value == "never" => settings.unlock_time = 0,
                "unlock_time" => {
                    settings.unlock_time = value.parse().unwrap_or(settings.unlock_time);
                }
                _ => {}
            }
        }
        settings
    }

    fn attempts(&self, tally: &[u8], now: u64) -> Attempts {
        let failures: Vec<u64> = tally
            .as_chunks::<RECORD>()
            .0
            .iter()
            .filter(|record| u16::from_ne_bytes([record[54], record[55]]) & IS_VALID != 0)
            .filter_map(|record| record[56..].try_into().ok().map(u64::from_ne_bytes))
            .collect();
        // Without a record nothing counts, most likely because the module is not in use.
        let Some(latest) = failures.iter().max().copied().filter(|_| self.deny > 0) else {
            return Attempts::Unlimited;
        };
        let failures_before = |time: u64| {
            let is_recent = |failure: &&u64| time.saturating_sub(**failure) < self.fail_interval;
            failures.iter().filter(is_recent).count() as u32
        };
        if failures_before(latest) >= self.deny {
            if self.unlock_time == 0 {
                return Attempts::LockedOut(None);
            }
            let left = (latest + self.unlock_time).saturating_sub(now);
            return if left > 0 {
                Attempts::LockedOut(Some(left))
            } else {
                Attempts::Unlimited
            };
        }
        match failures_before(now) {
            0 => Attempts::Unlimited,
            count => Attempts::Left(self.deny - count.min(self.deny - 1)),
        }
    }
}

/// What `pam_faillock` has counted for `username`, as far as this process may know.
pub fn attempts(username: &str) -> Attempts {
    let text = fs::read_to_string("/etc/security/faillock.conf").unwrap_or_default();
    let settings = Settings::parse(&text);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs());
    if username.contains('/') {
        return Attempts::Unlimited;
    }
    match fs::read(Path::new(&settings.dir).join(username)) {
        Ok(tally) => settings.attempts(&tally, now),
        Err(_) => Attempts::Unlimited,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tally(failures: &[(u64, u16)]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for (time, status) in failures {
            bytes.extend([0; 54]);
            bytes.extend(status.to_ne_bytes());
            bytes.extend(time.to_ne_bytes());
        }
        bytes
    }

    #[test]
    fn counts_like_the_module() {
        let settings = Settings::parse("# deny = 9\ndeny=3\nunlock_time = 600 # s\nsilent\n");
        let attempts = |failures: &[(u64, u16)], now| settings.attempts(&tally(failures), now);
        assert_eq!(attempts(&[], 5000), Attempts::Unlimited);
        assert_eq!(attempts(&[(4990, 1)], 5000), Attempts::Left(2));
        // One is too old and one is not valid.
        let some = [(3000, 1), (4980, 0), (4985, 1), (4990, 1)];
        assert_eq!(attempts(&some, 5000), Attempts::Left(1));
        let all = [(4980, 1), (4985, 1), (4990, 3)];
        assert_eq!(attempts(&all, 5000), Attempts::LockedOut(Some(590)));
        assert_eq!(attempts(&all, 5590), Attempts::Unlimited);
        assert_eq!(settings.attempts(&[0; 70], 5000), Attempts::Unlimited);
    }

    #[test]
    fn follows_the_settings() {
        let all = tally(&[(100, 1), (101, 1)]);
        let attempts = |text| Settings::parse(text).attempts(&all, 200);
        assert_eq!(attempts("deny = 0"), Attempts::Unlimited);
        assert_eq!(
            attempts("deny = 2\nunlock_time = never"),
            Attempts::LockedOut(None)
        );
        assert_eq!(attempts("deny = 5\nfail_interval = 100"), Attempts::Left(4));
        assert_eq!(Settings::parse("dir = /x").dir, Path::new("/x"));
    }
}
