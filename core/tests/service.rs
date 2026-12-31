//! The whole way: an HTTP client, the user's answer, a real sshd.

mod common;

use common::{Sshd, free_port};
use serde_json::{Value, json};
use ssh_core::service::Service;
use ssh_core::sshconfig::Home;
use std::sync::Arc;
use std::time::Duration;

const PASSWORD: &str = "correct horse";

struct App {
    service: Arc<Service>,
    dir: tempfile::TempDir,
    url: String,
    token: String,
}

impl App {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let port = free_port();
        std::fs::write(dir.path().join("settings.json"), json!({ "port": port }).to_string()).unwrap();
        let service = Service::new(dir.path().into(), None);
        service.listen().await;
        assert_eq!(service.state()["vault"], "missing");
        service.handle("vault.create", json!({ "password": PASSWORD })).await.unwrap();
        let token = service.handle("token.get", json!({})).await.unwrap()["token"].as_str().unwrap().to_string();
        App { service, dir, url: format!("http://127.0.0.1:{port}/mcp"), token }
    }

    async fn ui(&self, method: &str, params: Value) -> Value {
        self.service.handle(method, params).await.unwrap_or_else(|error| panic!("{method}: {error:?}"))
    }

    async fn refused(&self, method: &str, params: Value) -> String {
        self.service.handle(method, params).await.unwrap_err().code
    }

    /// Save a host for `sshd`, reached with its own key.
    async fn add_host(&self, sshd: &Sshd, alias: &str, hidden: bool) -> String {
        let keys = self.service.state()["keys"].clone();
        let key = match keys.as_array().and_then(|keys| keys.first()) {
            Some(key) => key["id"].clone(),
            None => self.ui("key.import", json!({ "name": "test", "text": sshd.private_key() })).await["id"].clone(),
        };
        let host = json!({
            "alias": alias, "host": "127.0.0.1", "port": sshd.port, "user": Sshd::user(), "auth": "key", "keyId": key,
            "remark": if hidden { "" } else { "test box" }, "hidden": hidden
        });
        self.ui("host.save", host).await["id"].as_str().unwrap().to_string()
    }

    async fn approvals(&self, count: usize) -> Vec<Value> {
        for _ in 0..200 {
            let shown = self.service.state()["approvals"].as_array().unwrap().clone();
            if shown.len() == count {
                return shown;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("expected {count} requests, got {}", self.service.state()["approvals"]);
    }

    async fn client(&self) -> Client {
        self.client_named("test").await
    }

    async fn client_named(&self, name: &str) -> Client {
        let mut client = Client { http: reqwest::Client::new(), url: self.url.clone(), token: self.token.clone(), session: None };
        let params = json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": name, "version": "1" } });
        let reply = client.post(json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": params })).await;
        client.session = Some(reply.headers()["mcp-session-id"].to_str().unwrap().to_string());
        let reply: Value = reply.json().await.unwrap();
        assert_eq!(reply["result"]["protocolVersion"], "2025-06-18");
        client
    }
}

#[derive(Clone)]
struct Client {
    http: reqwest::Client,
    url: String,
    token: String,
    session: Option<String>,
}

impl Client {
    async fn post(&self, message: Value) -> reqwest::Response {
        let mut request = self.http.post(&self.url).bearer_auth(&self.token).header("accept", "application/json, text/event-stream").json(&message);
        if let Some(session) = &self.session {
            request = request.header("mcp-session-id", session);
        }
        request.send().await.unwrap()
    }

    /// The text of a tool's result, and whether it is an error.
    async fn call(&self, tool: &str, args: Value) -> (String, bool) {
        let reply = self.post(json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": { "name": tool, "arguments": args } })).await;
        assert_eq!(reply.headers()["content-type"], "text/event-stream");
        let body = reply.text().await.unwrap();
        let data = body.lines().filter_map(|line| line.strip_prefix("data: ")).next_back().unwrap_or_else(|| panic!("no answer in {body:?}"));
        let answer: Value = serde_json::from_str(data).unwrap();
        (answer["result"]["content"][0]["text"].as_str().unwrap().to_string(), answer["result"]["isError"] == true)
    }

    fn start(&self, tool: &'static str, args: Value) -> tokio::task::JoinHandle<(String, bool)> {
        let client = self.clone();
        tokio::spawn(async move { client.call(tool, args).await })
    }
}

fn sshd() -> Option<Sshd> {
    Sshd::start().or_else(|| {
        eprintln!("skipped: no sshd on this machine");
        None
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_local_client_with_the_token_gets_in() {
    let app = App::new().await;
    let http = reqwest::Client::new();
    let hello = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} });
    let send = |request: reqwest::RequestBuilder| async { request.json(&hello).send().await.unwrap().status().as_u16() };
    assert_eq!(send(http.post(&app.url)).await, 401);
    assert_eq!(send(http.post(&app.url).bearer_auth("wrong")).await, 401);
    assert_eq!(send(http.post(&app.url).bearer_auth(&app.token).header("origin", "https://example.com")).await, 403);
    assert_eq!(send(http.post(&app.url).bearer_auth(&app.token).header("host", "example.com")).await, 403);
    assert_eq!(send(http.post(&app.url).bearer_auth(&app.token)).await, 200);
    assert_eq!(http.get(&app.url).bearer_auth(&app.token).send().await.unwrap().status(), 405);

    let client = app.client().await;
    let listed: Value = client.post(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })).await.json().await.unwrap();
    let names: Vec<&str> = listed["result"]["tools"].as_array().unwrap().iter().map(|tool| tool["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["ssh_hosts", "ssh_run", "ssh_transfer"]);
    let shown = app.service.state()["server"]["tools"].clone();
    for (tool, shown) in listed["result"]["tools"].as_array().unwrap().iter().zip(shown.as_array().unwrap()) {
        assert_eq!((&tool["name"], &tool["description"], &tool["annotations"]["title"]), (&shown["name"], &shown["description"], &shown["title"]));
    }
    assert!(listed.to_string().len() < 3600, "the tool list is part of every conversation: {}", listed.to_string().len());
    assert_eq!(client.post(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).await.status(), 202);

    // After a restart, a client learns that its session is gone.
    let mut old = client.clone();
    old.session = Some("gone".into());
    let reply = old.post(json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" })).await;
    assert_eq!(reply.status(), 404);
    assert_eq!(reply.json::<Value>().await.unwrap()["error"]["code"], -32001);

    // The secrets are neither in the files nor in what the window is sent.
    for file in ["settings.json", "vault.json"] {
        assert!(!std::fs::read_to_string(app.dir.path().join(file)).unwrap().contains(&app.token));
    }
    assert!(!app.service.state().to_string().contains(&app.token));
    // A new token ends the old sessions.
    app.ui("token.reset", json!({})).await;
    assert_eq!(client.post(json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" })).await.status(), 401);
    // A file edited to let another token in is put right when the vault opens.
    app.ui("vault.lock", json!({})).await;
    let mut edited: Value = serde_json::from_slice(&std::fs::read(app.dir.path().join("settings.json")).unwrap()).unwrap();
    edited["tokenHash"] = json!(ssh_core::mcp::hash_token("mine"));
    std::fs::write(app.dir.path().join("settings.json"), edited.to_string()).unwrap();
    let again = Service::new(app.dir.path().into(), None);
    again.handle("vault.unlock", json!({ "password": PASSWORD })).await.unwrap();
    assert!(!std::fs::read_to_string(app.dir.path().join("settings.json")).unwrap().contains(edited["tokenHash"].as_str().unwrap()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_runs_only_after_the_user_allows_it() {
    let Some(sshd) = sshd() else { return };
    let app = App::new().await;
    app.add_host(&sshd, "box", false).await;
    app.add_host(&sshd, "secret-box", true).await;
    let client = app.client().await;

    let (hosts, _) = client.call("ssh_hosts", json!({})).await;
    assert!(hosts.contains("- box → ") && hosts.contains("note: test box") && !hosts.contains("secret-box"), "{hosts}");

    let marker = app.dir.path().join("ran");
    let command = format!("touch {}; echo done", marker.display());
    let call = client.start("ssh_run", json!({ "host": "box", "command": command }));
    let shown = app.approvals(1).await.remove(0);
    assert_eq!((shown["alias"].as_str(), shown["text"].as_str(), shown["client"].as_str()), (Some("box"), Some(command.as_str()), Some("test")));
    assert!(!marker.exists());
    app.ui("approval.answer", json!({ "id": shown["id"], "approve": true })).await;
    assert_eq!(call.await.unwrap(), ("[note] box: test box\ndone\n".into(), false));
    assert!(marker.exists());

    let call = client.start("ssh_run", json!({ "host": "box", "command": "echo no" }));
    let shown = app.approvals(1).await.remove(0);
    app.ui("approval.answer", json!({ "id": shown["id"], "approve": false })).await;
    let (text, error) = call.await.unwrap();
    assert!(error && text.contains("[error: user_denied]"), "{text}");

    // Refused by the guard, or unknown: the user is not asked at all.
    let (text, error) = client.call("ssh_run", json!({ "host": "box", "command": "rm -rf /etc" })).await;
    assert!(error && text.contains("[error: policy_denied]"), "{text}");
    let hidden = client.call("ssh_run", json!({ "host": "secret-box", "command": "id" })).await.0;
    let unknown = client.call("ssh_run", json!({ "host": "secret-bax", "command": "id" })).await.0;
    assert_eq!(hidden.replace("secret-box", "secret-bax"), unknown);

    let states: Vec<String> = app.service.state()["activity"].as_array().unwrap().iter().map(|event| event["state"].as_str().unwrap().to_string()).collect();
    assert_eq!(states, ["policy_denied", "user_denied", "ok"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn hiding_a_host_takes_it_away_at_once() {
    let Some(sshd) = sshd() else { return };
    let app = App::new().await;
    let id = app.add_host(&sshd, "box", false).await;
    app.add_host(&sshd, "other", false).await;
    let (client, second) = (app.client().await, app.client().await);
    let run = |alias: &str| json!({ "host": alias, "command": "echo hi" });
    for alias in ["box", "other"] {
        let call = client.start("ssh_run", run(alias));
        let asked = app.approvals(1).await[0]["id"].clone();
        app.ui("approval.answer", json!({ "id": asked, "approve": true, "remember": true })).await;
        assert!(!call.await.unwrap().1);
    }
    let waiting = second.start("ssh_run", run("box"));
    let asked = app.approvals(1).await[0]["id"].clone();

    let before = app.service.core.vault.read(|contents| contents.hosts[0].clone()).unwrap();
    app.ui("host.hide", json!({ "id": id, "hidden": true })).await;
    let after = app.service.core.vault.read(|contents| contents.hosts[0].clone()).unwrap();
    assert!(after.hidden && after.host_key.is_some() && after.host_key == before.host_key && after.key_id == before.key_id);
    let refused = client.call("ssh_run", run("box")).await;
    let unknown = client.call("ssh_run", run("bax")).await;
    assert_eq!((refused.0.replace("box", "bax"), refused.1), (unknown.0, true));
    let listed = client.call("ssh_hosts", json!({})).await.0.replace("test box", "");
    assert!(listed.contains("other") && !listed.contains("box"), "{listed}");
    // Allowing what waited since before does not reach it either.
    app.ui("approval.answer", json!({ "id": asked, "approve": true })).await;
    assert!(waiting.await.unwrap().1);
    assert!(client.call("ssh_run", run("other")).await.0.ends_with("hi\n"), "still allowed on the other host");

    app.ui("host.hide", json!({ "id": id, "hidden": false })).await;
    let call = client.start("ssh_run", run("box"));
    app.approvals(1).await;
    call.abort();
    assert_eq!(app.refused("host.hide", json!({ "id": "none", "hidden": true })).await, "missing");
}

/// Another name or note leaves what was allowed, and the connection, as they are.
#[tokio::test(flavor = "multi_thread")]
async fn renaming_a_host_keeps_its_connection_and_what_was_allowed() {
    let Some(sshd) = sshd() else { return };
    let app = App::new().await;
    let id = app.add_host(&sshd, "box", false).await;
    let client = app.client().await;
    let run = |alias: &str, command: &str| json!({ "host": alias, "command": command });
    // The port on this side is another one for each connection.
    let port = "echo ${SSH_CONNECTION% * *}";
    let call = client.start("ssh_run", run("box", port));
    let asked = app.approvals(1).await[0]["id"].clone();
    app.ui("approval.answer", json!({ "id": asked, "approve": true, "remember": true })).await;
    let (first, _) = call.await.unwrap();

    let form = |change: Value| {
        let host = app.service.state()["hosts"][0].clone();
        let mut form = json!({ "id": id });
        for field in ["alias", "host", "port", "user", "auth", "keyId", "jumpId", "remark", "hidden"] {
            form[field] = change.get(field).unwrap_or(&host[field]).clone();
        }
        form
    };
    app.ui("host.save", form(json!({ "alias": "new-name", "remark": "another note" }))).await;
    let listed = client.call("ssh_hosts", json!({})).await.0;
    assert!(listed.contains("- new-name → ") && listed.contains("[ready]") && !listed.contains("box"), "{listed}");
    let (second, _) = client.call("ssh_run", run("new-name", port)).await;
    assert_eq!(second.replace("[note] new-name: another note", "[note] box: test box"), first, "the same connection, without asking");
    assert_eq!(app.service.core.pool.status(&id).unwrap().connects, 1);
    let (text, error) = client.call("ssh_run", run("box", "echo hi")).await;
    assert!(error && text.contains("known hosts: new-name"), "{text}");

    // Anything else about it asks again.
    app.ui("host.save", form(json!({ "host": "localhost" }))).await;
    let call = client.start("ssh_run", run("new-name", "echo hi"));
    app.approvals(1).await;
    call.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_locked_vault_asks_to_be_unlocked() {
    let Some(sshd) = sshd() else { return };
    let app = App::new().await;
    app.add_host(&sshd, "box", false).await;
    let host_state = app.service.state()["hosts"].clone();
    assert!(!host_state.to_string().contains("PRIVATE KEY"));
    app.ui("settings.save", json!({ "approval": "password" })).await;
    let client = app.client().await;
    app.ui("vault.lock", json!({})).await;
    assert_eq!(app.service.state()["hosts"], json!([]));

    let call = client.start("ssh_run", json!({ "host": "box", "command": "echo hi" }));
    assert_eq!(app.approvals(1).await[0]["kind"], "unlock");
    assert_eq!(app.refused("vault.unlock", json!({ "password": "wrong password" })).await, "bad_password");
    app.ui("vault.unlock", json!({ "password": PASSWORD })).await;
    let shown = loop {
        let shown = app.approvals(1).await.remove(0);
        if shown["kind"] == "operation" {
            break shown;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let answer = |password: Value| json!({ "id": shown["id"], "approve": true, "password": password });
    assert_eq!(app.refused("approval.answer", answer(Value::Null)).await, "need_password");
    assert_eq!(app.refused("approval.answer", answer(json!("wrong password"))).await, "bad_password");
    app.ui("approval.answer", answer(json!(PASSWORD))).await;
    assert!(call.await.unwrap().0.ends_with("hi\n"));

    // A PIN does here, and the wrong one does not.
    assert_eq!(app.refused("vault.setPin", json!({ "password": "wrong password", "pin": "4829" })).await, "bad_password");
    app.ui("vault.setPin", json!({ "password": PASSWORD, "pin": "4829" })).await;
    let call = client.start("ssh_run", json!({ "host": "box", "command": "echo pin" }));
    let id = app.approvals(1).await[0]["id"].clone();
    assert_eq!(app.refused("approval.answer", json!({ "id": id, "approve": true, "pin": "4820" })).await, "bad_pin");
    app.ui("approval.answer", json!({ "id": id, "approve": true, "pin": "4829" })).await;
    assert!(call.await.unwrap().0.ends_with("pin\n"));
    // Also to open the vault again.
    app.ui("vault.lock", json!({})).await;
    assert_eq!((&app.service.state()["pinDigits"], &app.service.state()["settings"]), (&json!(4), &Value::Null));
    app.ui("vault.unlock", json!({ "pin": "4829" })).await;
    // To be asked less often, and for another PIN.
    assert_eq!(app.refused("settings.save", json!({ "approval": "off", "pin": "4820" })).await, "bad_pin");
    assert_eq!(app.refused("settings.save", json!({ "approval": "off", "password": "4829" })).await, "bad_password");
    app.ui("settings.save", json!({ "approval": "off", "pin": "4829" })).await;
    app.ui("settings.save", json!({ "approval": "password" })).await;
    assert_eq!(app.refused("vault.setPin", json!({ "pin": "135790" })).await, "bad_password");
    assert_eq!(app.refused("vault.setPin", json!({ "current": "4820", "pin": "135790" })).await, "bad_pin");
    app.ui("vault.setPin", json!({ "current": "4829", "pin": "135790" })).await;
    assert_eq!(app.service.state()["pinDigits"], json!(6));
    // But not to take everything away, nor to become the owner.
    let keys = app.ui("backup.keys", json!({})).await;
    let mut save = json!({ "path": app.dir.path().join("x.backup"), "first": keys["first"], "second": keys["second"], "password": "135790", "pin": "135790" });
    assert_eq!(app.refused("backup.save", save.clone()).await, "bad_password");
    save.as_object_mut().unwrap().remove("password");
    assert_eq!(app.refused("backup.save", save).await, "invalid");
    assert_eq!(app.refused("vault.changePassword", json!({ "current": "135790", "next": "another password" })).await, "bad_password");
    assert!(!app.dir.path().join("x.backup").exists());
    app.ui("vault.clearPin", json!({})).await;
    assert_eq!(app.service.state()["pinDigits"], Value::Null);

    // Asking less needs the master password; asking more does not.
    assert_eq!(app.refused("settings.save", json!({ "approval": "off" })).await, "need_password");
    app.ui("settings.save", json!({ "approval": "off", "password": PASSWORD })).await;
    assert_eq!(client.call("ssh_run", json!({ "host": "box", "command": "echo free" })).await.0, "[note] box: test box\nfree\n");

    // Locking refuses what waits.
    app.ui("settings.save", json!({ "approval": "ask" })).await;
    let call = client.start("ssh_run", json!({ "host": "box", "command": "echo hi" }));
    app.approvals(1).await;
    app.ui("vault.lock", json!({})).await;
    assert!(call.await.unwrap().1);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_can_cover_what_follows() {
    let Some(sshd) = sshd() else { return };
    let app = App::new().await;
    app.add_host(&sshd, "box", false).await;
    let (client, other) = (app.client().await, app.client().await);
    // Being asked less often takes the master password as well.
    for less in [json!({ "approval": "off" }), json!({ "grantMinutes": 60 })] {
        assert_eq!(app.refused("settings.save", less).await, "need_password");
    }
    assert_eq!(app.refused("settings.save", json!({ "grantMinutes": 0 })).await, "invalid");
    assert_eq!(app.refused("settings.save", json!({ "grantMinutes": 100_000, "password": PASSWORD })).await, "invalid");
    app.ui("settings.save", json!({ "grantMinutes": 60, "password": PASSWORD })).await;

    let run = json!({ "host": "box", "command": "echo hi" });
    let call = client.start("ssh_run", run.clone());
    let id = app.approvals(1).await[0]["id"].clone();
    app.ui("approval.answer", json!({ "id": id, "approve": true, "remember": true })).await;
    assert!(call.await.unwrap().0.ends_with("hi\n"));
    // The same session goes on; another one is asked about.
    assert!(client.call("ssh_run", json!({ "host": "box", "command": "echo more" })).await.0.ends_with("more\n"));
    let call = other.start("ssh_run", run.clone());
    let id = app.approvals(1).await[0]["id"].clone();
    app.ui("approval.answer", json!({ "id": id, "approve": true })).await;
    call.await.unwrap();
    // Without "remember" the next one is asked about again.
    let call = other.start("ssh_run", run.clone());
    app.approvals(1).await;
    call.abort();
    app.approvals(0).await;
    // Any change of the settings ends what was allowed.
    app.ui("settings.save", json!({ "grantMinutes": 5 })).await;
    let call = client.start("ssh_run", run);
    app.approvals(1).await;
    call.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn sessions_files_and_background_work() {
    let Some(sshd) = sshd() else { return };
    let app = App::new().await;
    app.add_host(&sshd, "box", false).await;
    app.ui("settings.save", json!({ "approval": "off", "password": PASSWORD })).await;
    let (client, other) = (app.client().await, app.client().await);
    client.call("ssh_run", json!({ "host": "box", "command": "cd /usr", "session": "main" })).await;
    let (text, _) = client.call("ssh_run", json!({ "host": "box", "command": "pwd", "session": "main" })).await;
    assert_eq!(text, "[note] box: test box\n/usr\n[session main: /usr]");
    assert!(!other.call("ssh_run", json!({ "host": "box", "command": "pwd", "session": "main" })).await.0.contains("/usr\n"));
    // The guard knows the session's directory.
    assert!(client.call("ssh_run", json!({ "host": "box", "command": "rm -rf bin", "session": "main" })).await.0.contains("policy_denied"));

    let (text, error) = client.call("ssh_run", json!({ "host": "box", "command": "echo out; echo oops >&2; exit 3" })).await;
    assert_eq!((text.as_str(), error), ("[note] box: test box\nout\n[stderr]\noops\n[exit code 3]", false));
    let (text, _) = client.call("ssh_run", json!({ "host": "box", "command": "sleep 0.1", "background": true })).await;
    assert!(text.contains("[started] pid="), "{text}");

    // An argument that would be ignored is refused, before anything runs.
    let marker = app.dir.path().join("ran");
    let command = format!("touch {}", marker.display());
    for (more, says) in [
        (json!({ "cwd": "/srv" }), "no argument \"cwd\"; it takes "),
        (json!({ "session": "main", "background": true }), "leave session out"),
        (json!({ "expectedMs": "10m" }), "expectedMs must be a number"),
    ] {
        let mut args = json!({ "host": "box", "command": command });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let (text, error) = client.call("ssh_run", args).await;
        assert!(error && text.contains(says) && text.contains("[error: invalid_argument]"), "{text}");
    }
    assert!(!marker.exists());
    let (text, error) = client.call("ssh_run", json!({ "host": "box", "command": "echo hi", "expectedMs": "2000", "session": null, "cwd": null })).await;
    assert!(!error && text.ends_with("hi\n"), "{text}");
    assert!(!client.call("ssh_hosts", json!({ "random_string": "x" })).await.1);

    let (local, remote) = (app.dir.path().parent().unwrap().join(format!("{}.txt", free_port())), sshd.dir.path().join("deep/file.txt"));
    std::fs::write(&local, "hello").unwrap();
    let args = |direction: &str, local: &std::path::Path| json!({ "direction": direction, "host": "box", "localPath": local, "remotePath": remote });
    let (text, error) = client.call("ssh_transfer", args("upload", &local)).await;
    assert!(!error && text.contains("uploaded 5 bytes"), "{text}");
    assert_eq!(std::fs::read_to_string(&remote).unwrap(), "hello");
    // A relative path is judged from the home. (Nobody can make a file there, should it get through.)
    let climbing = json!({ "direction": "upload", "host": "box", "localPath": local, "remotePath": "../../proc/ssh-helper-test" });
    let (text, error) = client.call("ssh_transfer", climbing).await;
    assert!(error && text.contains("[error: policy_denied]"), "{text}");
    // `~/` is the home, not a directory of that name; from there, up to the root and down again.
    let from_home = json!({ "direction": "download", "host": "box", "localPath": local, "remotePath": format!("~/{}{}", "../".repeat(12), remote.display()) });
    let (text, error) = client.call("ssh_transfer", from_home).await;
    assert!(!error && text.contains("downloaded 5 bytes"), "{text}");
    std::fs::remove_file(&local).unwrap();
    let own = client.call("ssh_transfer", args("download", &app.dir.path().join("vault.json"))).await;
    assert!(own.1 && own.0.contains("[error: local_path]"), "{}", own.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_gives_up_takes_its_request_along() {
    let Some(sshd) = sshd() else { return };
    let app = App::new().await;
    app.add_host(&sshd, "box", false).await;
    let client = app.client().await;
    // The connection breaks while the user is still thinking.
    let call = client.start("ssh_run", json!({ "host": "box", "command": "echo a" }));
    app.approvals(1).await;
    call.abort();
    app.approvals(0).await;
    // The client says so.
    let call = client.start("ssh_run", json!({ "host": "box", "command": "echo b" }));
    app.approvals(1).await;
    client.post(json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 7 } })).await;
    app.approvals(0).await;
    call.abort();
    // The session ends.
    let _call = client.start("ssh_run", json!({ "host": "box", "command": "echo c" }));
    app.approvals(1).await;
    let ended = client.http.delete(&client.url).bearer_auth(&client.token).header("mcp-session-id", client.session.as_deref().unwrap()).send().await.unwrap();
    assert_eq!(ended.status(), 204);
    app.approvals(0).await;
    assert_eq!(client.post(json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" })).await.status(), 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn hosts_and_keys_are_checked() {
    let app = App::new().await;
    let host = |alias: &str, extra: Value| {
        let mut host = json!({ "alias": alias, "host": "192.0.2.1", "port": 22, "user": "root", "auth": "agent" });
        host.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        host
    };
    let first = app.ui("host.save", host("a", json!({}))).await["id"].clone();
    assert_eq!(app.refused("host.save", host("A", json!({}))).await, "alias");
    assert_eq!(app.refused("host.save", host("b c", json!({}))).await, "alias");
    assert_eq!(app.refused("host.save", host("b", json!({ "auth": "key" }))).await, "key");
    assert_eq!(app.refused("host.save", host("b", json!({ "auth": "password" }))).await, "password");
    let second = app.ui("host.save", host("b", json!({ "auth": "password", "password": "hunter22", "jumpId": first }))).await["id"].clone();
    assert!(!app.service.state().to_string().contains("hunter22"));
    // An edit without a password keeps the saved one.
    app.ui("host.save", host("b2", json!({ "id": second, "auth": "password", "jumpId": first }))).await;
    assert_eq!(app.refused("host.save", host("a", json!({ "id": first, "jumpId": second }))).await, "jump");
    assert_eq!(app.refused("host.delete", json!({ "id": first })).await, "in_use");
    app.ui("host.delete", json!({ "id": second })).await;
    app.ui("host.delete", json!({ "id": first })).await;

    assert_eq!(app.refused("key.generate", json!({ "name": "k", "kind": "dsa" })).await, "invalid");
    app.ui("key.generate", json!({ "name": "old", "kind": "rsa2048" })).await;
    assert_eq!(app.service.state()["keys"][0]["type"], "ssh-rsa");
    let key = app.ui("key.generate", json!({ "name": "k" })).await["id"].clone();
    let user = app.ui("host.save", host("c", json!({ "auth": "key", "keyId": key }))).await["id"].clone();
    assert_eq!(app.refused("key.delete", json!({ "id": key })).await, "in_use");
    app.ui("host.delete", json!({ "id": user })).await;
    app.ui("key.delete", json!({ "id": key })).await;
    assert_eq!(app.refused("key.import", json!({ "name": "x", "text": "nonsense" })).await, "key_unreadable");
    assert_eq!(app.refused("server.port", json!({ "port": 80 })).await, "port");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_git_key_in_two_configs_is_one_line() {
    let app = App::new().await;
    let mut made = Vec::new();
    for name in ["shared", "other"] {
        let id = app.ui("key.generate", json!({ "name": name })).await["id"].clone();
        made.push(app.service.core.vault.read(|contents| contents.keys[0].private_key.to_string()).unwrap());
        app.ui("key.delete", json!({ "id": id })).await;
    }
    let home = |source: &str, config: &str, files: &[(&str, &str)]| {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".ssh")).unwrap();
        std::fs::write(dir.path().join(".ssh/config"), config).unwrap();
        for (name, text) in files {
            std::fs::write(dir.path().join(".ssh").join(name), text).unwrap();
        }
        let home = Home { source: source.into(), dir: dir.path().into(), root: None, distro: None, user: "me".into() };
        (dir, home)
    };
    let hidden = "-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\n";
    let site = |name: &str, file: &str| format!("Host {name}\n User git\n IdentityFile ~/.ssh/{file}\n");
    let web = "Host web\n HostName 192.0.2.1\n IdentityFile ~/.ssh/a\n";
    let (_one, first) = home(
        "one",
        &[site("gitee.com", "a"), web.into(), site("gitlab.com", "locked"), site("codeberg.org", "gone")].concat(),
        &[("a", &made[0]), ("locked", hidden)],
    );
    // The same key under another name and with other line ends, and for one more site.
    let (_two, second) = home(
        "two",
        &[site("gitee.com", "b"), site("github.com", "b"), site("bitbucket.org", "c"), web.into(), site("gitlab.com", "locked"), site("codeberg.org", "gone")].concat(),
        &[("b", &made[0].replace('\n', "\r\n")), ("c", &made[1]), ("locked", hidden)],
    );
    *app.service.homes.lock().unwrap() = Some(vec![first, second]);

    let shown = |found: &Value| -> Vec<(String, String, bool)> {
        let text = |value: &Value| value.as_str().unwrap().to_string();
        found.as_array().unwrap().iter().map(|line| (text(&line["alias"]), text(&line["source"]), line["exists"].as_bool().unwrap())).collect()
    };
    let line = |alias: &str, source: &str, exists: bool| (alias.to_string(), source.to_string(), exists);
    let list = |saved: bool| {
        vec![
            line("gitee.com、github.com", "one、two", saved),
            line("web", "one", false),
            line("gitlab.com", "one、two", false),
            // Files that cannot be read are not known to be the same.
            line("codeberg.org", "one", false),
            line("bitbucket.org", "two", false),
            line("web", "two", false),
            line("codeberg.org", "two", false),
        ]
    };
    assert_eq!(shown(&app.ui("import.scan", json!({})).await), list(false));

    let done = app.ui("import.apply", json!({ "items": [0, 2] })).await;
    assert_eq!((&done["added"], &done["keys"]), (&json!(0), &json!(1)));
    assert_eq!(done["warnings"].as_array().unwrap().len(), 1, "{done}");
    let keys = app.service.state()["keys"].clone();
    assert_eq!((keys.as_array().unwrap().len(), &keys[0]["sites"]), (1, &json!(["gitee.com", "github.com"])));
    assert_eq!(shown(&app.ui("import.scan", json!({})).await), list(true));

    // Saved, but not known to be for these sites: there is something to import.
    app.service.core.vault.update(|contents| {
        contents.keys[0].sites.truncate(1);
        Ok::<(), ssh_core::vault::VaultError>(())
    }).unwrap();
    assert_eq!(shown(&app.ui("import.scan", json!({})).await), list(false));
}

/// The SSH config keeps the old name of a host renamed here.
#[tokio::test(flavor = "multi_thread")]
async fn a_renamed_host_is_still_known_in_the_ssh_config() {
    let app = App::new().await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(".ssh")).unwrap();
    let config = dir.path().join(".ssh/config");
    let jump = "Host gate\n HostName 192.0.2.1\n User me\n";
    let inner = "Host inner\n HostName 192.0.2.5\n User me\n ProxyJump gate\n";
    std::fs::write(&config, format!("{jump}{inner}")).unwrap();
    *app.service.homes.lock().unwrap() = Some(vec![Home { source: "here".into(), dir: dir.path().into(), root: None, distro: None, user: "me".into() }]);
    let scan = async || {
        let found = app.ui("import.scan", json!({})).await;
        let lines = found.as_array().unwrap().iter();
        lines.map(|line| format!("{} {} {}", line["alias"].as_str().unwrap(), line["exists"], line["savedAs"].as_str().unwrap_or("-"))).collect::<Vec<_>>()
    };
    let id = |alias: &str| app.service.state()["hosts"].as_array().unwrap().iter().find(|host| host["alias"] == alias).unwrap()["id"].clone();
    let jump_of = |alias: &str| app.service.state()["hosts"].as_array().unwrap().iter().find(|host| host["alias"] == alias).unwrap()["jumpId"].clone();
    let rename = async |from: &str, to: &str, host: &str, jump: Value| {
        app.ui("host.save", json!({ "id": id(from), "alias": to, "host": host, "port": 22, "user": "me", "auth": "agent", "jumpId": jump })).await;
    };

    assert_eq!(scan().await, ["gate false -", "inner false -"]);
    app.ui("import.apply", json!({ "items": [0] })).await;
    assert_eq!(scan().await, ["gate true -", "inner false -"]);
    rename("gate", "front", "192.0.2.1", Value::Null).await;
    assert_eq!(scan().await, ["gate true front", "inner false -"]);

    // What goes through it finds it under its new name; it is not added again.
    let done = app.ui("import.apply", json!({ "items": [0, 1] })).await;
    assert_eq!((&done["added"], &done["warnings"]), (&json!(1), &json!(["gate：已导入为 front，已跳过"])));
    assert_eq!(jump_of("inner"), id("front"));
    rename("inner", "deep", "192.0.2.5", id("front")).await;
    assert_eq!(scan().await, ["gate true front", "inner true deep"]);

    // The same address behind no jump host is another machine.
    let other = "Host direct\n HostName 192.0.2.5\n User me\n";
    std::fs::write(&config, format!("{jump}{inner}{other}")).unwrap();
    assert_eq!(scan().await, ["gate true front", "inner true deep", "direct false -"]);

    // Two copies: what is deleted here stays there, and can be imported again.
    let before = std::fs::read_to_string(&config).unwrap();
    app.ui("host.delete", json!({ "id": id("deep") })).await;
    assert_eq!(std::fs::read_to_string(&config).unwrap(), before);
    assert_eq!(scan().await, ["gate true front", "inner false -", "direct false -"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn importing_says_which_hosts_need_a_proxy_command() {
    let app = App::new().await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(".ssh")).unwrap();
    let host = |alias: &str, last: u8, more: &str| format!("Host {alias}\n HostName 192.0.2.{last}\n User me\n{more}");
    let proxy = " ProxyCommand cloudflared access ssh --hostname %h\n";
    let config = [host("one", 1, proxy), host("plain", 2, ""), host("two", 3, proxy), format!("Host github.com\n User git\n{proxy}")].concat();
    std::fs::write(dir.path().join(".ssh/config"), config).unwrap();
    *app.service.homes.lock().unwrap() = Some(vec![Home { source: "here".into(), dir: dir.path().into(), root: None, distro: None, user: "me".into() }]);

    let found = app.ui("import.scan", json!({})).await;
    assert_eq!(found.as_array().unwrap().iter().map(|line| line["proxy"].as_bool().unwrap()).collect::<Vec<_>>(), [true, false, true, true]);
    let done = app.ui("import.apply", json!({ "items": [0, 1, 2] })).await;
    let warnings = done["warnings"].as_array().unwrap();
    assert_eq!((&done["added"], warnings.len()), (&json!(3), 1), "{done}");
    assert!(warnings[0].as_str().unwrap().starts_with("one、two：不支持配置里的 ProxyCommand"), "{done}");
    // Skipped the second time, so there is nothing to set up.
    let again = app.ui("import.apply", json!({ "items": [0] })).await;
    assert_eq!(again["warnings"], json!(["one：别名已存在，已跳过"]));
}

#[tokio::test(flavor = "multi_thread")]
async fn renames_a_key_and_nothing_else_of_it() {
    let app = App::new().await;
    let id = app.ui("key.generate", json!({ "name": "old" })).await["id"].clone();
    let before = app.service.state()["keys"][0].clone();
    for name in ["  ", "a\nb", &"x".repeat(65)] {
        assert_eq!(app.refused("key.rename", json!({ "id": id, "name": name })).await, "name");
    }
    assert_eq!(app.refused("key.rename", json!({ "id": "none", "name": "new" })).await, "missing");
    assert_eq!(app.service.state()["keys"][0], before);
    app.ui("key.rename", json!({ "id": id, "name": " 新 名字 " })).await;
    let mut after = before;
    after["name"] = json!("新 名字");
    assert_eq!(app.service.state()["keys"][0], after);
}

/// A key for a git server goes from one computer to the next: found in the SSH
/// config, saved in a backup, restored elsewhere, and put back in its place.
#[tokio::test(flavor = "multi_thread")]
async fn a_backup_brings_a_git_key_to_another_computer() {
    let home = |dir: &tempfile::TempDir| Home { source: "here".into(), dir: dir.path().into(), root: None, distro: None, user: "me".into() };
    let old = App::new().await;
    let made = old.ui("key.generate", json!({ "name": "seed" })).await["id"].clone();
    let private = old.service.core.vault.read(|contents| contents.keys[0].private_key.to_string()).unwrap();
    old.ui("key.delete", json!({ "id": made })).await;

    let old_home = tempfile::tempdir().unwrap();
    std::fs::create_dir(old_home.path().join(".ssh")).unwrap();
    std::fs::write(old_home.path().join(".ssh/github_key"), &private).unwrap();
    std::fs::write(old_home.path().join(".ssh/config"), "Host github.com\n HostName ssh.github.com\n Port 443\n User git\n IdentityFile ~/.ssh/github_key\nHost web\n HostName 192.0.2.1\n").unwrap();
    *old.service.homes.lock().unwrap() = Some(vec![home(&old_home)]);
    let found = old.ui("import.scan", json!({})).await;
    assert_eq!((&found[0]["site"], &found[1]["site"]), (&json!(true), &json!(false)));
    let done = old.ui("import.apply", json!({ "items": [0, 1] })).await;
    assert_eq!((&done["added"], &done["keys"]), (&json!(1), &json!(1)));
    let key = old.service.state()["keys"][0].clone();
    assert_eq!((&key["file"], &key["sites"]), (&json!("github_key"), &json!(["github.com"])));

    let backup = old.dir.path().join("mine.backup");
    let keys = old.ui("backup.keys", json!({})).await;
    let (first, second) = (&keys["first"], &keys["second"]);
    let save = |password: &str| json!({ "path": backup, "first": first, "second": second, "password": password });
    assert_eq!(old.refused("backup.save", save("wrong password")).await, "bad_password");
    assert!(!backup.exists());
    old.ui("backup.save", save(PASSWORD)).await;
    let saved = std::fs::read_to_string(&backup).unwrap();
    assert!(!saved.contains("github") && !saved.contains("PRIVATE KEY"));

    // The next computer, already set up with another password.
    let new = App::new().await;
    new.ui("vault.changePassword", json!({ "current": PASSWORD, "next": "another password" })).await;
    assert_eq!(new.refused("backup.restore", json!({ "path": new.dir.path().join("settings.json"), "first": first, "second": second })).await, "not_backup");
    assert_eq!(new.ui("backup.look", json!({ "path": backup })).await, json!({ "keys": true }));
    assert_eq!(new.ui("backup.look", json!({ "path": new.dir.path().join("vault.json") })).await, json!({ "keys": false }));
    assert_eq!(new.refused("backup.restore", json!({ "path": backup, "first": first, "second": "not this one" })).await, "bad_backup_keys");
    assert!(new.service.state()["hosts"].as_array().unwrap().is_empty());
    let kept = new.ui("backup.restore", json!({ "path": backup, "first": first, "second": second })).await["kept"].as_str().unwrap().to_string();
    assert!(new.dir.path().join(kept).exists(), "what was there before is kept");
    let state = new.service.state();
    assert_eq!((&state["vault"], &state["hosts"][0]["alias"]), (&json!("open"), &json!("web")));
    // Clients set up with the old computer's token get in here.
    assert_eq!(new.ui("token.get", json!({})).await["token"], old.token);
    let moved = Client { http: reqwest::Client::new(), url: new.url.clone(), token: old.token.clone(), session: None };
    assert_eq!(moved.post(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} })).await.status(), 200);

    let new_home = tempfile::tempdir().unwrap();
    *new.service.homes.lock().unwrap() = Some(vec![home(&new_home)]);
    let order = |more: Value| {
        let mut order = json!({ "id": key["id"], "place": 0, "file": "github_key", "sites": "github.com" });
        order.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        order
    };
    assert_eq!(new.refused("key.plan", order(json!({}))).await, "place");
    assert_eq!(new.ui("key.places", json!({})).await[0]["source"], "here");
    for file in ["", "config", "../x", "a b", ".x", "k.pub", "a/b", "a\\b"] {
        assert_eq!(new.refused("key.plan", order(json!({ "file": file }))).await, "file", "{file}");
    }
    assert_eq!(new.refused("key.plan", order(json!({ "sites": "*" }))).await, "sites");
    let plan = new.ui("key.plan", order(json!({}))).await;
    assert!(!plan.to_string().contains("PRIVATE KEY"));
    let config = plan["config"].as_str().unwrap();
    assert!(config.contains("Host github.com\n    HostName ssh.github.com\n    Port 443\n"));
    assert_eq!(new.refused("key.install", order(json!({ "config": config }))).await, "need_password");
    assert_eq!(new.refused("key.install", order(json!({ "config": config, "password": "wrong password" }))).await, "bad_password");
    // A PIN does as well.
    new.ui("vault.setPin", json!({ "password": PASSWORD, "pin": "4829" })).await;
    assert_eq!(new.refused("key.install", order(json!({ "config": config, "pin": "4820" }))).await, "bad_pin");
    assert!(!new_home.path().join(".ssh").exists());
    new.ui("key.install", order(json!({ "config": config, "pin": "4829" }))).await;
    assert_eq!(std::fs::read_to_string(new_home.path().join(".ssh/github_key")).unwrap().trim(), private.trim());
    assert_eq!(new.ui("key.plan", order(json!({}))).await, json!({ "installed": true, "config": "", "kept": [] }));

    // OpenSSH itself reads the result.
    let ssh = new_home.path().join(".ssh");
    let shown = std::process::Command::new("ssh").arg("-F").arg(ssh.join("config")).args(["-G", "github.com"]).output();
    if let Ok(shown) = shown {
        let shown = String::from_utf8_lossy(&shown.stdout).into_owned();
        assert!(shown.contains("hostname ssh.github.com\n") && shown.contains("port 443\n") && shown.contains("user git\n"), "{shown}");
        let public = std::process::Command::new("ssh-keygen").args(["-y", "-f"]).arg(ssh.join("github_key")).output().unwrap();
        assert!(public.status.success(), "{}", String::from_utf8_lossy(&public.stderr));
    }

    // A vault that cannot be read is replaced by a backup too.
    let broken = tempfile::tempdir().unwrap();
    std::fs::write(broken.path().join("vault.json"), "{").unwrap();
    let service = Service::new(broken.path().into(), None);
    assert_eq!(service.state()["vault"], "corrupt");
    service.handle("backup.restore", json!({ "path": backup, "first": first, "second": second })).await.unwrap();
    assert_eq!(service.state()["vault"], "open");
}

/// A terminal as the window sees it.
struct Term {
    app: App,
    id: String,
    shown: tokio::sync::mpsc::UnboundedReceiver<Value>,
}

impl Term {
    async fn new(sshd: &Sshd) -> Self {
        let app = App::new().await;
        let id = app.add_host(sshd, "box", true).await;
        let (window, shown) = tokio::sync::mpsc::unbounded_channel();
        app.service.core.terminals.show_in(window);
        Term { app, id, shown }
    }

    async fn open(&self, term: u64) {
        self.app.ui("term.open", json!({ "term": term, "id": self.id, "cols": 90, "rows": 30 })).await;
    }

    /// Opens it with a plain shell that is ready to read: the user's own may
    /// drop what is typed while it starts.
    async fn open_plain(&mut self, term: u64) {
        self.open(term).await;
        self.note("term.input", json!({ "term": term, "text": "exec sh -c 'echo rea\"\"dy; exec sh'\r" }));
        self.until(term, "ready").await;
    }

    fn note(&self, method: &str, params: Value) {
        assert!(self.app.service.note(method, &params));
    }

    async fn next(&mut self) -> Option<Value> {
        tokio::time::timeout(Duration::from_secs(10), self.shown.recv()).await.ok().flatten().map(|message| {
            assert_eq!(message["event"], "terminal");
            message["data"].clone()
        })
    }

    /// Reads on, as the window does, until `text` was shown.
    async fn until(&mut self, term: u64, text: &str) -> String {
        let mut all = String::new();
        while !all.contains(text) {
            let data = self.next().await.unwrap_or_else(|| panic!("no {text:?} in {all:?}"));
            self.note("term.taken", json!({ "term": data["term"] }));
            // Another one may still have something to say.
            if data["term"] == term {
                all += data["text"].as_str().unwrap_or_else(|| panic!("ended after {all:?}: {data}"));
            }
        }
        all
    }

    async fn ended(&mut self) -> Value {
        while let Some(data) = self.next().await {
            if !data["end"].is_null() {
                return data["end"].clone();
            }
        }
        panic!("it did not end");
    }

    /// The states of what the activity list has, newest first, once none of it runs.
    async fn settled(&self) -> Vec<Value> {
        for _ in 0..200 {
            let events = self.app.service.state()["activity"].as_array().unwrap().clone();
            if events.iter().all(|event| event["state"] != "running") {
                return events;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("still running: {}", self.app.service.state()["activity"]);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_user_types_in_a_terminal() {
    let Some(sshd) = sshd() else { return };
    let mut term = Term::new(&sshd).await;
    term.open_plain(1).await;
    // Not asked about, not kept from a hidden host, and listed as the user's own.
    let state = term.app.service.state();
    assert_eq!(state["approvals"], json!([]));
    assert_eq!((&state["activity"][0]["tool"], &state["activity"][0]["client"], &state["activity"][0]["state"]), (&json!("terminal"), &json!("你"), &json!("running")));

    // The echo has the sum unsolved: only the answer matches. Every key is a message of its own.
    for key in "stty size; echo 终端-$((40+2)) $TERM\r".chars() {
        term.note("term.input", json!({ "term": 1, "text": key.to_string() }));
    }
    let shown = term.until(1, "终端-42 xterm-256color").await;
    assert!(shown.contains("30 90"), "{shown}");
    term.note("term.size", json!({ "term": 1, "cols": 120, "rows": 40 }));
    term.note("term.input", json!({ "term": 1, "text": "stty size\r" }));
    term.until(1, "40 120").await;

    term.note("term.input", json!({ "term": 1, "text": "exit 3\r" }));
    assert_eq!(term.ended().await, json!({ "lost": false, "code": 3 }));
    let events = term.settled().await;
    assert_eq!((events.len(), &events[0]["state"]), (1, &json!("ok")));
    assert!(!events[0].to_string().contains("stty"), "what is typed is not kept");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_flood_waits_for_the_window_and_can_be_stopped() {
    let Some(sshd) = sshd() else { return };
    let mut term = Term::new(&sshd).await;
    term.open_plain(1).await;
    term.note("term.input", json!({ "term": 1, "text": "echo flo''od; yes\r" }));
    term.until(1, "flood").await;
    // Nothing more is taken: only a few messages come, and another terminal on the connection goes on.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let mut ahead = 0;
    while term.shown.try_recv().is_ok() {
        ahead += 1;
    }
    assert!((1..=8).contains(&ahead), "{ahead}");
    term.open_plain(2).await;
    // Ctrl+C gets to the first one, and its shell answers again.
    for _ in 0..ahead {
        term.note("term.taken", json!({ "term": 1 }));
    }
    term.note("term.close", json!({ "term": 2 }));
    term.note("term.input", json!({ "term": 1, "text": "\u{3}" }));
    term.note("term.input", json!({ "term": 1, "text": "echo sto''pped\r" }));
    term.until(1, "stopped").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn terminals_end_with_the_lock_and_the_connection() {
    let Some(sshd) = sshd() else { return };
    let mut term = Term::new(&sshd).await;
    for id in 1..=5 {
        term.open(id).await;
    }
    let order = |id: &str| json!({ "term": 9, "id": id, "cols": 80, "rows": 24 });
    assert_eq!(term.app.refused("term.open", order(&term.id)).await, "too_many");
    term.note("term.close", json!({ "term": 5 }));
    while term.app.service.core.terminals.reserve(9).is_none() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(term.app.refused("term.open", order("none")).await, "missing");

    sshd.drop_connections();
    for _ in 1..=4 {
        assert_eq!(term.ended().await, json!({ "lost": true, "code": null }));
    }
    term.settled().await;
    // The connection comes back for the next one.
    term.open(6).await;
    term.app.ui("vault.lock", json!({})).await;
    assert_eq!(term.app.refused("term.open", order(&term.id)).await, "locked");
    term.app.ui("vault.unlock", json!({ "password": PASSWORD })).await;
    let events = term.settled().await;
    assert_eq!((events.len(), &events[0]["state"], &events[0]["detail"]), (6, &json!("ok"), &json!("")));

    drop(sshd);
    assert_eq!(term.app.refused("term.open", order(&term.id)).await, "connection_refused");
    assert_eq!(term.settled().await[0]["state"], "connection_refused");
}
