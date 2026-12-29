//! Password storage that never leaves unwiped copies behind.

use zeroize::{Zeroize, Zeroizing};

pub type Secret = Zeroizing<String>;

/// Longest accepted input in bytes; matches Linux-PAM's `PAM_MAX_RESP_SIZE` (512, NUL included).
pub const MAX_SECRET_BYTES: usize = 511;

/// A line editor over a fixed allocation.
///
/// Growing a `String` would leave the old allocation, password included, in freed memory, so the
/// full capacity is reserved up front and input that does not fit is refused.
pub struct SecretBuffer {
    text: Secret,
}

impl Default for SecretBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl SecretBuffer {
    pub fn new() -> Self {
        Self {
            text: Zeroizing::new(String::with_capacity(MAX_SECRET_BYTES)),
        }
    }

    /// Appends `c`; returns whether it fit.
    pub fn push(&mut self, c: char) -> bool {
        let fits = self.text.len() + c.len_utf8() <= MAX_SECRET_BYTES;
        if fits {
            self.text.push(c);
        }
        fits
    }

    /// Removes the last character; returns whether there was one.
    pub fn pop(&mut self) -> bool {
        let Some(last) = self.text.chars().next_back() else {
            return false;
        };
        // `String::pop` alone would leave the removed bytes in the spare capacity, so overwrite
        // them with NULs (valid UTF-8 of the same length) before truncating.
        let start = self.text.len() - last.len_utf8();
        // SAFETY: replacing one whole character with NUL bytes keeps the string valid UTF-8.
        let bytes = unsafe { self.text.as_bytes_mut() };
        bytes[start..].zeroize();
        self.text.truncate(start);
        true
    }

    /// Wipes the content, keeping the allocation.
    pub fn clear(&mut self) {
        self.text.zeroize();
    }

    /// Moves the content out without copying it.
    pub fn take(&mut self) -> Secret {
        std::mem::take(self).text
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn char_count(&self) -> usize {
        self.text.chars().count()
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }
}

impl std::fmt::Debug for SecretBuffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretBuffer(..)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_multibyte_text() {
        let mut buffer = SecretBuffer::new();
        for c in "aé🔒".chars() {
            assert!(buffer.push(c));
        }
        assert_eq!(buffer.char_count(), 3);
        assert!(buffer.pop());
        assert!(buffer.pop());
        assert_eq!(buffer.as_str(), "a");
        assert!(buffer.pop());
        assert!(!buffer.pop());
    }

    #[test]
    fn never_reallocates_and_refuses_overflow() {
        let mut buffer = SecretBuffer::new();
        let allocation = buffer.as_str().as_ptr();
        while buffer.push('x') {}
        assert_eq!(buffer.char_count(), MAX_SECRET_BYTES);
        assert_eq!(buffer.as_str().as_ptr(), allocation);
        assert!(!buffer.push('é'));
    }

    #[test]
    fn pop_and_clear_wipe_the_allocation() {
        let mut buffer = SecretBuffer::new();
        "hunter2".chars().for_each(|c| assert!(buffer.push(c)));
        let start = buffer.as_str().as_ptr();
        buffer.pop();
        // SAFETY: byte 6 was initialised by the pushes and the allocation is still live.
        assert_eq!(unsafe { *start.add(6) }, 0);
        buffer.clear();
        assert!(buffer.is_empty());
        // SAFETY: as above.
        assert!((0..7).all(|i| unsafe { *start.add(i) } == 0));
    }

    #[test]
    fn take_moves_the_allocation() {
        let mut buffer = SecretBuffer::new();
        buffer.push('x');
        let allocation = buffer.as_str().as_ptr();
        let secret = buffer.take();
        assert_eq!(secret.as_ptr(), allocation);
        assert!(buffer.is_empty());
    }

    #[test]
    fn debug_hides_the_content() {
        let mut buffer = SecretBuffer::new();
        buffer.push('x');
        assert_eq!(format!("{buffer:?}"), "SecretBuffer(..)");
    }
}
