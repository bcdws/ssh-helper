import { type App, expect, open, test } from "nsh/test";
import type { CoreState } from "./core/types";
import { asks, PASSWORD } from "./test/core";

const launch = (core: Partial<CoreState> = {}, more: object = {}): Promise<App> =>
  open("./test/Harness.tsx", { platform: "windows", width: 1040, height: 680, locale: "zh-CN", storage: { core: JSON.stringify(core) }, ...more });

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
  await app.press("label:添加主机");
  await app.press("text:手动添加…");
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
  // The new one is shown, not the one before.
  expect(app.shows("root@192.0.2.50:22")).toBe(true);
  await app.press("role:button[bastion]");
  await app.waitFor("deploy@192.0.2.1:22");
});

test("trusts a changed host key only after asking", async () => {
  const app = await launch();
  await app.press("role:tab[legacy]");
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
  await app.press("role:tab[legacy]");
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

test("keeps the whole approval window on the screen, whatever its height", async () => {
  const long = Array.from({ length: 40 }, (_, line) => `echo ${line}`).join("\n");
  const app = await launch({ approvals: [{ ...asks.plain, text: long }, asks.second], settings: { approval: "password", grantMinutes: 10, autoLockMinutes: 0 } });
  const place = () => app.window("approval").state()!.bounds;
  const end = () => place().origin.y + place().size.height;
  await app.wait(700);
  const tall = place().size.height;
  const bottom = end();
  expect(tall > 320).toBe(true);
  // The driver's display is 1080 high.
  expect(bottom <= 1080).toBe(true);
  // It grows by the message.
  await app.press("role:button[允许这次]");
  await app.waitUntil(() => place().size.height > tall && end() === bottom);
  // The next one is shorter.
  await app.press("role:button[拒绝]");
  await app.waitUntil(() => place().size.height < tall && end() === bottom);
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
  await app.press("role:radio[不询问]");
  await app.waitFor("改为“不询问”");
  await app.type("label:主密码", "nope nope");
  await app.press("role:button[更改]");
  await app.waitFor("主密码不正确");
  await app.clear("label:主密码");
  await app.type("label:主密码", PASSWORD);
  await app.press("role:button[更改]");
  await app.waitUntil(() => app.accessibility("role:radio[不询问]")?.checked === "true");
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

test("nothing unseen takes presses in the bottom right corner", async () => {
  const app = await launch({}, { height: 690 });
  await app.press("role:tab[客户端]");
  await app.press("role:tab[其他（HTTP）]");
  const { y, height } = app.layout("role:button[复制请求头]")!;
  expect(y + height > 690 - 48).toBe(true);
  await app.press("role:button[复制请求头]");
  await app.waitUntil(() => app.clipboard() === "Authorization: Bearer test-token");
});

test("a notice of the main window never covers a request's buttons", async () => {
  const app = await launch({ approvals: [asks.plain] });
  await app.press("label:添加主机");
  await app.press("text:从 SSH 配置导入…");
  await app.press("role:button[导入 2 项]");
  await app.waitFor("text:/已导入/");
  expect(app.count("text:/已导入/")).toBe(1);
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
  expect([width, height]).toEqual([1040, 680]);
});

test("locked, there is only the small window, and the main one takes its place", async () => {
  const app = await launch({ vault: "locked" });
  expect(app.windowIds()).toEqual(["gate"]);
  await app.type("label:主密码", PASSWORD);
  await app.press("role:button[解锁]");
  await app.waitFor("role:tab[主机]");
  expect(app.windowIds()).toEqual(["main"]);
  await app.press("role:button[锁定]");
  await app.waitFor("已锁定");
  expect(app.windowIds()).toEqual(["gate"]);
});

test("unlocking for a request brings no other window up", async () => {
  const app = await launch({ vault: "locked", approvals: [asks.unlock] });
  await app.window("gate").pressClose();
  expect(app.windowIds()).toEqual(["approval"]);
  await app.type("label:主密码", PASSWORD);
  await app.press("role:button[解锁]");
  await app.wait(300);
  expect(app.windowIds().includes("main")).toBe(false);
  await app.reopen();
  await app.waitFor("role:tab[主机]");
});
