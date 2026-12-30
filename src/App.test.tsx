import { type App, expect, open, test } from "nsh/test";
import type { CoreState } from "./core/types";
import { asks, PASSWORD } from "./test/core";

const launch = (core: Partial<CoreState> = {}, more: object = {}): Promise<App> =>
  open("./test/Harness.tsx", { platform: "windows", width: 960, height: 640, locale: "zh-CN", storage: { core: JSON.stringify(core) }, ...more });

test("sets a master password and starts empty", async () => {
  const app = await launch({ vault: "missing" });
  await app.type("label:主密码", "short");
  await app.press("role:button[开始使用]");
  expect(app.shows("至少 8 个字符")).toBe(true);
  await app.clear("label:主密码");
  await app.type("label:主密码", PASSWORD);
  await app.type("label:再输入一次", PASSWORD);
  await app.press("role:button[开始使用]");
  await app.waitFor("还没有主机");
});

test("unlocks with the right password only, and locks again", async () => {
  const app = await launch({ vault: "locked" });
  await app.type("label:主密码", "wrong password");
  await app.press("role:button[解锁]");
  await app.waitFor("主密码不正确");
  await app.clear("label:主密码");
  await app.type("label:主密码", PASSWORD);
  await app.submit("label:主密码");
  await app.waitFor("web-1");
  await app.press("role:button[锁定]");
  await app.waitFor("已锁定");
  expect(app.shows("web-1")).toBe(false);
});

test("adds a host that logs in with a password through a jump host", async () => {
  const app = await launch();
  await app.press("role:button[添加…]");
  await app.press("role:button[保存]");
  expect(app.shows("请输入别名")).toBe(true);
  await app.type("label:别名", "web-1");
  await app.type("label:地址", "192.0.2.50");
  await app.press("role:tab[密码]");
  await app.type("label:登录密码", "secret");
  await app.press("role:button[保存]");
  await app.waitFor("已经有同名的主机");
  await app.clear("label:别名");
  await app.type("label:别名", "app-9");
  await app.press("label:跳板机");
  await app.press("role:option[bastion]");
  await app.press("role:button[保存]");
  await app.waitFor("app-9");
  expect(app.shows("root@192.0.2.50:22 经 bastion")).toBe(true);
});

test("trusts a changed host key only after asking", async () => {
  const app = await launch();
  await app.press("role:button[信任新指纹…]");
  await app.waitFor("信任 legacy 的新指纹？");
  expect(app.shows("text:/可能有人在冒充它/")).toBe(true);
  await app.press("role:dialog >> role:button[取消]");
  await app.waitFor("信任 legacy 的新指纹？", { state: "gone" });
  expect(app.shows("role:button[信任新指纹…]")).toBe(true);
  await app.press("role:button[信任新指纹…]");
  await app.press("role:dialog >> role:button[信任]");
  await app.waitFor("role:button[信任新指纹…]", { state: "gone" });
});

test("a question ends when the vault locks, and does not come back", async () => {
  const app = await launch({ settings: { approval: "ask", grantMinutes: 10, autoLockMinutes: 0.02 } });
  await app.press("role:button[信任新指纹…]");
  await app.waitFor("信任 legacy 的新指纹？");
  await app.waitFor("已锁定");
  await app.type("label:主密码", PASSWORD);
  await app.press("role:button[解锁]");
  await app.waitFor("role:button[信任新指纹…]");
  expect(app.shows("信任 legacy 的新指纹？")).toBe(false);
});

test("switches between light and dark, and follows the system until then", async () => {
  const app = await launch();
  await app.setColorScheme("dark");
  await app.waitFor("role:button[切换到浅色]");
  await app.press("role:button[切换到浅色]");
  await app.waitFor("role:button[切换到深色]");
  // Chosen: the system no longer matters.
  await app.setColorScheme("light");
  await app.setColorScheme("dark");
  expect(app.shows("role:button[切换到深色]")).toBe(true);
  // Back at the system's, it does again.
  await app.press("role:button[切换到深色]");
  await app.waitFor("role:button[切换到浅色]");
  await app.setColorScheme("light");
  await app.waitFor("role:button[切换到深色]");
});

test("opens in the scheme chosen before, locked or not", async () => {
  const app = await launch({ vault: "locked" }, { storage: { core: JSON.stringify({ vault: "locked" }), colorScheme: "dark" } });
  await app.waitFor("role:button[切换到浅色]");
  await app.press("role:button[切换到浅色]");
  await app.waitFor("role:button[切换到深色]");
});

test("imports the hosts chosen from the SSH config", async () => {
  const app = await launch();
  await app.press("role:button[导入…]");
  await app.waitFor("role:button[导入 2 项]");
  await app.press("lab");
  await app.press("role:button[导入 1 项]");
  await app.waitFor("已导入 1 台主机");
  await app.press("role:button[导入…]");
  await app.waitFor("代码网站，只导入密钥 · Windows、WSL Ubuntu");
  expect(app.shows("代码网站，只导入密钥 · WSL Ubuntu · 密钥已保存")).toBe(true);
  expect(app.shows("deploy@192.0.2.21:2222 · Windows · 经 bastion · 已导入为 db-1")).toBe(true);
  await app.press("github.com");
  await app.press("role:button[导入 3 项]");
  await app.waitFor("已导入 2 台主机、1 把代码网站的密钥");
});

test("hides a host from the AI and shows it again, from the list", async () => {
  const app = await launch();
  expect(app.shows("role:button[让 AI 看到 bastion]")).toBe(true);
  await app.press("role:button[对 AI 隐藏 web-1]");
  await app.waitFor("role:button[让 AI 看到 web-1]");
  await app.press("role:button[让 AI 看到 bastion]");
  await app.waitFor("role:button[对 AI 隐藏 bastion]");
  expect(app.texts().filter((text) => text === "对 AI 隐藏").length).toBe(1);
  await app.press("role:button[让 AI 看到 web-1]");
  await app.waitFor("text:对 AI 隐藏", { state: "gone" });
});

test("deletes only what is saved here, after saying so", async () => {
  const app = await launch();
  await app.press("label:web-1 的更多操作");
  await app.press("text:删除…");
  await app.waitFor("只删除这里的记录，不影响服务器和本机的 SSH 配置。密钥仍留在保险库里。");
  await app.press("role:button[取消]");
  await app.press("label:web-1 的更多操作");
  await app.press("text:删除…");
  await app.press("role:button[删除]");
  await app.waitFor("label:web-1 的更多操作", { state: "gone" });
  await app.press("role:tab[密钥]");
  await app.press("role:button[删除 github]");
  await app.waitFor("text:/本机 ~\\/.ssh 里的密钥文件和以前导出的备份不受影响/");
  await app.press("role:button[删除]");
  await app.waitFor("role:button[删除 github]", { state: "gone" });
  expect(app.shows("role:button[删除 ops-2024]")).toBe(true);
});

test("renames a key", async () => {
  const app = await launch();
  await app.press("role:tab[密钥]");
  await app.press("role:button[给 github 改名]");
  await app.clear("label:名称");
  await app.press("role:button[保存]");
  await app.waitFor("请输入名称");
  await app.type("label:名称", "GitHub 个人");
  await app.submit("label:名称");
  await app.waitFor("role:button[给 GitHub 个人 改名]");
  expect(app.shows("给密钥改名")).toBe(false);
});

test("asks for a private key's passphrase when it needs one", async () => {
  const app = await launch();
  await app.press("role:tab[密钥]");
  await app.press("role:button[导入…]");
  await app.type("label:私钥内容", "-----BEGIN OPENSSH PRIVATE KEY-----");
  await app.type("label:名称", "laptop");
  await app.press("role:dialog >> role:button[导入]");
  await app.waitFor("这个私钥有口令，请输入");
  await app.type("label:私钥口令", "p");
  await app.press("role:dialog >> role:button[导入]");
  await app.waitFor("laptop");
});

test("answers requests one at a time, and not by a second press meant for the first", async () => {
  const app = await launch({ approvals: [asks.plain, asks.second] });
  expect(app.shows("claude-code 要在 web-1 上执行命令")).toBe(true);
  expect(app.enabled("role:button[允许这次]")).toBe(false);
  await app.wait(700);
  await app.press("role:button[允许这次]");
  await app.waitFor("codex 要在 db-1 上执行命令");
  expect(app.enabled("role:button[允许这次]")).toBe(false);
  await app.wait(700);
  await app.press("role:button[拒绝]");
  await app.waitFor("role:button[允许这次]", { state: "gone" });
});

test("allows with the master password when the setting asks for it", async () => {
  const app = await launch({ approvals: [asks.hidden], settings: { approval: "password", grantMinutes: 10, autoLockMinutes: 0 } });
  expect(app.shows("text:/看不见/")).toBe(true);
  await app.wait(700);
  await app.press("role:button[允许这次]");
  expect(app.shows("请输入主密码")).toBe(true);
  await app.type("label:主密码", PASSWORD);
  await app.press("role:button[允许这次]");
  await app.waitFor("role:button[允许这次]", { state: "gone" });
});

test("not asking any more needs the master password", async () => {
  const app = await launch();
  await app.press("role:tab[设置]");
  await app.press("label:AI 操作前");
  await app.press("role:option[不询问]");
  await app.waitFor("改为“不询问”");
  await app.type("label:主密码", "nope nope");
  await app.press("role:button[更改]");
  await app.waitFor("主密码不正确");
  await app.clear("label:主密码");
  await app.type("label:主密码", PASSWORD);
  await app.press("role:button[更改]");
  await app.waitFor("text:/只有护栏会拦/");
});

test("shows the token only as dots, and copies it", async () => {
  const app = await launch();
  await app.press("role:tab[客户端]");
  expect(app.texts().join("\n")).not.toContain("test-token");
  await app.press("role:button[复制配置]");
  await app.waitUntil(() => app.clipboard()?.includes("Bearer test-token") ?? false);
  expect(app.clipboard()).toContain("http://127.0.0.1:7319/mcp");
});

test("gives each client the configuration it reads", async () => {
  const app = await launch();
  await app.press("role:tab[客户端]");
  const copy = async (tab: string) => {
    await app.press(`role:tab[${tab}]`);
    await app.press("role:button[复制配置]");
    await app.waitUntil(() => app.clipboard()?.startsWith("{") ?? false);
    const { ssh } = JSON.parse(app.clipboard()!).mcpServers;
    await app.waitFor("role:button[已复制]", { state: "gone" });
    return ssh;
  };
  const url = "http://127.0.0.1:7319/mcp";
  const headers = { Authorization: "Bearer test-token" };
  expect(await copy("Antigravity")).toEqual({ serverUrl: url, headers, timeoutSeconds: -1 });
  expect(app.shows("role:button[复制请求头]")).toBe(false);
  await app.press("role:tab[其他（HTTP）]");
  await app.press("role:button[复制请求头]");
  await app.waitUntil(() => app.clipboard() === "Authorization: Bearer test-token");
  expect(await copy("其他（HTTP）")).toEqual({ type: "http", url, headers });
});

test("lists the AI's tools, and whether they ask", async () => {
  const app = await launch();
  await app.press("role:tab[客户端]");
  for (const name of ["ssh_hosts", "ssh_run", "ssh_transfer"]) expect(app.shows(name)).toBe(true);
  expect(app.shows("text:/^Run a shell command on a host/")).toBe(true);
  expect(app.shows("列出主机不询问，其余的先问你")).toBe(true);
  const free = await launch({ settings: { approval: "off", grantMinutes: 10, autoLockMinutes: 0 } });
  await free.press("role:tab[客户端]");
  expect(free.shows("现在都不询问，只有护栏会拦")).toBe(true);
});

test("a notice of the main window never covers a request's buttons", async () => {
  const app = await launch({ approvals: [asks.plain] });
  await app.press("role:button[测试] >> nth=0");
  await app.waitFor("text:/连接正常/");
  expect(app.count("text:/连接正常/")).toBe(1);
  await app.wait(700);
  await app.press("role:button[允许这次]");
  await app.waitFor("role:button[允许这次]", { state: "gone" });
});

test("the main window comes back from the tray at its full size", async () => {
  const app = await launch();
  await app.window("main").pressClose();
  expect(app.window("main").state()).toBe(null);
  await app.reopen();
  await app.waitFor("role:tab[主机]");
  const { width, height } = app.window("main").state()!.contentBounds.size;
  expect([width, height]).toEqual([960, 640]);
});

test("installs a git key only after showing the change and asking for the master password", async () => {
  const app = await launch();
  await app.press("role:tab[密钥]");
  expect(app.shows("用于 github.com")).toBe(true);
  await app.press("role:button[安装到本机…] >> nth=2");
  await app.waitFor("text:/IdentityFile ~\\/.ssh\\/id_github/");
  await app.clear("label:文件名");
  await app.type("label:文件名", "taken");
  await app.waitFor("text:/不会覆盖它/");
  await app.clear("label:文件名");
  await app.type("label:文件名", "id_git");
  await app.waitFor("text:/IdentityFile ~\\/.ssh\\/id_git\\n/");
  await app.press("label:位置");
  await app.press("role:option[WSL Ubuntu]");
  await app.press("role:button[安装]");
  await app.waitFor("请输入主密码");
  await app.type("label:主密码", "wrong password");
  await app.press("role:button[安装]");
  await app.waitFor("主密码不正确");
  await app.clear("label:主密码");
  await app.type("label:主密码", PASSWORD);
  await app.press("role:button[安装]");
  await app.waitFor("已安装到 WSL Ubuntu 的 ~/.ssh/id_git");
});

test("names the site of a key picked from a file", async () => {
  const app = await launch();
  await app.press("role:tab[密钥]");
  await app.press("role:button[导入…]");
  await app.press("role:button[选择文件…]");
  expect(app.value("label:名称")).toBe("id_github");
  expect(app.value("label:用于网站")).toBe("github.com");
});
