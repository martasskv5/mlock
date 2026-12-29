//! Minimal Linux-PAM client.
//!
//! PAM drives the conversation through a blocking callback, so each conversation runs
//! `pam_authenticate` on its own thread and trades steps for answers over channels. Dropping the
//! channels parks the thread until the process exits: if the callback failed instead, `pam_faillock`
//! would count a failed attempt although nobody entered anything.

use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    path::Path,
    ptr,
    sync::mpsc::{Receiver, Sender, channel},
    thread,
};

use mlock_core::{AuthStep, MessageKind, PromptKind, Secret};
use zeroize::Zeroize;

use crate::{AuthBackend, AuthError};

mod ffi {
    use super::*;

    pub const PAM_SUCCESS: c_int = 0;
    pub const PAM_BUF_ERR: c_int = 5;
    pub const PAM_AUTH_ERR: c_int = 7;
    pub const PAM_CONV_ERR: c_int = 19;
    pub const PAM_REFRESH_CRED: c_int = 0x10;
    pub const PAM_PROMPT_ECHO_OFF: c_int = 1;
    pub const PAM_PROMPT_ECHO_ON: c_int = 2;
    pub const PAM_ERROR_MSG: c_int = 3;
    pub const PAM_TEXT_INFO: c_int = 4;

    #[repr(C)]
    pub struct Message {
        pub style: c_int,
        pub text: *const c_char,
    }

    #[repr(C)]
    pub struct Response {
        pub text: *mut c_char,
        pub code: c_int,
    }

    #[repr(C)]
    pub struct Conversation {
        pub callback:
            extern "C" fn(c_int, *mut *const Message, *mut *mut Response, *mut c_void) -> c_int,
        pub data: *mut c_void,
    }

    pub enum Handle {}

    #[link(name = "pam")]
    unsafe extern "C" {
        pub fn pam_start_confdir(
            service: *const c_char,
            user: *const c_char,
            conversation: *const Conversation,
            confdir: *const c_char,
            handle: *mut *mut Handle,
        ) -> c_int;
        pub fn pam_authenticate(handle: *mut Handle, flags: c_int) -> c_int;
        pub fn pam_setcred(handle: *mut Handle, flags: c_int) -> c_int;
        pub fn pam_end(handle: *mut Handle, status: c_int) -> c_int;
        pub fn pam_strerror(handle: *mut Handle, code: c_int) -> *const c_char;
    }
}

/// Not a PAM status: nobody waits for the conversation any more.
const ABANDONED: c_int = -1;

struct Conversation {
    answers: Sender<Option<Secret>>,
    steps: Receiver<AuthStep>,
}

/// Authenticates against a service in `/etc/pam.d`.
pub struct PamBackend {
    service: CString,
    /// Replaces the system configuration directories; only tests set it.
    confdir: Option<CString>,
    running: Option<Conversation>,
}

impl PamBackend {
    /// Fails if the service is not configured: PAM would fall back to `other`, which usually
    /// denies everyone, and the session could never be unlocked.
    pub fn new(service: &str) -> Result<Self, AuthError> {
        let installed = ["/etc/pam.d", "/usr/lib/pam.d"]
            .iter()
            .any(|dir| Path::new(dir).join(service).is_file());
        if !installed {
            return Err(AuthError::Pam(format!(
                "/etc/pam.d/{service} does not exist, so nobody could unlock"
            )));
        }
        Self::with_confdir(service, None)
    }

    fn with_confdir(service: &str, confdir: Option<CString>) -> Result<Self, AuthError> {
        Ok(Self {
            service: c_string(service)?,
            confdir,
            running: None,
        })
    }

    fn next_step(&mut self) -> Result<AuthStep, AuthError> {
        let Some(conversation) = &self.running else {
            return Err(AuthError::OutOfOrder);
        };
        let step = conversation.steps.recv();
        if !matches!(step, Ok(AuthStep::Prompt { .. } | AuthStep::Message { .. })) {
            self.running = None;
        }
        step.map_err(|_| AuthError::Pam("the conversation ended unexpectedly".into()))
    }
}

impl AuthBackend for PamBackend {
    fn begin(&mut self, username: &str) -> Result<AuthStep, AuthError> {
        self.cancel()?;
        let (service, confdir) = (self.service.clone(), self.confdir.clone());
        let username = c_string(username)?;
        let (answers, answers_rx) = channel();
        let (steps_tx, steps) = channel();
        thread::Builder::new().name("pam".into()).spawn(move || {
            let port = Port {
                steps: steps_tx,
                answers: answers_rx,
            };
            let step = authenticate(&service, &username, confdir.as_deref(), &port);
            // Nobody listens any more if the conversation was cancelled.
            let _ = port.steps.send(step);
        })?;
        self.running = Some(Conversation { answers, steps });
        self.next_step()
    }

    fn respond(&mut self, response: Option<Secret>) -> Result<AuthStep, AuthError> {
        let conversation = self.running.as_ref().ok_or(AuthError::OutOfOrder)?;
        // If the thread is gone the unsent secret is wiped when the error drops here, and
        // `next_step` reports the reason.
        let _ = conversation.answers.send(response);
        self.next_step()
    }

    fn cancel(&mut self) -> Result<(), AuthError> {
        self.running = None;
        Ok(())
    }

    fn start_session(&mut self, _command: &[String], _env: &[String]) -> Result<(), AuthError> {
        Err(AuthError::Unsupported)
    }
}

fn c_string(text: &str) -> Result<CString, AuthError> {
    CString::new(text).map_err(|_| AuthError::Pam("unexpected NUL byte".into()))
}

/// The PAM thread's end of the channels.
struct Port {
    steps: Sender<AuthStep>,
    answers: Receiver<Option<Secret>>,
}

impl Port {
    fn ask(&self, step: AuthStep) -> Option<Option<Secret>> {
        self.steps.send(step).ok()?;
        self.answers.recv().ok()
    }
}

fn authenticate(service: &CStr, username: &CStr, confdir: Option<&CStr>, port: &Port) -> AuthStep {
    let conversation = ffi::Conversation {
        callback: converse,
        data: ptr::from_ref(port).cast_mut().cast(),
    };
    let mut handle = ptr::null_mut();
    // SAFETY: all pointers outlive `pam_end`; a null confdir selects the system directories.
    unsafe {
        let status = ffi::pam_start_confdir(
            service.as_ptr(),
            username.as_ptr(),
            &conversation,
            confdir.map_or(ptr::null(), CStr::as_ptr),
            &mut handle,
        );
        if status != ffi::PAM_SUCCESS {
            return AuthStep::Denied {
                message: format!("PAM could not start (error {status})"),
            };
        }

        let status = ffi::pam_authenticate(handle, 0);
        let step = match status {
            ffi::PAM_SUCCESS => {
                // Renews e.g. Kerberos tickets. The user is authenticated either way.
                ffi::pam_setcred(handle, ffi::PAM_REFRESH_CRED);
                AuthStep::Authenticated
            }
            ffi::PAM_AUTH_ERR => AuthStep::Denied {
                message: "Authentication failed".into(),
            },
            _ => AuthStep::Denied {
                message: lossy(ffi::pam_strerror(handle, status)),
            },
        };
        // Also wipes PAM's own copy of the password.
        ffi::pam_end(handle, status);
        step
    }
}

/// # Safety
/// `text` must be null or a valid C string.
unsafe fn lossy(text: *const c_char) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: guaranteed by the caller.
    unsafe { CStr::from_ptr(text) }
        .to_string_lossy()
        .into_owned()
}

extern "C" fn converse(
    count: c_int,
    messages: *mut *const ffi::Message,
    responses: *mut *mut ffi::Response,
    data: *mut c_void,
) -> c_int {
    let Ok(count) = usize::try_from(count) else {
        return ffi::PAM_CONV_ERR;
    };
    if messages.is_null() || responses.is_null() || data.is_null() {
        return ffi::PAM_CONV_ERR;
    }
    // SAFETY: `data` is the `Port` passed to `pam_start_confdir`, and PAM passes `count` valid
    // messages. PAM takes ownership of the calloc'ed answers and frees them, but only when we
    // return success.
    unsafe {
        let port = &*data.cast::<Port>();
        let answers: *mut ffi::Response =
            libc::calloc(count.max(1), size_of::<ffi::Response>()).cast();
        if answers.is_null() {
            return ffi::PAM_BUF_ERR;
        }
        for i in 0..count {
            let answer = match (*messages.add(i)).as_ref() {
                Some(message) => answer(port, message),
                None => Err(ffi::PAM_CONV_ERR),
            };
            match answer {
                Ok(text) => (*answers.add(i)).text = text,
                Err(status) => {
                    for j in 0..i {
                        wipe_and_free((*answers.add(j)).text);
                    }
                    libc::free(answers.cast());
                    if status == ABANDONED {
                        loop {
                            thread::park();
                        }
                    }
                    return status;
                }
            }
        }
        *responses = answers;
    }
    ffi::PAM_SUCCESS
}

/// Returns a malloc'ed answer, or null for messages that take none.
///
/// # Safety
/// `message.text` must be null or a valid C string.
unsafe fn answer(port: &Port, message: &ffi::Message) -> Result<*mut c_char, c_int> {
    // SAFETY: guaranteed by the caller.
    let text = unsafe { lossy(message.text) };
    let prompt = |kind| AuthStep::Prompt {
        kind,
        message: text.clone(),
    };
    let notice = |kind| AuthStep::Message {
        kind,
        message: text.clone(),
    };
    let step = match message.style {
        ffi::PAM_PROMPT_ECHO_OFF => prompt(PromptKind::Secret),
        ffi::PAM_PROMPT_ECHO_ON => prompt(PromptKind::Visible),
        ffi::PAM_ERROR_MSG => notice(MessageKind::Error),
        ffi::PAM_TEXT_INFO => notice(MessageKind::Info),
        _ => return Err(ffi::PAM_CONV_ERR),
    };
    let wants_answer = matches!(step, AuthStep::Prompt { .. });
    let reply = port.ask(step).ok_or(ABANDONED)?;
    if !wants_answer {
        return Ok(ptr::null_mut());
    }
    // `secret` is wiped when it drops at the end of this function.
    let secret = reply.ok_or(ffi::PAM_CONV_ERR)?;
    if secret.as_bytes().contains(&0) {
        return Err(ffi::PAM_CONV_ERR);
    }
    // SAFETY: the zeroed buffer has room for the bytes and the terminating NUL.
    unsafe {
        let copy: *mut c_char = libc::calloc(secret.len() + 1, 1).cast();
        if copy.is_null() {
            return Err(ffi::PAM_BUF_ERR);
        }
        ptr::copy_nonoverlapping(secret.as_ptr().cast(), copy, secret.len());
        Ok(copy)
    }
}

/// # Safety
/// `text` must be null or a malloc'ed C string.
unsafe fn wipe_and_free(text: *mut c_char) {
    if !text.is_null() {
        // SAFETY: guaranteed by the caller.
        unsafe {
            std::slice::from_raw_parts_mut(text.cast::<u8>(), libc::strlen(text)).zeroize();
            libc::free(text.cast());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, os::unix::fs::PermissionsExt};

    use tempfile::TempDir;

    use super::*;

    /// A PAM service in a private directory, so tests never touch the system's configuration or
    /// a real account.
    fn backend(stack: &str) -> (PamBackend, TempDir) {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("test"), stack).unwrap();
        let confdir = CString::new(dir.path().to_str().unwrap()).unwrap();
        let backend = PamBackend::with_confdir("test", Some(confdir)).unwrap();
        (backend, dir)
    }

    /// Accepts only the password `pässword "1"`.
    fn password_backend() -> (PamBackend, TempDir) {
        let (backend, dir) = backend("");
        let script = dir.path().join("check");
        fs::write(
            &script,
            "#!/bin/sh\n[ \"$(tr -d '\\0')\" = 'pässword \"1\"' ]\n",
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let stack = format!(
            "auth required pam_exec.so quiet expose_authtok {}\n",
            script.display()
        );
        fs::write(dir.path().join("test"), stack).unwrap();
        (backend, dir)
    }

    fn secret(text: &str) -> Option<Secret> {
        Some(Secret::new(text.into()))
    }

    fn is_password_prompt(step: &AuthStep) -> bool {
        matches!(
            step,
            AuthStep::Prompt {
                kind: PromptKind::Secret,
                ..
            }
        )
    }

    #[test]
    fn accepts_the_right_password_only() {
        let (mut pam, _dir) = password_backend();
        assert!(is_password_prompt(&pam.begin("root").unwrap()));
        let step = pam.respond(secret("wrong")).unwrap();
        assert!(matches!(step, AuthStep::Denied { .. }), "{step:?}");
        assert!(matches!(pam.respond(None), Err(AuthError::OutOfOrder)));

        assert!(is_password_prompt(&pam.begin("root").unwrap()));
        let step = pam.respond(secret("pässword \"1\"")).unwrap();
        assert_eq!(step, AuthStep::Authenticated);
    }

    #[test]
    fn denies_without_prompting() {
        let (mut pam, _dir) = backend("auth required pam_deny.so\n");
        let step = pam.begin("root").unwrap();
        assert!(matches!(step, AuthStep::Denied { .. }), "{step:?}");
    }

    #[test]
    fn delivers_messages() {
        let (mut pam, dir) = backend("");
        let text = dir.path().join("text");
        fs::write(&text, "Hello\n").unwrap();
        let stack = format!(
            "auth optional pam_echo.so file={}\nauth required pam_permit.so\n",
            text.display()
        );
        fs::write(dir.path().join("test"), stack).unwrap();
        let AuthStep::Message { kind, message } = pam.begin("root").unwrap() else {
            panic!("expected a message");
        };
        assert_eq!((kind, message.trim()), (MessageKind::Info, "Hello"));
        assert_eq!(pam.respond(None).unwrap(), AuthStep::Authenticated);
    }

    #[test]
    fn refuses_unusable_answers() {
        let (mut pam, _dir) = password_backend();
        for answer in [None, secret("a\0b")] {
            pam.begin("root").unwrap();
            let step = pam.respond(answer).unwrap();
            assert!(matches!(step, AuthStep::Denied { .. }), "{step:?}");
        }
    }

    #[test]
    fn begin_replaces_a_pending_conversation() {
        let (mut pam, _dir) = password_backend();
        pam.begin("root").unwrap();
        pam.begin("root").unwrap();
        pam.cancel().unwrap();
        assert!(matches!(pam.respond(None), Err(AuthError::OutOfOrder)));
    }

    #[test]
    fn abandoning_a_conversation_is_not_a_failed_attempt() {
        let (mut pam, dir) = password_backend();
        // Like `pam_faillock`, the second module only runs after a failure.
        let (service, tally) = (dir.path().join("test"), dir.path().join("tally"));
        let stack = fs::read_to_string(&service).unwrap();
        let stack = stack.replace("required", "[success=done default=ignore]");
        let script = dir.path().join("count");
        fs::write(&script, format!("#!/bin/sh\necho >>{}\n", tally.display())).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let count = format!("auth required pam_exec.so quiet {}\n", script.display());
        fs::write(&service, stack + &count + "auth required pam_deny.so\n").unwrap();

        assert!(is_password_prompt(&pam.begin("root").unwrap()));
        assert!(is_password_prompt(&pam.begin("root").unwrap()));
        pam.cancel().unwrap();
        thread::sleep(std::time::Duration::from_millis(300));
        assert!(!tally.exists());

        pam.begin("root").unwrap();
        let step = pam.respond(secret("wrong")).unwrap();
        assert!(matches!(step, AuthStep::Denied { .. }), "{step:?}");
        assert_eq!(fs::read_to_string(&tally).unwrap(), "\n");
    }

    #[test]
    fn missing_service_is_an_error() {
        assert!(PamBackend::new("mlock-no-such-service").is_err());
    }
}
