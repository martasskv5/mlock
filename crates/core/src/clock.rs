use std::fmt::Write;

use chrono::{DateTime, Local, format::StrftimeItems};

/// Formats `now`, or returns `None` if `format` is not valid strftime syntax.
pub fn format_time(now: &DateTime<Local>, format: &str) -> Option<String> {
    let mut text = String::new();
    // `to_string` would panic on a bad specifier.
    write!(
        text,
        "{}",
        now.format_with_items(StrftimeItems::new(format))
    )
    .ok()?;
    Some(text)
}

/// Formats the current local time.
pub fn format_now(format: &str) -> Option<String> {
    format_time(&Local::now(), format)
}

pub fn is_valid_format(format: &str) -> bool {
    format_now(format).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_bad_specifiers() {
        assert!(is_valid_format("%H:%M"));
        assert!(!is_valid_format("%H:%Q"));
    }
}
