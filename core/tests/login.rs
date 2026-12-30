//! Password logins and jump hosts.

mod common;

use common::{Pins, Sshd};
use russh::keys::PrivateKey;
use russh::server::{self, Auth as Reply, Response};
use russh::{MethodKind, MethodSet};
use ssh_core::errors::Code;
use ssh_core::pool::{Auth, Pool, Request, Target};
use std::borrow::Cow;
use std::sync::Arc;
use std::time::Duration;

/// A server that takes the password `right`, in one of the two ways.
#[derive(Clone)]
struct PasswordServer {
    interactive: bool,
    /// Also ask for a code.
    second_factor: bool,
}

impl server::Handler for PasswordServer {
    type Error = russh::Error;

    async fn auth_password(&mut self, _: &str, password: &str) -> Result<Reply, russh::Error> {
        Ok(if !self.interactive && password == "right" { Reply::Accept } else { Reply::reject() })
    }

    async fn auth_keyboard_interactive<'a>(&'a mut self, _: &str, _: &str, response: Option<Response<'a>>) -> Result<Reply, russh::Error> {
        let Some(mut response) = response else {
            let mut prompts = vec![(Cow::from("Password: "), false)];
            if self.second_factor {
                prompts.push((Cow::from("Code: "), false));
            }
            return Ok(Reply::Partial { name: "".into(), instructions: "".into(), prompts: prompts.into() });
        };
        let right = response.next().is_some_and(|answer| &answer[..] == b"right");
        Ok(if right && !self.second_factor { Reply::Accept } else { Reply::reject() })
    }
}

async fn serve(server: PasswordServer) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let method = if server.interactive { MethodKind::KeyboardInteractive } else { MethodKind::Password };
    let mut methods = MethodSet::empty();
    methods.push(method);
    let key: PrivateKey = ssh_core::keys::parse(&ssh_core::keys::generate("host", Default::default()).unwrap().private_key, None).unwrap();
    let mut config = server::Config::default();
    config.keys = vec![key];
    config.methods = methods;
    config.auth_rejection_time = Duration::from_millis(10);
    let config = Arc::new(config);
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let (config, server) = (config.clone(), server.clone());
            tokio::spawn(async move {
                if let Ok(session) = server::run_stream(config, stream, server).await {
                    let _ = session.await;
                }
            });
        }
    });
    port
}

fn target(port: u16, password: &str) -> Target {
    Target {
        id: format!("p{port}"),
        alias: "pw".into(),
        host: "127.0.0.1".into(),
        port,
        user: "someone".into(),
        auth: Auth::Password(password.to_string().into()),
        pin: None,
        auth_id: password.into(),
        jump: None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn logs_in_with_a_password() {
    let pins: Arc<Pins> = Default::default();
    let pool = Pool::new(pins.clone());
    for (interactive, second_factor, works) in [(false, false, true), (true, false, true), (true, true, false)] {
        let port = serve(PasswordServer { interactive, second_factor }).await;
        let failure = pool.connection(target(port, "wrong secret")).connect().await.unwrap_err();
        assert_eq!(failure.code, Code::AuthFailed);
        assert!(!failure.text().contains("wrong secret"));
        assert!(pins.pinned.lock().unwrap().iter().all(|(id, _)| *id != format!("p{port}")), "a failed login pins nothing");
        let right = pool.connection(target(port, "right")).connect().await;
        assert_eq!(right.is_ok(), works, "interactive {interactive}, second factor {second_factor}: {right:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn goes_through_jump_hosts() {
    let (Some(jump), Some(inner)) = (Sshd::start(), Sshd::start()) else { return eprintln!("skipped: no sshd on this machine") };
    let pins: Arc<Pins> = Default::default();
    let pool = Pool::new(pins.clone());
    let through = |pin: Option<String>| {
        let hop = Target { id: "bastion".into(), alias: "bastion".into(), pin, ..jump.target() };
        Target { jump: Some(Box::new(hop)), ..inner.target() }
    };
    let connection = pool.connection(through(None));
    let outcome = connection.exec(Request::new("echo \"$SSH_CONNECTION\"; echo hi")).await.unwrap();
    assert!(outcome.stdout.text(1000).0.ends_with("hi\n"));
    let mut ids: Vec<String> = pins.pinned.lock().unwrap().iter().map(|(id, _)| id.clone()).collect();
    ids.sort();
    assert_eq!(ids, ["bastion", "h1"], "each hop's key is remembered for itself");
    // The inner sshd sees the bastion's connection end with it.
    jump.drop_connections();
    let again = async {
        for _ in 0..3 {
            if let Ok(outcome) = connection.exec(Request::new("echo back")).await {
                return outcome.stdout.text(100).0;
            }
        }
        String::new()
    };
    assert_eq!(again.await, "back\n");

    // A bastion with another key is refused, and the message does not name it.
    let other = ssh_core::keys::generate("x", Default::default()).unwrap().public_key.rsplit_once(' ').unwrap().0.to_string();
    pool.close("h1");
    let known = pins.pinned.lock().unwrap().iter().find(|(id, _)| id == "bastion").unwrap().1.clone();
    pool.connection(through(Some(known))).connect().await.unwrap();
    let failure = pool.connection(through(Some(other))).connect().await.unwrap_err();
    assert_eq!(failure.code, Code::HostKeyMismatch);
    assert!(!failure.message.contains("bastion"), "{}", failure.message);
    assert_eq!(pool.status("h1").unwrap().offered.unwrap().host_id, "bastion");
}
