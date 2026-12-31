// Stands in for ssh-core in UI tests: the same messages, no SSH and no vault.
import type { Connect } from "../core/link";
import type { Activity, Approval, CoreState, Host, Key } from "../core/types";

export const PASSWORD = "correct horse";
export const PIN = "482913";
export const BACKUP_KEYS = { first: "K7QM2-XPA9R-TDHW4-C8N3V", second: "3FJ6Z-B0YES-M5T9G-WQ2KD" };

const HOST: Host = {
  id: "h1", alias: "web-1", host: "192.0.2.10", port: 22, user: "deploy", auth: "key", keyId: "k1", jumpId: null,
  remark: "生产环境，改配置前先备份", hidden: false, hostKey: "SHA256:known", hasPassword: false,
  state: "ready", running: 1, error: null, offered: null,
};
const KEY: Key = {
  id: "k1", name: "deploy", type: "ssh-ed25519", fingerprint: "SHA256:nThbg6kXUpJWGl7E1IGOCspRomTxdCARLviKw6E5SY8",
  publicKey: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEfixtureOnlyNotARealKey0000000000000000000 deploy", createdAt: 1_760_000_000, usedBy: ["web-1", "db-1"], file: null, sites: [],
};
const ask = (id: number, more: Partial<Approval> = {}): Approval => ({
  id, at: 0, waiting: true, kind: "operation", client: "claude-code", alias: "web-1", tool: "ssh_run",
  text: "cd /srv/app && git pull --ff-only && docker compose up -d --build", note: "", suspicious: false, ...more,
});
const event = (id: number, more: Partial<Activity>): Activity => ({
  id, at: 1_760_000_000_000 + id * 61_000, client: "claude-code", alias: "web-1", tool: "ssh_run", text: "uptime",
  state: "ok", detail: "", durationMs: 84, ...more,
});

export const sample = (): CoreState => ({
  vault: "open",
  server: { port: 7319, running: true, error: null, clients: ["claude-code", "codex"], tools: [
    { name: "ssh_hosts", title: "List SSH hosts", description: "List the SSH hosts: alias, address, state, the user's note, and how the last command or failed call ended." },
    { name: "ssh_run", title: "Run remote command", description: "Run a shell command on a host. Each call is a fresh shell unless `session` is given. There is no terminal and no input. Also use it to read, search and edit files; long output is cut in the middle, so filter on the host. A non-zero exit ends with [exit code N], a failed call with [error: <code>]." },
    { name: "ssh_transfer", title: "Transfer file", description: "Copy one file between the user's computer and a host over SFTP. Missing parent directories are created; an existing file is replaced." },
  ] },
  approvals: [],
  pinDigits: null,
  pinSet: false,
  chip: true,
  hosts: [
    HOST,
    { ...HOST, id: "bastion", alias: "bastion", host: "192.0.2.1", auth: "agent", keyId: null, remark: "", hidden: true, state: "idle", running: 0 },
    { ...HOST, id: "h2", alias: "db-1", host: "192.0.2.21", port: 2222, jumpId: "bastion", remark: "", state: "down", running: 0,
      error: "登录被拒绝，请检查用户名和密钥或密码" },
    { ...HOST, id: "h3", alias: "legacy", host: "192.0.2.77", user: "root", auth: "password", keyId: null, hasPassword: true, remark: "", state: "down", running: 0,
      error: "主机指纹与已信任的不一致",
      offered: { alias: "legacy", fingerprint: "SHA256:9pTz1mCq4Yv0dQm3S2oWb7uKf5xLrNeHj8GaVtUwEiA", expected: ["SHA256:Zk3nWq8sR1yHc6TgP0vXb4LmJ7dFuEaKiOeV2wQxNtY"] } },
  ],
  keys: [KEY, { ...KEY, id: "k2", name: "ops-2024", type: "ssh-rsa", usedBy: [] },
    { ...KEY, id: "k3", name: "github", usedBy: [], file: "id_github", sites: ["github.com"] }],
  settings: { approval: "ask", grantMinutes: 10, autoLockMinutes: 0 },
  activity: [
    event(6, { state: "running", text: "docker compose logs --tail 200 api", durationMs: null }),
    event(5, { state: "waiting", text: "systemctl restart nginx", durationMs: null }),
    event(4, { state: "policy_denied", text: "rm -rf / --no-preserve-root", durationMs: null }),
    event(3, { state: "failed", text: "journalctl -u api -n 50 | grep ERROR", detail: "退出码 1", durationMs: 1840 }),
    event(2, { tool: "ssh_transfer", text: "上传 D:\\build\\app.tar.gz → /srv/app/app.tar.gz", detail: "12.4 MB", alias: "db-1", durationMs: 5210 }),
    event(1, {}),
  ],
});

/** A core that starts as `initial`, over `sample`. */
export function fakeCore(initial: Partial<CoreState>): Connect {
  return (events) => {
    let state: CoreState = { ...sample(), ...initial };
    let next = 100;
    const installed = new Set<string>();
    const plan = ({ place, file, sites }: { place: number; file: string; sites: string }) => {
      const done = installed.has(`${place}/${file}`);
      const names = sites.split(/\s+/).filter((name) => name && !done);
      return {
        installed: done,
        config: names.filter((name) => name !== "gitee.com").map((name) => `Host ${name}\n    User git\n    IdentityFile ~/.ssh/${file}\n    IdentitiesOnly yes\n`).join("\n"),
        kept: names.filter((name) => name === "gitee.com"),
      };
    };
    const tell = (message: unknown) => events.line(JSON.stringify(message));
    const change = (part: Partial<CoreState>) => {
      state = { ...state, ...part };
      tell({ event: "state", data: state.vault === "open" ? state : { ...state, hosts: [], keys: [], settings: null, activity: [], pinSet: false } });
    };
    const fail = (code: string, message: string) => {
      throw { code, message };
    };
    const check = (password: unknown) => {
      if (!password) fail("need_password", "请输入主密码");
      if (password !== PASSWORD) fail("bad_password", "主密码不正确");
    };
    let tries = 5;
    const prove = ({ password, pin }: { password?: string; pin?: string }) => {
      if (pin === undefined) return check(password);
      if (pin === PIN) return void (tries = 5);
      if (--tries) fail("bad_pin", `PIN 不正确，还可以试 ${tries} 次`);
      change({ pinDigits: null });
      fail("pin_off", "PIN 已停用，请输入主密码");
    };
    // biome-ignore lint: the fake reads whatever the test sent
    const handle = (method: string, params: any): unknown => {
      const host = (id: string, part: Partial<Host>) => change({ hosts: state.hosts.map((one) => (one.id === id ? { ...one, ...part } : one)) });
      switch (method) {
        case "vault.create":
          return change({ vault: "open", hosts: [], keys: [], activity: [] });
        case "vault.setPin":
          prove({ password: params.password, pin: params.current });
          return change({ pinDigits: params.pin.length, pinSet: true });
        case "vault.clearPin":
          return change({ pinDigits: null, pinSet: false });
        case "vault.unlock":
          prove(params);
          return change({ vault: "open", approvals: state.approvals.filter((entry) => entry.kind !== "unlock") });
        case "vault.lock":
          return change({ vault: "locked", approvals: [] });
        case "vault.changePassword":
          return check(params.current);
        case "host.save": {
          const { password, ...rest } = params;
          if (state.hosts.some((one) => one.alias === rest.alias && one.id !== rest.id)) fail("alias_taken", "已经有同名的主机");
          if (rest.id) return (host(rest.id, { ...rest, hasPassword: !!password }), { id: rest.id });
          const id = String(++next);
          change({ hosts: [...state.hosts, { ...HOST, ...rest, id, hasPassword: !!password, state: "idle", running: 0 }] });
          return { id };
        }
        case "host.delete":
          return change({ hosts: state.hosts.filter((one) => one.id !== params.id) });
        case "key.delete":
          return change({ keys: state.keys.filter((one) => one.id !== params.id) });
        case "host.test":
          host(params.id, { state: "ready", error: null });
          return { ms: 42 };
        case "term.open": {
          const there = state.hosts.find((one) => one.id === params.id)!;
          if (there.offered) fail("host_key_mismatch", "主机指纹与已信任的不一致");
          if (there.state === "down") fail("auth_failed", there.error!);
          const { term, cols, rows } = params;
          setTimeout(() => tell({ event: "terminal", data: { term, text: `size ${cols > 20 && rows > 5}\r\n$ ` } }), 20);
          return {};
        }
        // Echoes, and ends as a shell does on Ctrl+D. "!" cuts the connection.
        case "term.input": {
          const { term, text } = params;
          const end = text === "\x04" ? { lost: false, code: 0 } : text === "!" ? { lost: true, code: null } : undefined;
          return tell({ event: "terminal", data: end ? { term, end } : { term, text } });
        }
        case "host.hide":
          return host(params.id, { hidden: params.hidden });
        case "host.trust":
          return host(params.id, { state: "idle", error: null, offered: null, hostKey: params.fingerprint });
        case "key.import":
          if (!params.passphrase) fail("key_needs_passphrase", "这个私钥有口令，请输入");
          change({ keys: [...state.keys, { ...KEY, id: String(++next), name: params.name, usedBy: [] }] });
          return { id: String(next) };
        case "key.generate":
          change({ keys: [...state.keys, { ...KEY, id: String(++next), name: params.name, type: params.kind, usedBy: [] }] });
          return { id: String(next) };
        case "import.scan":
          return [
            { index: 0, source: "Windows", alias: "web-1", host: "192.0.2.10", port: 22, user: "deploy", jump: null, proxy: false, site: false, exists: true, savedAs: null },
            { index: 1, source: "Windows", alias: "staging", host: "192.0.2.30", port: 22, user: "deploy", jump: null, proxy: true, site: false, exists: false, savedAs: null },
            { index: 2, source: "WSL Ubuntu", alias: "lab", host: "192.0.2.40", port: 2200, user: "root", jump: "staging", proxy: false, site: false, exists: false, savedAs: null },
            { index: 3, source: "Windows、WSL Ubuntu", alias: "github.com", host: "github.com", port: 22, user: "git", jump: null, proxy: false, site: true, exists: false, savedAs: null },
            { index: 4, source: "WSL Ubuntu", alias: "gitlab.com", host: "gitlab.com", port: 22, user: "git", jump: null, proxy: false, site: true, exists: true, savedAs: null },
            { index: 5, source: "Windows", alias: "old-db", host: "192.0.2.21", port: 2222, user: "deploy", jump: "bastion", proxy: false, site: false, exists: true, savedAs: "db-1" },
          ];
        case "import.apply":
          return { added: params.items.filter((index: number) => index < 3).length, keys: params.items.filter((index: number) => index === 3).length, warnings: [] };
        case "key.rename":
          return change({ keys: state.keys.map((one) => (one.id === params.id ? { ...one, name: params.name } : one)) });
        case "key.places":
          return [{ index: 0, source: "Windows" }, { index: 1, source: "WSL Ubuntu" }];
        case "key.plan":
          if (params.file === "taken") fail("file", "这里已经有不同的 taken，不会覆盖它，请换一个文件名");
          return plan(params);
        case "key.install":
          prove(params);
          if (params.config !== plan(params).config) fail("changed", "SSH 配置刚刚变了，请再确认一次");
          installed.add(`${params.place}/${params.file}`);
          return {};
        case "backup.keys":
          return BACKUP_KEYS;
        case "backup.save":
          return check(params.password);
        case "backup.look":
          return { keys: !params.path.includes("old") };
        case "backup.restore":
          if (params.path.includes("old")) check(params.password);
          else if (params.first !== BACKUP_KEYS.first || params.second !== BACKUP_KEYS.second) fail("bad_backup_keys", "两段密钥与这个备份不匹配");
          return (change({ ...sample() }), { kept: state.vault === "missing" ? null : "vault.old.json" });
        case "approval.answer": {
          if (params.approve && state.settings?.approval === "password") prove(params);
          const { client, alias } = state.approvals.find((entry) => entry.id === params.id)!;
          // An answer that lasts covers what else that session waits for there.
          const same = (entry: Approval) => params.approve && params.remember && entry.client === client && entry.alias === alias;
          return change({ approvals: state.approvals.filter((entry) => entry.id !== params.id && !same(entry)) });
        }
        case "activity.clear":
          return change({ activity: [] });
        case "settings.save":
          if (params.approval === "off" || params.grantMinutes > state.settings!.grantMinutes) prove(params);
          return change({ settings: { approval: params.approval ?? state.settings!.approval, grantMinutes: params.grantMinutes ?? state.settings!.grantMinutes,
            autoLockMinutes: params.autoLockMinutes ?? state.settings!.autoLockMinutes } });
        case "token.get":
          return { token: "test-token" };
      }
      return {};
    };
    change({});
    if (state.settings?.autoLockMinutes) setTimeout(() => change({ vault: "locked", approvals: [] }), state.settings.autoLockMinutes * 60_000);
    return {
      send(line) {
        const { id, method, params } = JSON.parse(line);
        setTimeout(() => {
          try {
            const result = handle(method, params) ?? {};
            if (id !== undefined) tell({ id, result });
          } catch (error) {
            tell({ id, error });
          }
        }, 10);
      },
      close: () => events.exit(),
    };
  };
}

export const asks = { plain: ask(1), second: ask(2, { client: "codex", alias: "db-1", text: "systemctl status postgresql" }),
  hidden: ask(3, { text: "echo ok ⟨U+202E⟩gpj.exe", suspicious: true, note: "后台运行" }),
  unlock: ask(4, { kind: "unlock", alias: "", text: "", tool: "ssh_hosts" }) };
