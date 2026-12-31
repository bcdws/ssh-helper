import { type App, expect, open, test } from "nsh/test";
import type { CoreState } from "./core/types";
import { asks, PASSWORD } from "./test/core";

const launch = (core: Partial<CoreState> = {}, more: object = {}): Promise<App> =>
  open("./test/Harness.tsx", { platform: "windows", width: 1040, height: 680, locale: "zh-CN", storage: { core: JSON.stringify(core) }, ...more });

test("imports the hosts chosen from the SSH config", async () => {
  const app = await launch();
  const scan = async () => {
    await app.press("label:添加主机");
    await app.press("text:从 SSH 配置导入…");
  };
  await scan();
  await app.waitFor("role:button[导入 2 项]");
  expect(app.shows("deploy@192.0.2.30:22 · Windows")).toBe(true);
  expect(app.shows("用了 ProxyCommand，导入后要手动设置")).toBe(true);
  await app.press("lab");
  await app.press("role:button[导入 1 项]");
  await app.waitFor("已导入 1 台主机");
  await scan();
  await app.waitFor("gitlab.com · WSL Ubuntu · 密钥已保存");
  expect(app.shows("old-db · Windows · 已导入为 db-1")).toBe(true);
  // A group's box takes all of it, or none.
  await app.press("role:dialog >> role:checkbox[主机]");
  await app.waitFor("role:button[导入]");
  await app.press("role:dialog >> role:checkbox[主机]");
  await app.waitFor("role:button[导入 2 项]");
  await app.press("role:dialog >> text:github.com");
  await app.press("role:button[导入 3 项]");
  await app.waitFor("已导入 2 台主机、1 把代码网站的密钥");
});

test("says in the list which hosts are connected", async () => {
  const app = await launch();
  expect(app.shows("role:tab[web-1] >> label:1 个命令运行中")).toBe(true);
  expect(app.shows("role:tab[db-1] >> label:连接失败")).toBe(true);
  expect(app.shows("role:tab[legacy] >> label:指纹变了")).toBe(true);
  expect(app.shows("role:tab[bastion] >> label:已连接")).toBe(false);
  await app.press("role:tab[db-1]");
  await app.press("role:button[测试连接]");
  await app.waitFor("role:tab[db-1] >> label:已连接");
  // Still there once another one is shown.
  await app.press("role:tab[bastion]");
  expect(app.shows("role:tab[db-1] >> label:已连接")).toBe(true);
});

test("hides a host from the AI and shows it again", async () => {
  const app = await launch();
  await app.press("role:switch[对 AI 可见]");
  await app.waitUntil(() => app.accessibility("role:switch[对 AI 可见]")?.checked === "false");
  await app.rightClick("role:tab[web-1]");
  await app.press("role:menuitem[让 AI 看到]");
  await app.waitUntil(() => app.accessibility("role:switch[对 AI 可见]")?.checked === "true");
  // By the row under the pointer, not the one that is shown.
  await app.rightClick("role:tab[bastion]");
  await app.press("role:menuitem[让 AI 看到]");
  await app.rightClick("role:tab[bastion]");
  await app.waitFor("role:menuitem[对 AI 隐藏]");
  await app.press("role:menuitem[编辑…]");
  await app.waitFor("编辑 bastion");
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
  // In use: it stays.
  await app.press("label:deploy 的更多操作");
  expect(app.enabled("role:menuitem[删除…]")).toBe(false);
  await app.keyboard.press("Escape");
  await app.press("role:tab[github]");
  await app.press("label:github 的更多操作");
  await app.press("role:menuitem[删除…]");
  await app.waitFor("text:/本机 ~\\/.ssh 里的密钥文件和以前导出的备份不受影响/");
  await app.press("role:button[删除]");
  await app.waitFor("role:tab[github]", { state: "gone" });
  expect(app.shows("role:tab[ops-2024]")).toBe(true);
});

test("renames a key", async () => {
  const app = await launch();
  await app.press("role:tab[密钥]");
  await app.press("role:tab[github]");
  await app.press("label:github 的更多操作");
  await app.press("role:menuitem[改名…]");
  await app.clear("label:名称");
  await app.press("role:button[保存]");
  await app.waitFor("请输入名称");
  await app.type("label:名称", "GitHub 个人");
  await app.submit("label:名称");
  await app.waitFor("role:tab[GitHub 个人]");
  expect(app.shows("给密钥改名")).toBe(false);
});

test("asks for a private key's passphrase when it needs one", async () => {
  const app = await launch();
  await app.press("role:tab[密钥]");
  await app.press("label:添加密钥");
  await app.press("text:导入私钥…");
  await app.type("label:私钥内容", "-----BEGIN OPENSSH PRIVATE KEY-----");
  await app.type("label:名称", "laptop");
  await app.press("role:dialog >> role:button[导入]");
  await app.waitFor("这个私钥有口令，请输入");
  await app.type("label:私钥口令", "p");
  await app.press("role:dialog >> role:button[导入]");
  await app.waitFor("role:tab[laptop]");
  expect(app.accessibility("role:tab[laptop]")?.selected).toBe(true);
});

test("says how a test went beside its button", async () => {
  const app = await launch();
  await app.press("role:tab[db-1]");
  expect(app.shows("登录被拒绝，请检查用户名和密钥或密码")).toBe(true);
  await app.press("role:button[测试连接]");
  await app.waitFor("连接正常，用时 42 毫秒");
  expect(app.shows("登录被拒绝，请检查用户名和密钥或密码")).toBe(false);
  // It is about that host only.
  await app.press("role:tab[web-1]");
  expect(app.shows("连接正常，用时 42 毫秒")).toBe(false);
});

test("installs a git key only after showing the change and asking for the master password", async () => {
  const app = await launch();
  await app.press("role:tab[密钥]");
  await app.press("role:tab[github]");
  expect(app.shows("github.com")).toBe(true);
  await app.press("role:button[安装到本机…]");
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
  await app.press("label:添加密钥");
  await app.press("text:导入私钥…");
  await app.press("role:button[选择文件…]");
  expect(app.value("label:名称")).toBe("id_github");
  expect(app.value("label:用于网站")).toBe("github.com");
});

test("finds a host by any of its words, and goes from it to its key and back", async () => {
  const app = await launch();
  await app.type("label:搜索主机", "备份 web");
  await app.waitFor("role:tab[db-1]", { state: "gone" });
  await app.press("role:button[清除搜索]");
  await app.waitFor("role:tab[db-1]");
  await app.type("label:搜索主机", "nothing");
  await app.waitFor("没有符合的");
  await app.press("role:button[清除搜索]");
  await app.press("role:tab[db-1]");
  await app.press("role:button[deploy]");
  await app.waitFor("role:button[复制公钥]");
  expect(app.shows("text:/^2025-10-/")).toBe(true);
  await app.press("role:button[web-1]");
  await app.waitFor("deploy@192.0.2.10:22");
  await app.press("role:button[全部]");
  expect(app.value("label:搜索命令、主机")).toBe("web-1");
  expect(app.shows("text:/上传/")).toBe(false);
});

test("works from the keyboard, and not behind a dialog", async () => {
  const app = await launch();
  await app.keyboard.press("Control+2");
  await app.waitFor("role:tab[ops-2024]");
  await app.keyboard.press("Control+1");
  // The arrow keys are the platform's: only a run with `--target windows` has them.
  await app.keyboard.press("Control+f");
  await app.keyboard.press("d");
  await app.keyboard.press("b");
  expect(app.value("label:搜索主机")).toBe("db");
  await app.keyboard.press("Control+n");
  await app.waitFor("添加主机");
  await app.type("label:别名", "draft");
  await app.keyboard.press("Control+2");
  await app.keyboard.press("Control+l");
  expect(app.value("label:别名")).toBe("draft");
  await app.press("role:button[取消]");
  await app.keyboard.press("Control+l");
  await app.waitFor("已锁定");
});

test("takes a pasted ssh command apart, and brings the key along", async () => {
  const app = await launch({ keys: [] });
  await app.keyboard.press("Control+n");
  await app.type("label:别名", "edge");
  await app.type("label:地址", "ssh -p 2200 ops@192.0.2.60");
  await app.press("role:button[保存]");
  expect(app.value("label:地址")).toBe("192.0.2.60");
  expect(app.value("label:端口")).toBe("2200");
  expect(app.value("label:用户名")).toBe("ops");
  expect(app.shows("请先导入私钥")).toBe(true);
  await app.press("role:button[导入…]");
  await app.type("label:私钥内容", "-----BEGIN OPENSSH PRIVATE KEY-----");
  await app.type("label:名称", "edge-key");
  await app.press("role:button[导入]");
  await app.type("label:私钥口令", "p");
  await app.press("role:button[导入]");
  await app.waitFor("label:私钥内容", { state: "gone" });
  expect(app.value("label:别名")).toBe("edge");
  await app.press("role:button[保存]");
  await app.waitFor("ops@192.0.2.60:2200");
  expect(app.shows("role:button[edge-key]")).toBe(true);
});

test("shows what waits before what was done, each in full", async () => {
  const app = await launch({ approvals: [{ ...asks.plain, waiting: false }] });
  await app.press("role:tab[活动]");
  await app.waitFor("text:/^对方已停止等待/");
  expect(app.shows("生产环境，改配置前先备份")).toBe(false);
  await app.press("role:tab[journalctl -u api -n 50 | grep ERROR]");
  expect(app.shows("退出码 1")).toBe(true);
  expect(app.shows("1.8 秒")).toBe(true);
  await app.press("role:tab[有问题]");
  expect(app.shows("role:tab[uptime]")).toBe(false);
  expect(app.shows("role:tab[rm -rf / --no-preserve-root]")).toBe(true);
  await app.press("role:tab[全部]");
  await app.press("label:活动的更多操作");
  await app.press("role:menuitem[清空记录]");
  await app.waitFor("text:/^对方已停止等待/");
  await app.wait(700);
  await app.press("role:button[拒绝]");
  await app.waitFor("还没有活动");
});

test("keeps to icons in a narrow window", async () => {
  const app = await launch({}, { width: 760, height: 520 });
  expect(app.shows("text:客户端")).toBe(false);
  await app.press("role:tab[客户端]");
  await app.waitFor("连接一个客户端");
  await app.press("role:button[锁定]");
  await app.waitFor("已锁定");
});
