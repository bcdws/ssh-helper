import { type App, expect, open, test } from "nsh/test";
import { pastes } from "./core/paste";
import type { CoreState } from "./core/types";

const launch = (core: Partial<CoreState> = {}): Promise<App> =>
  open("./test/Harness.tsx", { platform: "windows", width: 1040, height: 680, locale: "zh-CN", clipboard: "df -h", storage: { core: JSON.stringify(core) } });
const terminals = (app: App) => app.windowIds().filter((id) => id.startsWith("terminal-"));

test("types in a terminal, which closes with its shell", async () => {
  const app = await launch();
  await app.press("role:button[打开终端]");
  // The program was told the size there is.
  await app.waitFor("text:/size true/");
  expect(terminals(app).length).toBe(1);
  await app.type("label:web-1 的终端", "uptime");
  await app.waitFor("text:/\\$ uptime/");
  await app.keyboard.press("ctrl+v");
  await app.waitFor("text:/uptimedf -h/");
  await app.keyboard.press("ctrl+d");
  await app.waitUntil(() => !terminals(app).length);
});

test("a paste cannot end itself early", () => {
  const paste = pastes();
  expect(paste.wrap("a\r\nb\n")).toBe("a\rb\r");
  paste.see("$ \x1b[?25;20");
  paste.see("04h");
  expect(paste.wrap("ls\x1b[20\x1b[201~1~\nrm x")).toBe("\x1b[200~ls\rrm x\x1b[201~");
  paste.see("\x1b[?2004l");
  expect(paste.wrap("ls")).toBe("ls");
});

test("connects again after the connection was lost", async () => {
  const app = await launch();
  await app.press("role:button[打开终端]");
  await app.waitFor("text:/size true/");
  await app.type("label:web-1 的终端", "a!");
  await app.waitFor("连接已断开");
  // What it showed can still be read.
  expect(app.shows("text:/\\$ a/")).toBe(true);
  await app.press("role:button[重新连接]");
  await app.waitFor("连接已断开", { state: "gone" });
  await app.type("label:web-1 的终端", "again");
  await app.waitFor("text:/again/");
});

test("says why a terminal did not open", async () => {
  const app = await launch();
  await app.press("role:tab[db-1]");
  await app.press("role:button[打开终端]");
  await app.waitFor("role:button[重新连接]");
  await app.press("role:button[关闭]");
  expect(terminals(app)).toEqual([]);
  await app.press("role:tab[legacy]");
  await app.press("role:button[打开终端]");
  await app.waitFor("主机指纹和已信任的不一样，请到主机详情里核对");
});

test("opens a few at most, which stay when the main window closes", async () => {
  const app = await launch();
  for (let count = 1; count <= 5; count++) {
    await app.press("role:button[打开终端]");
    expect(terminals(app).length).toBe(count);
  }
  await app.press("role:button[打开终端]");
  await app.waitFor("最多同时打开 5 个终端，请先关掉一个");
  await app.window(terminals(app)[0]).pressClose();
  expect(terminals(app).length).toBe(4);
  // The main window goes to the tray without them.
  await app.window("main").pressClose();
  expect(terminals(app).length).toBe(4);
});

test("locking closes the terminals", async () => {
  const app = await launch();
  await app.press("role:button[打开终端]");
  await app.waitFor("text:/size true/");
  await app.press("role:button[锁定]");
  await app.waitFor("已锁定");
  expect(app.windowIds()).toEqual(["gate"]);
});
