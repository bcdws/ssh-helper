//! `ssh-core`: started by the window, which talks to it over stdio, one JSON
//! message per line. stdout carries nothing else; it ends when stdin closes.

use serde_json::{Value, json};
use ssh_core::service::Service;
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

fn data_dir() -> Option<PathBuf> {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|arg| arg == "--data") {
        return args.next().map(PathBuf::from);
    }
    if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("SSH Helper"))
    } else {
        std::env::var_os("HOME").map(|dir| PathBuf::from(dir).join(".local/share/ssh-helper"))
    }
}

/// Held for the life of the process: two cores would overwrite each other's vault.
fn only_one(dir: &std::path::Path) -> Option<std::fs::File> {
    std::fs::create_dir_all(dir).ok()?;
    let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("core.lock")).ok()?;
    file.try_lock().ok().map(|()| file)
}

#[tokio::main]
async fn main() {
    let (lines, mut queue) = mpsc::unbounded_channel::<Value>();
    let printer = tokio::spawn(async move {
        let mut stdout = tokio::io::stdout();
        while let Some(line) = queue.recv().await {
            if stdout.write_all(format!("{line}\n").as_bytes()).await.is_err() || stdout.flush().await.is_err() {
                std::process::exit(0);
            }
        }
    });
    let Some(dir) = data_dir() else {
        eprintln!("no data directory");
        std::process::exit(2);
    };
    let Some(_lock) = only_one(&dir) else {
        let _ = lines.send(json!({ "event": "fatal", "data": { "code": "running", "message": "SSH Helper 已经在运行，或者数据目录无法写入" } }));
        drop(lines);
        let _ = printer.await;
        std::process::exit(3);
    };
    tokio::task::spawn_blocking(ssh_core::icon::refresh);
    let known_hosts = ssh_core::sshconfig::own_home().map(|home| home.dir.join(".ssh").join("known_hosts"));
    let service = Service::new(dir, known_hosts);
    service.core.terminals.show_in(lines.clone());
    service.listen().await;

    tokio::spawn({
        let (service, lines) = (service.clone(), lines.clone());
        async move {
            let mut last = Value::Null;
            loop {
                service.tick();
                let state = service.state();
                if state != last {
                    let _ = lines.send(json!({ "event": "state", "data": state }));
                    last = state;
                }
                let _ = tokio::time::timeout(Duration::from_secs(2), service.core.changed.notified()).await;
                // Several changes in a row become one message.
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
        }
    });

    let mut input = BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(line)) = input.next_line().await {
        let Ok(mut request) = serde_json::from_str::<Value>(&line) else { continue };
        if service.note(request["method"].as_str().unwrap_or(""), &request["params"]) {
            continue;
        }
        let (service, lines) = (service.clone(), lines.clone());
        tokio::spawn(async move {
            let id = request["id"].clone();
            let method = request["method"].as_str().unwrap_or("").to_string();
            let reply = match service.handle(&method, request["params"].take()).await {
                Ok(result) => json!({ "id": id, "result": result }),
                Err(error) => json!({ "id": id, "error": { "code": error.code, "message": error.message } }),
            };
            let _ = lines.send(reply);
        });
    }
    service.core.lock();
    // The window is gone: running commands lose their connection with it.
    std::process::exit(0);
}
