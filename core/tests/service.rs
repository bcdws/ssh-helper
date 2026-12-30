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
    assert!(listed.to_string().len() < 3600, "the tool list is part of every conversation: {}", listed.to_string().len());
    assert_eq!(client.post(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).await.status(), 202);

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

    let (local, remote) = (app.dir.path().parent().unwrap().join(format!("{}.txt", free_port())), sshd.dir.path().join("deep/file.txt"));
    std::fs::write(&local, "hello").unwrap();
    let args = |direction: &str, local: &std::path::Path| json!({ "direction": direction, "host": "box", "localPath": local, "remotePath": remote });
    let (text, error) = client.call("ssh_transfer", args("upload", &local)).await;
    assert!(!error && text.contains("uploaded 5 bytes"), "{text}");
    assert_eq!(std::fs::read_to_string(&remote).unwrap(), "hello");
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

#[tokio::test(flavor = "multi_thread")]
async fn deletes_the_files_of_a_key_only_when_asked_and_only_those() {
    let app = App::new().await;
    let made = app.ui("key.generate", json!({ "name": "mine" })).await["id"].clone();
    let other = app.ui("key.generate", json!({ "name": "other" })).await["id"].clone();
    let texts = app.service.core.vault.read(|contents| contents.keys.iter().map(|key| (key.private_key.to_string(), key.public_key.clone())).collect::<Vec<_>>()).unwrap();
    let [(mine, public), (others, others_public)] = &texts[..] else { panic!("two keys") };
    let locked = russh::keys::PrivateKey::from_openssh(mine).unwrap().encrypt(&mut russh::keys::key::safe_rng(), "p").unwrap();
    let locked = locked.to_openssh(russh::keys::ssh_key::LineEnding::LF).unwrap().to_string();

    let dir = tempfile::tempdir().unwrap();
    let ssh = dir.path().join(".ssh");
    std::fs::create_dir_all(dir.path().join("keys")).unwrap();
    std::fs::create_dir(&ssh).unwrap();
    let config = "Host web\n HostName 192.0.2.1\n IdentityFile ~/.ssh/a\nHost db\n IdentityFile ~/keys/far\nHost git\n IdentityFile ~/.ssh/other\n";
    let write = |name: &str, text: &str| std::fs::write(dir.path().join(name), text).unwrap();
    let files = [
        (".ssh/a", mine.replace('\n', "\r\n")),
        (".ssh/a.pub", format!("{public}\n")),
        (".ssh/locked", locked),
        // Not this key's: its private key has another name.
        (".ssh/locked.pub", others_public.clone()),
        ("keys/far", mine.clone()),
        (".ssh/other", others.clone()),
        // One line that is this public key, but it lets it log in.
        (".ssh/authorized_keys", format!("{public}\n")),
        (".ssh/config", config.into()),
    ];
    for (name, text) in &files {
        write(name, text);
    }
    std::os::unix::fs::symlink(dir.path().join("keys/far"), ssh.join("link")).unwrap();
    *app.service.homes.lock().unwrap() = Some(vec![Home { source: "here".into(), dir: dir.path().into(), root: None, distro: None, user: "me".into() }]);
    let there = || files.iter().map(|(name, _)| *name).filter(|name| dir.path().join(name).exists()).collect::<Vec<_>>();
    let everything = there();

    let host = json!({ "alias": "web", "host": "192.0.2.1", "port": 22, "user": "me", "auth": "key", "keyId": made, "remark": "", "hidden": false });
    let first = app.ui("host.save", host.clone()).await["id"].clone();
    assert_eq!(app.refused("host.delete", json!({ "id": first, "files": true })).await, "changed", "nothing was shown yet");
    app.ui("key.files", json!({ "id": other })).await;
    assert_eq!(app.refused("host.delete", json!({ "id": first, "files": true })).await, "changed", "another key was shown");
    assert_eq!(app.service.state()["hosts"].as_array().unwrap().len(), 1);
    let found = app.ui("key.files", json!({ "id": made })).await;
    let shown: Vec<(&str, &Value)> = found.as_array().unwrap().iter().map(|file| (file["path"].as_str().unwrap().rsplit('/').next().unwrap(), &file["users"])).collect();
    assert_eq!(shown, [("a", &json!(["web"])), ("a.pub", &json!([])), ("locked", &json!([])), ("far", &json!(["db"]))]);
    assert_eq!(app.refused("key.delete", json!({ "id": made, "files": true })).await, "in_use");
    assert_eq!(app.ui("host.delete", json!({ "id": first })).await, json!({ "left": [] }));
    assert_eq!(there(), everything, "not asked for");

    // Changed after it was shown: it is not this key any more.
    let second = app.ui("host.save", host).await["id"].clone();
    app.ui("key.files", json!({ "id": made })).await;
    write(".ssh/locked", others);
    let left = app.ui("host.delete", json!({ "id": second, "files": true })).await;
    assert_eq!(left["left"].as_array().unwrap().len(), 1, "{left}");
    assert_eq!(there(), [".ssh/locked", ".ssh/locked.pub", ".ssh/other", ".ssh/authorized_keys", ".ssh/config"]);
    assert_eq!(std::fs::read_to_string(ssh.join("config")).unwrap(), config);
    assert_eq!(app.service.state()["keys"].as_array().unwrap().len(), 2, "the vault keeps the key of a deleted host");

    // A key goes with its files; one that is gone already is no failure.
    write(".ssh/a", mine);
    write(".ssh/a.pub", public);
    app.ui("key.files", json!({ "id": made })).await;
    std::fs::remove_file(ssh.join("a.pub")).unwrap();
    assert_eq!(app.ui("key.delete", json!({ "id": made, "files": true })).await, json!({ "left": [] }));
    assert!(!ssh.join("a").exists());
    assert_eq!(app.service.state()["keys"].as_array().unwrap().len(), 1);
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
