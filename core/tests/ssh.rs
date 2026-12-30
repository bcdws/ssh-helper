//! The pool against a real sshd on this machine.

mod common;

use common::{Pins, Sshd, free_port};
use ssh_core::errors::Code;
use ssh_core::keys;
use ssh_core::pool::{Auth, Connection, Outcome, Pool, Request, Target};
use ssh_core::transfer::{self, Direction, Transfer};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

struct Bench {
    sshd: Sshd,
    pins: Arc<Pins>,
    pool: Pool,
}

impl Bench {
    fn new() -> Option<Self> {
        let sshd = Sshd::start().or_else(|| {
            eprintln!("skipped: no sshd on this machine");
            None
        })?;
        let pins: Arc<Pins> = Default::default();
        Some(Bench { pool: Pool::new(pins.clone()), pins, sshd })
    }

    fn connection(&self) -> Arc<Connection> {
        self.pool.connection(self.sshd.target())
    }
}

fn out(outcome: &Outcome) -> String {
    outcome.stdout.text(32768).0
}

fn err(outcome: &Outcome) -> String {
    outcome.stderr.text(32768).0
}

async fn run(connection: &Arc<Connection>, command: &str) -> Outcome {
    connection.exec(Request::new(command)).await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn runs_commands_over_one_connection() {
    let Some(bench) = Bench::new() else { return };
    let connection = bench.connection();
    let outcome = run(&connection, "echo 中文; echo oops >&2; exit 3").await;
    assert_eq!((out(&outcome).as_str(), err(&outcome).as_str(), outcome.exit_code), ("中文\n", "oops\n", Some(3)));
    let calls: Vec<_> = (0..12)
        .map(|index| {
            let connection = connection.clone();
            tokio::spawn(async move { out(&run(&connection, &format!("echo {index}")).await) })
        })
        .collect();
    for (index, call) in calls.into_iter().enumerate() {
        assert_eq!(call.await.unwrap(), format!("{index}\n"));
    }
    let status = bench.pool.status("h1").unwrap();
    assert_eq!((status.state, status.connects), ("ready", 1));
    assert_eq!(bench.pins.pinned.lock().unwrap().len(), 1, "the host key is remembered once");

    // Another name is the same connection, and the one its errors use from then on.
    connection.note_failure("ssh_run", Code::Error, "on \"local\"");
    let renamed = bench.pool.connection(Target { alias: "renamed".into(), ..bench.sshd.target() });
    assert!(Arc::ptr_eq(&renamed, &connection));
    assert!(bench.pool.status("h1").unwrap().last_failure.is_none());
    let lost = {
        let connection = connection.clone();
        tokio::spawn(async move { connection.exec(Request::new("sleep 7")).await.unwrap_err() })
    };
    tokio::time::sleep(Duration::from_millis(500)).await;
    bench.sshd.drop_connections();
    let lost = lost.await.unwrap();
    assert!(lost.message.starts_with("ssh host \"renamed\" ("), "{}", lost.message);

    let big = run(&connection, "seq 1 400000").await;
    let (text, cut) = big.stdout.text(32768);
    assert!(cut && text.starts_with("1\n2\n") && text.ends_with("400000\n") && text.len() < 33_000);
}

#[tokio::test(flavor = "multi_thread")]
async fn sessions_keep_their_directory_and_variables() {
    let Some(bench) = Bench::new() else { return };
    let connection = bench.connection();
    let main = connection.session("a", "main");
    let outcome = main.run(&connection, Request::new("cd /usr; export WHERE=\"it's here\" API_TOKEN=x; exec 2>/dev/null; echo ok")).await.unwrap();
    assert_eq!((out(&outcome).as_str(), outcome.cwd.as_deref()), ("ok\n", Some("/usr")));
    assert_eq!(main.variables()["WHERE"], "it's here");
    let outcome = main.run(&connection, Request::new("pwd; echo \"$WHERE|$API_TOKEN\"; echo e >&2")).await.unwrap();
    assert_eq!((out(&outcome).as_str(), err(&outcome).as_str()), ("/usr\nit's here|\n", "e\n"));
    // Another caller's `main` is another session.
    let other = connection.session("b", "main").run(&connection, Request::new("echo \"[$WHERE]\"")).await.unwrap();
    assert_eq!(out(&other), "[]\n");
    // The state survives a dropped connection.
    bench.sshd.drop_connections();
    let mut last = None;
    for _ in 0..2 {
        last = Some(main.run(&connection, Request::new("pwd")).await);
        if last.as_ref().unwrap().is_ok() {
            break;
        }
    }
    assert_eq!(out(&last.unwrap().unwrap()), "/usr\n");
    assert_eq!(bench.pool.status("h1").unwrap().connects, 2);
    bench.pool.release("a");
    assert!(connection.peek_session("a", "main").is_none() && connection.peek_session("b", "main").is_some());
}

fn count(pattern: &str) -> usize {
    let found = std::process::Command::new("pgrep").args(["-f", "-x", pattern]).output().unwrap();
    String::from_utf8_lossy(&found.stdout).lines().count()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deadline_or_a_cancel_kills_the_whole_tree() {
    let Some(bench) = Bench::new() else { return };
    let connection = bench.connection();
    run(&connection, "true").await;
    let started = Instant::now();
    let outcome =
        connection.exec(Request { timeout: Duration::from_secs(1), ..Request::new("echo first; sleep 98761 & sleep 98761") }).await.unwrap();
    assert!(outcome.timed_out && started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    assert_eq!(out(&outcome), "first\n");
    let cancel = CancellationToken::new();
    let task = tokio::spawn({
        let (connection, cancel) = (connection.clone(), cancel.clone());
        async move { connection.exec(Request { cancel, timeout: Duration::from_secs(60), ..Request::new("sleep 98762") }).await }
    });
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert!(count("sleep 98762") > 0);
    cancel.cancel();
    assert!(task.await.unwrap().unwrap().aborted);
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!((count("sleep 98761"), count("sleep 98762")), (0, 0));
    assert_eq!(bench.pool.running(), 0, "every channel slot came back");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_early_answer_leaves_the_command_running() {
    let Some(bench) = Bench::new() else { return };
    let connection = bench.connection();
    run(&connection, "true").await;
    let ended = Arc::new(Mutex::new(None));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let outcome = connection
        .exec(Request {
            detach_after: Some(Duration::from_millis(500)),
            on_output: Some(Arc::new({
                let seen = seen.clone();
                move |_, bytes: &[u8]| seen.lock().unwrap().extend_from_slice(bytes)
            })),
            on_end: Some(Box::new({
                let ended = ended.clone();
                move |outcome| *ended.lock().unwrap() = Some(outcome)
            })),
            ..Request::new("echo one; sleep 1.5; echo two; exit 4")
        })
        .await
        .unwrap();
    assert!(outcome.detached && outcome.exit_code.is_none());
    assert_eq!(out(&outcome), "one\n");
    assert_eq!(bench.pool.running(), 1);
    tokio::time::sleep(Duration::from_millis(1800)).await;
    let ended = ended.lock().unwrap().take().expect("the end is reported");
    assert_eq!((out(&ended).as_str(), ended.exit_code), ("one\ntwo\n", Some(4)));
    assert_eq!(seen.lock().unwrap().as_slice(), b"one\ntwo\n");
    assert_eq!(bench.pool.running(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn background_commands_outlive_the_call() {
    let Some(bench) = Bench::new() else { return };
    let connection = bench.connection();
    let started = connection.background("echo hello; sleep 1; echo \"bye $((1+1))\"", CancellationToken::new()).await.unwrap();
    let log = started.log_path.expect("a log path");
    assert!(started.pid.is_some() && log.starts_with(bench.sshd.dir.path().join("logs").to_str().unwrap()), "{log}");
    assert!(started.script_path.is_some());
    tokio::time::sleep(Duration::from_millis(1600)).await;
    assert_eq!(std::fs::read_to_string(log).unwrap(), "hello\nbye 2\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn failures_say_what_is_wrong() {
    let Some(bench) = Bench::new() else { return };
    let code = |target| {
        let connection = bench.pool.connection(target);
        async move { connection.connect().await.unwrap_err().code }
    };
    let mut target = bench.sshd.target();
    target.port = free_port();
    assert_eq!(code(target).await, Code::ConnectionRefused);

    let mut target = bench.sshd.target();
    // Too long for a DNS label, so no resolver can answer for it.
    target.host = "a".repeat(80);
    assert_eq!(code(target).await, Code::HostUnreachable);

    let mut target = bench.sshd.target();
    target.auth = Auth::Key(Arc::new(keys::parse(&keys::generate("other", Default::default()).unwrap().private_key, None).unwrap()));
    target.auth_id = "k2".into();
    assert_eq!(code(target).await, Code::AuthFailed);
    assert!(bench.pins.pinned.lock().unwrap().is_empty(), "a failed login pins nothing");

    // A server that hangs up before its banner.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut target = bench.sshd.target();
    target.port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { while listener.accept().await.is_ok() {} });
    assert_eq!(code(target).await, Code::ClosedBeforeHandshake);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_host_key_is_refused() {
    let Some(bench) = Bench::new() else { return };
    let connection = bench.connection();
    connection.connect().await.unwrap();
    let pinned = bench.pins.pinned.lock().unwrap()[0].1.clone();

    // The pinned key is accepted; another one of the same type is not.
    bench.pool.close("h1");
    let mut target = bench.sshd.target();
    target.pin = Some(pinned.clone());
    bench.pool.connection(target).connect().await.unwrap();
    let other = keys::generate("x", Default::default()).unwrap().public_key.rsplit_once(' ').unwrap().0.to_string();
    let mut target = bench.sshd.target();
    target.pin = Some(other.clone());
    let failure = bench.pool.connection(target).connect().await.unwrap_err();
    assert_eq!(failure.code, Code::HostKeyMismatch);
    let offered = bench.pool.status("h1").unwrap().offered.unwrap();
    assert_eq!((offered.offered, offered.expected), (pinned, vec![other.clone()]));

    // A host never seen here, but known to OpenSSH with another key.
    let known = bench.sshd.dir.path().join("known_hosts");
    std::fs::write(&known, format!("[127.0.0.1]:{} {other}\n", bench.sshd.port)).unwrap();
    let pool = Pool::new(Arc::new(Pins { known_hosts: Some(known), ..Pins::default() }));
    assert_eq!(pool.connection(bench.sshd.target()).connect().await.unwrap_err().code, Code::HostKeyMismatch);
}

#[tokio::test(flavor = "multi_thread")]
async fn moves_files_both_ways() {
    let Some(bench) = Bench::new() else { return };
    let connection = bench.connection();
    let dir = tempfile::tempdir().unwrap();
    let bytes: Vec<u8> = (0..6_000_000u32).map(|index| (index.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
    let local = dir.path().join("in.bin");
    std::fs::write(&local, &bytes).unwrap();
    let remote = dir.path().join("a/b/remote.bin");
    let transfer = |direction, local: &std::path::Path, remote: &std::path::Path| Transfer {
        direction,
        local: local.to_path_buf(),
        remote: remote.display().to_string(),
        create_dirs: true,
        timeout: Duration::from_secs(30),
        cancel: CancellationToken::new(),
    };
    let sent = transfer::run(&connection, transfer(Direction::Upload, &local, &remote)).await.unwrap();
    assert_eq!(sent.bytes, bytes.len() as u64);
    assert!(std::fs::read(&remote).unwrap() == bytes);
    let back = dir.path().join("c/back.bin");
    transfer::run(&connection, transfer(Direction::Download, &back, &remote)).await.unwrap();
    assert!(std::fs::read(&back).unwrap() == bytes);

    // A download that cannot finish leaves the old file alone, and no litter.
    std::fs::write(&back, "old").unwrap();
    let missing = transfer::run(&connection, transfer(Direction::Download, &back, &dir.path().join("nope"))).await.err().unwrap();
    assert_eq!(missing.code, Code::Error);
    let mut stopped = transfer(Direction::Download, &back, &remote);
    stopped.timeout = Duration::from_millis(1);
    assert_eq!(transfer::run(&connection, stopped).await.err().unwrap().code, Code::ExecTimeout);
    assert_eq!(std::fs::read_to_string(&back).unwrap(), "old");
    assert_eq!(std::fs::read_dir(dir.path().join("c")).unwrap().count(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_host_that_stops_answering_cannot_hang_a_call() {
    let Some(bench) = Bench::new() else { return };
    let connection = bench.connection();
    let main = connection.session("a", "main");
    main.run(&connection, Request::new("cd /usr")).await.unwrap();
    bench.sshd.hang_connections();
    let started = Instant::now();
    let answer = main.run(&connection, Request { timeout: Duration::from_secs(1), ..Request::new("pwd") }).await;
    assert!(answer.is_err() || answer.is_ok_and(|outcome| outcome.timed_out || outcome.exit_code == Some(0)));
    assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
}
