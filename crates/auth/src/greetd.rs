use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use greetd_ipc::codec::{Error as CodecError, SyncCodec};
use greetd_ipc::{AuthMessageType, ErrorType, Request, Response};
use mlock_core::{AuthStep, MessageKind, PromptKind, Secret};
use zeroize::{Zeroize, Zeroizing};

use crate::{AuthBackend, AuthError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Idle,
    Waiting,
    Ready,
}

/// Talks to greetd over its Unix socket.
pub struct GreetdBackend {
    path: PathBuf,
    stream: Option<UnixStream>,
    state: State,
}

impl GreetdBackend {
    /// Connects to the socket at `path` (normally `$GREETD_SOCK`).
    pub fn connect(path: &Path) -> Result<Self, AuthError> {
        let stream = UnixStream::connect(path)?;
        Ok(Self {
            path: path.to_path_buf(),
            stream: Some(stream),
            state: State::Idle,
        })
    }

    fn ensure_connected(&mut self) -> Result<(), AuthError> {
        if self.stream.is_none() {
            self.stream = Some(UnixStream::connect(&self.path)?);
            self.state = State::Idle;
        }
        Ok(())
    }

    fn exchange(&mut self, request: Request) -> Result<Response, AuthError> {
        let mut request = ZeroizingRequest(request);
        let Some(stream) = self.stream.as_mut() else {
            return Err(AuthError::Io(std::io::Error::new(
                std::io::ErrorKind::NotConnected,
                "not connected to greetd",
            )));
        };
        let sent = send_request(stream, &request.0);
        request.zeroize();
        let result = sent.and_then(|()| {
            Response::read_from(stream).map_err(|error| match error {
                CodecError::Eof => AuthError::Io(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "greetd closed the connection",
                )),
                CodecError::Io(message) => AuthError::Io(std::io::Error::other(message)),
                CodecError::Serialization(message) => AuthError::Protocol(message),
            })
        });
        if result.is_err() {
            self.stream = None;
            self.state = State::Idle;
        }
        result
    }

    fn send_cancel(&mut self) -> Result<(), AuthError> {
        let result = self.exchange(Request::CancelSession);
        self.state = State::Idle;
        result.map(|_| ())
    }

    /// Cleans up after greetd reported an error, which matters more to the caller than a failure
    /// to cancel. A broken connection is reopened by the next `begin`.
    fn cancel_failed_session(&mut self) {
        if let Err(error) = self.send_cancel() {
            log::warn!("cannot cancel the failed login: {error}");
        }
    }

    fn map_response(&mut self, response: Response) -> Result<AuthStep, AuthError> {
        match response {
            Response::Success => {
                self.state = State::Ready;
                Ok(AuthStep::Authenticated)
            }
            Response::AuthMessage {
                auth_message_type,
                auth_message,
            } => {
                self.state = State::Waiting;
                Ok(match auth_message_type {
                    AuthMessageType::Secret => AuthStep::Prompt {
                        kind: PromptKind::Secret,
                        message: auth_message,
                    },
                    AuthMessageType::Visible => AuthStep::Prompt {
                        kind: PromptKind::Visible,
                        message: auth_message,
                    },
                    AuthMessageType::Info => AuthStep::Message {
                        kind: MessageKind::Info,
                        message: auth_message,
                    },
                    AuthMessageType::Error => AuthStep::Message {
                        kind: MessageKind::Error,
                        message: auth_message,
                    },
                })
            }
            Response::Error {
                error_type,
                description,
            } => {
                self.cancel_failed_session();
                match error_type {
                    ErrorType::AuthError => Ok(AuthStep::Denied {
                        message: "Authentication failed".to_string(),
                    }),
                    ErrorType::Error => Err(AuthError::Protocol(description)),
                }
            }
        }
    }
}

impl AuthBackend for GreetdBackend {
    fn begin(&mut self, username: &str) -> Result<AuthStep, AuthError> {
        if self.state != State::Idle {
            self.cancel()?;
        }
        self.ensure_connected()?;
        let response = self.exchange(Request::CreateSession {
            username: username.to_string(),
        })?;
        self.map_response(response)
    }

    fn respond(&mut self, response: Option<Secret>) -> Result<AuthStep, AuthError> {
        if self.state != State::Waiting {
            return Err(AuthError::OutOfOrder);
        }
        let response = response.map(|mut secret| std::mem::take(&mut *secret));
        let response = self.exchange(Request::PostAuthMessageResponse { response })?;
        self.map_response(response)
    }

    fn cancel(&mut self) -> Result<(), AuthError> {
        if self.state == State::Idle {
            return Ok(());
        }
        self.send_cancel()
    }

    fn start_session(&mut self, command: &[String], env: &[String]) -> Result<(), AuthError> {
        if self.state != State::Ready {
            return Err(AuthError::OutOfOrder);
        }
        let response = self.exchange(Request::StartSession {
            cmd: command.to_vec(),
            env: env.to_vec(),
        })?;
        match response {
            Response::Success => {
                self.state = State::Idle;
                Ok(())
            }
            Response::Error { description, .. } => {
                self.cancel_failed_session();
                Err(AuthError::Protocol(description))
            }
            Response::AuthMessage { .. } => Err(AuthError::Protocol(
                "unexpected auth message while starting session".to_string(),
            )),
        }
    }
}

/// Zeroizes the response string inside a request on every path after it leaves the `Secret`.
struct ZeroizingRequest(Request);

impl ZeroizingRequest {
    fn zeroize(&mut self) {
        if let Request::PostAuthMessageResponse {
            response: Some(response),
        } = &mut self.0
        {
            response.zeroize();
        }
    }
}

impl Drop for ZeroizingRequest {
    fn drop(&mut self) {
        self.zeroize();
    }
}

fn send_request(stream: &mut UnixStream, request: &Request) -> Result<(), AuthError> {
    let capacity = request_capacity(request);
    // Serialising directly into the output buffer avoids temporary copies of the password, and the
    // capacity is chosen so the buffer never reallocates and leaves a copy in freed memory.
    let mut buffer = Zeroizing::new(Vec::with_capacity(capacity));
    buffer.extend_from_slice(&[0; 4]);
    serde_json::to_writer(&mut *buffer, request)
        .map_err(|_| AuthError::Protocol("failed to encode greetd request".to_string()))?;
    let body_len = u32::try_from(buffer.len() - 4)
        .map_err(|_| AuthError::Protocol("greetd request too large".to_string()))?;
    buffer[..4].copy_from_slice(&body_len.to_ne_bytes());
    stream.write_all(buffer.as_slice())?;
    Ok(())
}

fn request_capacity(request: &Request) -> usize {
    const OVERHEAD: usize = 256;
    match request {
        Request::CreateSession { username } => {
            username.len().saturating_mul(6).saturating_add(OVERHEAD)
        }
        Request::PostAuthMessageResponse { response } => {
            response.as_deref().map_or(OVERHEAD, |r| {
                r.len().saturating_mul(6).saturating_add(OVERHEAD)
            })
        }
        Request::StartSession { cmd, env } => cmd.iter().chain(env).fold(OVERHEAD, |total, arg| {
            total
                .saturating_add(arg.len().saturating_mul(6))
                .saturating_add(16)
        }),
        Request::CancelSession => OVERHEAD,
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::thread::{self, JoinHandle};
    use std::time::Duration;

    use greetd_ipc::codec::SyncCodec;
    use greetd_ipc::{AuthMessageType, ErrorType, Request, Response};
    use mlock_core::{AuthStep, MessageKind, PromptKind, Secret};
    use tempfile::TempDir;
    use zeroize::Zeroizing;

    use super::*;

    fn secret(text: &str) -> Secret {
        Zeroizing::new(text.to_string())
    }

    fn spawn_server<F>(script: F) -> (TempDir, PathBuf, JoinHandle<()>)
    where
        F: FnOnce(UnixListener) + Send + 'static,
    {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("greetd.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let handle = thread::spawn(move || script(listener));
        (dir, path, handle)
    }

    fn read_request(stream: &mut UnixStream) -> Request {
        Request::read_from(stream).unwrap()
    }

    fn send_response(stream: &mut UnixStream, response: Response) {
        response.write_to(stream).unwrap();
    }

    fn assert_no_request(stream: &mut UnixStream) {
        stream
            .set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        let result = Request::read_from(stream);
        stream.set_read_timeout(None).unwrap();
        assert!(
            matches!(result, Err(CodecError::Io(_))),
            "expected no request, got {result:?}"
        );
    }

    fn assert_silent(stream: &mut UnixStream, to_client: &Sender<()>, from_client: &Receiver<()>) {
        assert_no_request(stream);
        to_client.send(()).unwrap();
        from_client.recv().unwrap();
    }

    #[test]
    fn password_login_then_start_session() {
        let cmd = vec!["/usr/bin/sway".to_string(), "--config".to_string()];
        let env = vec!["HOME=/home/alice".to_string(), "PATH=/usr/bin".to_string()];
        let server_cmd = cmd.clone();
        let server_env = env.clone();
        let (_dir, path, handle) = spawn_server(move |listener| {
            let (mut stream, _) = listener.accept().unwrap();
            assert!(matches!(
                read_request(&mut stream),
                Request::CreateSession { username } if username == "alice"
            ));
            send_response(
                &mut stream,
                Response::AuthMessage {
                    auth_message_type: AuthMessageType::Secret,
                    auth_message: "Password:".to_string(),
                },
            );
            match read_request(&mut stream) {
                Request::PostAuthMessageResponse {
                    response: Some(response),
                } => assert_eq!(response, "hunter2"),
                _ => panic!("expected password response"),
            }
            send_response(&mut stream, Response::Success);
            match read_request(&mut stream) {
                Request::StartSession { cmd, env } => {
                    assert_eq!(cmd, server_cmd);
                    assert_eq!(env, server_env);
                }
                _ => panic!("expected start session"),
            }
            send_response(&mut stream, Response::Success);
        });

        let mut backend = GreetdBackend::connect(&path).unwrap();
        assert_eq!(
            backend.begin("alice").unwrap(),
            AuthStep::Prompt {
                kind: PromptKind::Secret,
                message: "Password:".to_string(),
            }
        );
        assert_eq!(
            backend.respond(Some(secret("hunter2"))).unwrap(),
            AuthStep::Authenticated
        );
        backend.start_session(&cmd, &env).unwrap();
        handle.join().unwrap();
    }

    #[test]
    fn multi_step_conversation() {
        let (_dir, path, handle) = spawn_server(|listener| {
            let (mut stream, _) = listener.accept().unwrap();
            assert!(matches!(
                read_request(&mut stream),
                Request::CreateSession { username } if username == "alice"
            ));
            send_response(
                &mut stream,
                Response::AuthMessage {
                    auth_message_type: AuthMessageType::Info,
                    auth_message: "Welcome".to_string(),
                },
            );
            assert!(matches!(
                read_request(&mut stream),
                Request::PostAuthMessageResponse { response: None }
            ));
            send_response(
                &mut stream,
                Response::AuthMessage {
                    auth_message_type: AuthMessageType::Secret,
                    auth_message: "Password:".to_string(),
                },
            );
            match read_request(&mut stream) {
                Request::PostAuthMessageResponse {
                    response: Some(response),
                } => assert_eq!(response, "pw"),
                _ => panic!("expected password"),
            }
            send_response(
                &mut stream,
                Response::AuthMessage {
                    auth_message_type: AuthMessageType::Visible,
                    auth_message: "OTP:".to_string(),
                },
            );
            match read_request(&mut stream) {
                Request::PostAuthMessageResponse {
                    response: Some(response),
                } => assert_eq!(response, "123456"),
                _ => panic!("expected otp"),
            }
            send_response(&mut stream, Response::Success);
        });

        let mut backend = GreetdBackend::connect(&path).unwrap();
        assert_eq!(
            backend.begin("alice").unwrap(),
            AuthStep::Message {
                kind: MessageKind::Info,
                message: "Welcome".to_string(),
            }
        );
        assert_eq!(
            backend.respond(None).unwrap(),
            AuthStep::Prompt {
                kind: PromptKind::Secret,
                message: "Password:".to_string(),
            }
        );
        assert_eq!(
            backend.respond(Some(secret("pw"))).unwrap(),
            AuthStep::Prompt {
                kind: PromptKind::Visible,
                message: "OTP:".to_string(),
            }
        );
        assert_eq!(
            backend.respond(Some(secret("123456"))).unwrap(),
            AuthStep::Authenticated
        );
        handle.join().unwrap();
    }

    #[test]
    fn wrong_password_then_new_begin() {
        let (_dir, path, handle) = spawn_server(|listener| {
            let (mut stream, _) = listener.accept().unwrap();
            assert!(matches!(
                read_request(&mut stream),
                Request::CreateSession { username } if username == "alice"
            ));
            send_response(
                &mut stream,
                Response::AuthMessage {
                    auth_message_type: AuthMessageType::Secret,
                    auth_message: "Password:".to_string(),
                },
            );
            match read_request(&mut stream) {
                Request::PostAuthMessageResponse {
                    response: Some(response),
                } => assert_eq!(response, "wrong"),
                _ => panic!("expected wrong password"),
            }
            send_response(
                &mut stream,
                Response::Error {
                    error_type: ErrorType::AuthError,
                    description: "pam_authenticate returned 7".to_string(),
                },
            );
            assert!(matches!(read_request(&mut stream), Request::CancelSession));
            send_response(
                &mut stream,
                Response::Error {
                    error_type: ErrorType::Error,
                    description: "cancel noise".to_string(),
                },
            );
            assert!(matches!(
                read_request(&mut stream),
                Request::CreateSession { username } if username == "bob"
            ));
            send_response(&mut stream, Response::Success);
        });

        let mut backend = GreetdBackend::connect(&path).unwrap();
        assert_eq!(
            backend.begin("alice").unwrap(),
            AuthStep::Prompt {
                kind: PromptKind::Secret,
                message: "Password:".to_string(),
            }
        );
        assert_eq!(
            backend.respond(Some(secret("wrong"))).unwrap(),
            AuthStep::Denied {
                message: "Authentication failed".to_string(),
            }
        );
        assert_eq!(backend.begin("bob").unwrap(), AuthStep::Authenticated);
        handle.join().unwrap();
    }

    #[test]
    fn error_message_type_mapping() {
        let (_dir, path, handle) = spawn_server(|listener| {
            let (mut stream, _) = listener.accept().unwrap();
            assert!(matches!(
                read_request(&mut stream),
                Request::CreateSession { username } if username == "alice"
            ));
            send_response(
                &mut stream,
                Response::AuthMessage {
                    auth_message_type: AuthMessageType::Error,
                    auth_message: "PAM says no".to_string(),
                },
            );
            assert!(matches!(
                read_request(&mut stream),
                Request::PostAuthMessageResponse { response: None }
            ));
            send_response(
                &mut stream,
                Response::Error {
                    error_type: ErrorType::Error,
                    description: "technical failure".to_string(),
                },
            );
            assert!(matches!(read_request(&mut stream), Request::CancelSession));
            send_response(&mut stream, Response::Success);
        });

        let mut backend = GreetdBackend::connect(&path).unwrap();
        assert_eq!(
            backend.begin("alice").unwrap(),
            AuthStep::Message {
                kind: MessageKind::Error,
                message: "PAM says no".to_string(),
            }
        );
        match backend.respond(None).unwrap_err() {
            AuthError::Protocol(message) => assert_eq!(message, "technical failure"),
            other => panic!("expected protocol error, got {other:?}"),
        }
        handle.join().unwrap();
    }

    #[test]
    fn cancel_mid_prompt() {
        let (_dir, path, handle) = spawn_server(|listener| {
            let (mut stream, _) = listener.accept().unwrap();
            assert!(matches!(
                read_request(&mut stream),
                Request::CreateSession { username } if username == "alice"
            ));
            send_response(
                &mut stream,
                Response::AuthMessage {
                    auth_message_type: AuthMessageType::Secret,
                    auth_message: "Password:".to_string(),
                },
            );
            assert!(matches!(read_request(&mut stream), Request::CancelSession));
            send_response(&mut stream, Response::Success);
        });

        let mut backend = GreetdBackend::connect(&path).unwrap();
        backend.begin("alice").unwrap();
        backend.cancel().unwrap();
        backend.cancel().unwrap();
        handle.join().unwrap();
    }

    #[test]
    fn out_of_order_calls_send_nothing() {
        let (to_client_tx, to_client_rx) = mpsc::channel();
        let (to_server_tx, to_server_rx) = mpsc::channel();
        let (_dir, path, handle) = spawn_server(move |listener| {
            let (mut stream, _) = listener.accept().unwrap();
            assert_silent(&mut stream, &to_client_tx, &to_server_rx);
            assert!(matches!(
                read_request(&mut stream),
                Request::CreateSession { username } if username == "alice"
            ));
            send_response(
                &mut stream,
                Response::AuthMessage {
                    auth_message_type: AuthMessageType::Secret,
                    auth_message: "Password:".to_string(),
                },
            );
            assert_silent(&mut stream, &to_client_tx, &to_server_rx);
            match read_request(&mut stream) {
                Request::PostAuthMessageResponse {
                    response: Some(response),
                } => assert_eq!(response, "pw"),
                _ => panic!("expected password"),
            }
            send_response(&mut stream, Response::Success);
            assert_silent(&mut stream, &to_client_tx, &to_server_rx);
            assert!(matches!(
                read_request(&mut stream),
                Request::StartSession { .. }
            ));
            send_response(&mut stream, Response::Success);
        });

        let mut backend = GreetdBackend::connect(&path).unwrap();
        assert!(matches!(
            backend.respond(Some(secret("early"))),
            Err(AuthError::OutOfOrder)
        ));
        assert!(matches!(
            backend.start_session(&["true".to_string()], &[]),
            Err(AuthError::OutOfOrder)
        ));
        to_client_rx.recv().unwrap();
        to_server_tx.send(()).unwrap();
        backend.begin("alice").unwrap();
        assert!(matches!(
            backend.start_session(&["true".to_string()], &[]),
            Err(AuthError::OutOfOrder)
        ));
        to_client_rx.recv().unwrap();
        to_server_tx.send(()).unwrap();
        assert_eq!(
            backend.respond(Some(secret("pw"))).unwrap(),
            AuthStep::Authenticated
        );
        assert!(matches!(
            backend.respond(Some(secret("late"))),
            Err(AuthError::OutOfOrder)
        ));
        to_client_rx.recv().unwrap();
        to_server_tx.send(()).unwrap();
        backend.start_session(&["true".to_string()], &[]).unwrap();
        handle.join().unwrap();
    }

    #[test]
    fn server_close_is_io_error_and_begin_reconnects() {
        let (_dir, path, handle) = spawn_server(|listener| {
            let (mut stream, _) = listener.accept().unwrap();
            assert!(matches!(
                read_request(&mut stream),
                Request::CreateSession { username } if username == "alice"
            ));
            send_response(
                &mut stream,
                Response::AuthMessage {
                    auth_message_type: AuthMessageType::Secret,
                    auth_message: "Password:".to_string(),
                },
            );
            drop(stream);

            let (mut stream, _) = listener.accept().unwrap();
            assert!(matches!(
                read_request(&mut stream),
                Request::CreateSession { username } if username == "alice"
            ));
            send_response(&mut stream, Response::Success);
        });

        let mut backend = GreetdBackend::connect(&path).unwrap();
        backend.begin("alice").unwrap();
        match backend.respond(Some(secret("pw"))).unwrap_err() {
            AuthError::Io(_) => {}
            other => panic!("expected io error, got {other:?}"),
        }
        assert_eq!(backend.begin("alice").unwrap(), AuthStep::Authenticated);
        handle.join().unwrap();
    }

    #[test]
    fn denial_survives_a_closed_connection() {
        let (_dir, path, handle) = spawn_server(|listener| {
            let (mut stream, _) = listener.accept().unwrap();
            read_request(&mut stream);
            send_response(
                &mut stream,
                Response::Error {
                    error_type: ErrorType::AuthError,
                    description: String::new(),
                },
            );
        });

        let mut backend = GreetdBackend::connect(&path).unwrap();
        assert!(matches!(
            backend.begin("alice"),
            Ok(AuthStep::Denied { .. })
        ));
        handle.join().unwrap();
    }

    #[test]
    fn password_special_characters_arrive_intact() {
        let password = "q\"b\\c\n\r\t\x01\x7fé🔒";
        let expected = password.to_string();
        let (_dir, path, handle) = spawn_server(move |listener| {
            let (mut stream, _) = listener.accept().unwrap();
            assert!(matches!(
                read_request(&mut stream),
                Request::CreateSession { username } if username == "alice"
            ));
            send_response(
                &mut stream,
                Response::AuthMessage {
                    auth_message_type: AuthMessageType::Secret,
                    auth_message: "Password:".to_string(),
                },
            );
            match read_request(&mut stream) {
                Request::PostAuthMessageResponse {
                    response: Some(response),
                } => assert_eq!(response, expected),
                _ => panic!("expected password response"),
            }
            send_response(&mut stream, Response::Success);
        });

        let mut backend = GreetdBackend::connect(&path).unwrap();
        backend.begin("alice").unwrap();
        assert_eq!(
            backend.respond(Some(secret(password))).unwrap(),
            AuthStep::Authenticated
        );
        handle.join().unwrap();
    }
}
