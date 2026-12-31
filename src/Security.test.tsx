import { type App, expect, open, test } from "nsh/test";
import type { CoreState } from "./core/types";
import { asks, BACKUP_KEYS, PASSWORD, PIN } from "./test/core";

const launch = (core: Partial<CoreState> = {}, storage: Record<string, string> = {}): Promise<App> =>
  open("./test/Harness.tsx", { platform: "windows", width: 1040, height: 900, locale: "zh-CN", storage: { core: JSON.stringify(core), ...storage } });

const WITH_PIN = { pinDigits: 6, pinSet: true };
const settings = (more: Partial<CoreState["settings"]> = {}) => ({ settings: { approval: "ask" as const, grantMinutes: 10, autoLockMinutes: 0, ...more } });

test("makes a key of the kind chosen", async () => {
  const app = await launch({ keys: [] });
  await app.press("role:tab[密钥]");
  await app.press("role:button[生成新密钥…]");
  expect(app.shows("text:/老服务器、路由器/")).toBe(true);
  await app.type("label:名称", "router");
  await app.press("RSA 4096");
  await app.press("role:dialog >> role:button[生成]");
  await app.waitFor("text:/^rsa4096 ·/");
});

test("sets a PIN, which then unlocks", async () => {
  const app = await launch();
  await app.press("role:tab[设置]");
  await app.press("role:button[设置…]");
  await app.press("role:button[启用]");
  expect(app.shows("请输入 4 位或 6 位数字")).toBe(true);
  await app.type("label:PIN", PIN);
  await app.type("label:再输入一次", "111111");
  await app.type("label:主密码", "wrong password");
  await app.press("role:button[启用]");
  expect(app.shows("两次输入不一致")).toBe(true);
  await app.type("label:再输入一次", PIN);
  await app.press("role:button[启用]");
  await app.waitFor("主密码不正确");
  await app.clear("label:主密码");
  await app.type("label:主密码", PASSWORD);
  await app.press("role:button[启用]");
  await app.waitFor("role:button[关闭]");
  await app.press("role:button[锁定]");
  await app.waitFor("已锁定");
  await app.type("label:PIN", PIN);
  await app.submit("label:PIN");
  await app.waitFor("role:tab[主机]");
});

test("a PIN opens the app after a restart where there is a security chip", async () => {
  const app = await launch({ vault: "locked", ...WITH_PIN });
  expect(app.shows("label:主密码")).toBe(false);
  // Nothing tells how long it is: not the field, and not something happening at the last digit.
  expect(app.count("label:PIN")).toBe(1);
  await app.type("label:PIN", "12");
  await app.submit("label:PIN");
  expect(app.shows("PIN 至少 4 位数字")).toBe(true);
  await app.clear("label:PIN");
  await app.type("label:PIN", "1234");
  await app.submit("label:PIN");
  await app.waitFor("PIN 不正确，还可以试 4 次");
  expect(app.texts().some((text) => /6/.test(text))).toBe(false);
  await app.type("label:PIN", PIN);
  await app.wait(300);
  expect(app.shows("已锁定")).toBe(true);
  await app.press("role:button[解锁]");
  await app.waitFor("web-1");
  await app.press("role:tab[设置]");
  await app.waitFor("text:/重新打开应用后也能用/");
  const without = await launch({ ...WITH_PIN, chip: false });
  await without.press("role:tab[设置]");
  await without.waitFor("text:/没有可用的安全芯片/");
});

test("a PIN that was wrong too often gives way to the master password", async () => {
  const app = await launch({ vault: "locked", ...WITH_PIN });
  for (const left of [4, 3, 2, 1]) {
    await app.type("label:PIN", "000000");
    await app.submit("label:PIN");
    await app.waitFor(`PIN 不正确，还可以试 ${left} 次`);
  }
  await app.type("label:PIN", "000000");
  await app.submit("label:PIN");
  await app.waitFor("PIN 已停用，请输入主密码");
  await app.type("label:主密码", PASSWORD);
  await app.press("role:button[解锁]");
  await app.waitFor("web-1");
});

test("a PIN confirms what the master password did, but for a backup and another password", async () => {
  const app = await launch(WITH_PIN);
  await app.press("role:tab[设置]");
  await app.press("role:radio[不询问]");
  await app.waitFor("改为“不询问”");
  await app.press("role:dialog >> role:button[更改]");
  await app.waitFor("请输入 PIN");
  await app.type("label:PIN", "000000");
  await app.press("role:dialog >> role:button[更改]");
  await app.waitFor("PIN 不正确，还可以试 4 次");
  await app.type("label:PIN", PIN);
  await app.press("role:dialog >> role:button[更改]");
  await app.waitUntil(() => app.accessibility("role:radio[不询问]")?.checked === "true");

  await app.press("role:button[更改…] >> nth=1");
  await app.type("label:当前 PIN", PIN);
  await app.type("label:新 PIN", "135790");
  await app.type("label:再输入一次", "135790");
  await app.press("role:dialog >> role:button[更改]");
  await app.waitFor("PIN 已更改");

  await app.press("role:button[更改…] >> nth=0");
  await app.waitFor("label:当前主密码");
  await app.press("role:dialog >> role:button[取消]");
  await app.press("role:button[导出…]");
  await app.waitFor("role:dialog >> label:主密码");
  expect(app.shows("role:button[改用 PIN]")).toBe(false);
  await app.press("role:dialog >> role:button[取消]");

  await app.press("role:tab[密钥]");
  await app.press("role:tab[github]");
  await app.press("role:button[安装到本机…]");
  await app.waitFor("text:/IdentityFile ~\\/.ssh\\/id_github/");
  await app.type("label:PIN", PIN);
  await app.press("role:button[安装]");
  await app.waitFor("已安装到 Windows 的 ~/.ssh/id_github");
});

test("allows with the PIN, or with the master password instead", async () => {
  const app = await launch({ approvals: [asks.plain, asks.second], ...WITH_PIN, ...settings({ approval: "password" }) });
  await app.wait(700);
  await app.press("role:button[允许这次]");
  expect(app.shows("请输入 PIN")).toBe(true);
  await app.type("label:PIN", PIN);
  // Typing it allows nothing by itself: there is more than one way to say yes.
  expect(app.shows("claude-code 要在 web-1 上执行命令")).toBe(true);
  await app.press("role:button[允许这次]");
  await app.waitFor("codex 要在 db-1 上执行命令");
  await app.wait(700);
  await app.press("role:button[改用主密码]");
  await app.type("label:主密码", PASSWORD);
  await app.press("role:button[允许这次]");
  await app.waitFor("role:button[允许这次]", { state: "gone" });
});

test("asks once for what follows, as long as the setting says", async () => {
  const again = { ...asks.plain, id: 9, text: "uptime" };
  const app = await launch({ approvals: [asks.plain, again, asks.second] });
  await app.press("role:tab[设置]");
  await app.waitFor("弹窗问你，可以只允许这次，或 10 分钟内都允许");
  await app.press("label:不再询问的时长");
  await app.press("role:option[4 小时]");
  await app.waitFor("改为“4 小时”");
  await app.type("label:主密码", PASSWORD);
  await app.press("role:button[更改]");
  await app.waitFor("role:button[4 小时内都允许]");
  // The buttons answer only after a moment.
  await app.wait(700);
  await app.press("role:button[4 小时内都允许]");
  await app.waitFor("codex 要在 db-1 上执行命令");
  await app.wait(700);
  await app.press("role:button[允许这次]");
  await app.waitFor("role:button[允许这次]", { state: "gone" });
});

test("exports with two keys, copied together", async () => {
  const app = await launch();
  await app.press("role:tab[设置]");
  await app.press("role:button[导出…]");
  await app.waitUntil(() => app.value("label:第一段密钥") === BACKUP_KEYS.first);
  await app.clear("label:第二段密钥");
  await app.type("label:第二段密钥", "short");
  await app.press("role:dialog >> role:button[导出…]");
  await app.waitFor("每段至少 8 个字符，两段不能相同");
  await app.press("role:button[重新生成]");
  await app.waitUntil(() => app.value("label:第二段密钥") === BACKUP_KEYS.second);
  await app.press("role:dialog >> role:button[导出…]");
  await app.waitFor("请输入主密码");
  await app.type("label:主密码", PASSWORD);
  await app.press("role:dialog >> role:button[导出…]");
  await app.waitFor("已导出");
  expect(app.shows("text:/SSH-Helper-\\d{8}\\.backup 只能用下面两段密钥打开/")).toBe(true);
  await app.press("role:button[复制两段]");
  await app.waitFor("role:button[已复制两段]");
  expect(app.clipboard()).toBe(`${BACKUP_KEYS.first}\n${BACKUP_KEYS.second}`);
  // And back in, in one go.
  await app.press("role:button[完成]");
  await app.press("role:button[恢复…]");
  expect(app.shows("text:/会被全部替换/")).toBe(true);
  await app.press("role:button[粘贴两段]");
  await app.waitUntil(() => app.value("label:第二段密钥") === BACKUP_KEYS.second);
  expect(app.value("label:第一段密钥")).toBe(BACKUP_KEYS.first);
});

test("restores a backup on a new computer", async () => {
  const app = await launch({ vault: "missing" });
  await app.press("role:button[从备份恢复…]");
  await app.press("role:button[恢复]");
  expect(app.shows("请选择备份文件")).toBe(true);
  await app.press("role:button[选择文件…]");
  await app.type("label:第一段密钥", BACKUP_KEYS.first);
  await app.press("role:button[恢复]");
  await app.waitFor("请填写两段密钥");
  await app.type("label:第二段密钥", "something else");
  await app.press("role:button[恢复]");
  await app.waitFor("两段密钥与这个备份不匹配");
  await app.clear("label:第二段密钥");
  await app.type("label:第二段密钥", BACKUP_KEYS.second);
  await app.press("role:button[恢复]");
  await app.waitFor("web-1");
});

test("a backup of an earlier version opens with its master password", async () => {
  const app = await launch({ vault: "missing" }, { file: "old.backup" });
  await app.press("role:button[从备份恢复…]");
  await app.press("role:button[选择文件…]");
  await app.type("label:备份的主密码", PASSWORD);
  expect(app.shows("第一段密钥")).toBe(false);
  await app.press("role:button[恢复]");
  await app.waitFor("web-1");
});

test("offers a newer version, and comes back when it cannot be installed", async () => {
  const app = await launch({}, { update: "0.4.0" });
  await app.waitFor("role:button[更新到 0.4.0…]");
  await app.press("role:button[更新到 0.4.0…]");
  await app.waitFor("- 修好了一个问题");
  // Cancelled while it downloads: nothing else happens.
  await app.press("role:button[更新并重启]");
  await app.waitFor("text:/已下载 \\d+%/");
  await app.press("role:button[取消]");
  await app.wait(800);
  expect(app.shows("role:tab[主机]")).toBe(true);
  await app.press("role:button[更新到 0.4.0…]");
  await app.press("role:button[更新并重启]");
  await app.waitFor("正在更新");
  await app.waitFor("text:/更新失败，仍是原来的版本：无法写入程序文件/");
  expect(app.shows("role:tab[主机]")).toBe(true);
});

test("says when there is nothing newer, and stops looking when told to", async () => {
  const app = await launch();
  await app.press("role:tab[设置]");
  expect(app.shows("版本 0.3.0")).toBe(true);
  await app.press("role:button[检查更新]");
  await app.waitFor("已经是最新版本");
  const quiet = await launch({}, { update: "0.4.0", checkUpdates: "off" });
  await quiet.wait(300);
  expect(quiet.shows("role:button[更新到 0.4.0…]")).toBe(false);
});
