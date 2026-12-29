//! Runs the blocking authentication backend off the UI thread.

use std::{io, sync::mpsc, thread};

use mlock_auth::{AuthBackend, AuthError};
use mlock_core::{AuthStep, Secret};
use smithay_client_toolkit::reexports::calloop::channel;

pub enum Request {
    Begin(String),
    Respond(Option<Secret>),
    Cancel,
    StartSession {
        command: Vec<String>,
        env: Vec<String>,
    },
}

pub enum Reply {
    Step(AuthStep),
    SessionStarted,
    Failed(String),
}

pub type Requests = mpsc::Sender<Request>;

pub fn spawn(mut backend: Box<dyn AuthBackend>) -> io::Result<(Requests, channel::Channel<Reply>)> {
    let (requests, requests_rx) = mpsc::channel();
    let (replies_tx, replies) = channel::channel();
    thread::Builder::new().name("auth".into()).spawn(move || {
        for request in requests_rx {
            if let Some(reply) = handle(backend.as_mut(), request)
                && replies_tx.send(reply).is_err()
            {
                break;
            }
        }
    })?;
    Ok((requests, replies))
}

fn handle(backend: &mut dyn AuthBackend, request: Request) -> Option<Reply> {
    let reply = match request {
        Request::Begin(username) => step(backend.begin(&username)),
        Request::Respond(response) => step(backend.respond(response)),
        Request::Cancel => {
            if let Err(error) = backend.cancel() {
                log::warn!("cannot cancel the login: {error}");
            }
            return None;
        }
        Request::StartSession { command, env } => match backend.start_session(&command, &env) {
            Ok(()) => Reply::SessionStarted,
            Err(error) => failed(&error),
        },
    };
    Some(reply)
}

fn step(result: Result<AuthStep, AuthError>) -> Reply {
    result.map_or_else(|error| failed(&error), Reply::Step)
}

fn failed(error: &AuthError) -> Reply {
    log::error!("authentication backend: {error}");
    Reply::Failed(error.to_string())
}
