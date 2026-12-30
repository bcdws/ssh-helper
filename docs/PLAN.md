# 设计与进度

## 进度

已完成并有测试（`core/`，31 个测试全部通过）：

- [x] `policy.rs` 护栏：与原实现在约 19.7 万条生成的命令上结论完全一致；仓库里留了 3218 条样本
- [x] `redact.rs` 输出脱敏：与原实现在 4000 段文本上一致
- [x] `deadline.rs` 期限、`alias.rs` 别名建议、`errors.rs` 错误码
- [x] `vault.rs` 保险库、`keys.rs` 私钥（OpenSSH / PEM / PKCS8 / PuTTY，加密与否都支持；PuTTY 格式还没有测试）
- [x] `hostkey.rs` 主机指纹、`capture.rs` 输出截取
- [x] `pool.rs` 连接池：执行命令、会话、超时与取消（杀掉整棵进程树）、提前应答、后台任务
- [x] `transfer.rs` 上传下载

`tests/ssh.rs` 用本机临时 sshd 测试真实连接（在 WSL 里跑）。还没有实测的：ssh-agent 登录；核心在 Windows 上只通过了编译检查，没有运行过。

还没写，按这个顺序做：

1. [ ] `approvals.rs` 审批队列
2. [ ] `tools.rs` 三个工具：参数、返回结构、说明文字照搬原 `lib/tools.js`，去掉日志旁路分析
3. [ ] `mcp.rs` HTTP MCP（axum）：结构化结果的精简规则照搬原 `mcp/server.js`
4. [ ] `sshconfig.rs` 从 `~/.ssh/config` 导入（Windows 的，以及正在运行的 WSL 发行版的）
5. [ ] `service.rs` 总状态和界面请求，`main.rs` stdio 循环（现在的 `main.rs` 是空的）
6. [ ] 端到端测试：HTTP 客户端 → 审批 → 临时 sshd
7. [ ] 界面：先 `nsh.json` 主题、`DESIGN.md`（含动效清单）、`src/ui`，再做页面
8. [ ] 打包、README

## 接手须知

- 原实现：https://github.com/bcdws/dsh-ssh-helper 的 `lib/` 和 `mcp/`，行为以它为准，DSH 部分不移植。
- 有意与原实现不同的地方：
  - 不做后台自动重连和空闲断开，下次调用时再连。
  - 本地路径必须是绝对路径；不能指向本应用的数据目录。
  - 下载先写临时文件再改名，中断时不破坏旧文件。
  - 输出过长时同时保留真正的开头和结尾（原实现只保留末尾一段）。
  - 服务器上的日志目录是 `~/.local/state/ssh-helper/logs`，可用环境变量 `SSH_HELPER_LOG_DIR` 改。
- 主机指纹在登录成功之后才固定，由 `HostKeys::pin` 回调写进保险库。
- `Pool::connection(Target)` 发现地址、用户、别名或 `auth_id` 变化时会关掉旧连接。改密钥时要让 `auth_id` 跟着变。
- 界面程序启动参考：`process.spawn("asset:/…/ssh-core.exe", [], { stdin: "pipe", lines: true })`，NSH 0.11.0 起支持；`nsh.json` 里用 `"windows": { "assets": [...] }` 带上 exe。`nsh run` 下没有 `asset:`，开发时需要退回到 PATH 里的 `ssh-core`（要 `process.execute` 授权）。
- NSH 的 `net` 模块不能监听端口，所以 HTTP 服务只能放在核心里。
- 写界面前先读 https://nsh.dev/docs/design-guides.md 和 https://nsh.dev/docs/coding-guides.md ，每个元素用之前查 `https://nsh.dev/elements/<名字>.md`。
- 安装包 `-setup.exe` 需要 Inno Setup 6（`winget install JRSoftware.InnoSetup`），没有它只会得到目录和 zip。
- russh 的坑：自己先发 `close()` 的通道收不到结束消息；写 stdin 会等服务器开窗口，必须和读取并行并受期限约束。两处都已处理，见 `pool.rs`。

## 保险库

- 主密码（至少 8 个字符，NFKC 归一化）→ Argon2id → 包裹随机 32 字节数据密钥（AES-256-GCM）→ 加密 JSON 内容。附加数据覆盖版本、部分名和 KDF 参数。改密码只重新包裹。
- 原子写：临时文件 → fsync → 改名。
- 内容：主机、密钥、MCP token、设置（包括审批方式）。明文 `settings.json` 只有 `{port, tokenHash}`，这样锁定时也能校验客户端身份。
- 错误码：`bad_password`、`weak_password`、`locked`、`exists`、`vault_corrupt`。
- 主机：`{id, alias, host, port, user, auth: key|agent, keyId, remark, hidden, hostKey}`。密钥：`{id, name, privateKey, passphrase?, type, fingerprint, publicKey, createdAt}`。
- 只支持密钥和 ssh-agent 登录，不支持 SSH 密码登录。界面拿不到已保存的私钥。使用中的密钥不能删。

## 主机指纹

首次连接时固定到保险库。没有固定过、但本机 `known_hosts` 里有不一致的记录时拒绝。不一致就拒绝连接，界面显示新旧指纹，由用户决定是否信任新的。

## 审批

- 全局方式：`ask`（默认，每次询问）、`password`（每次输入主密码）、`off`。
- 顺序：护栏 → 审批 → 重新检查主机和护栏 → 连接。
- 每次调用一条；两条相同的并发调用各自需要批准。
- 调用只等到客户端超时前约 3 秒（没有上限时 10 分钟），然后返回 `approval_pending`；条目留在界面上，之后的批准对相同调用生效一次，10 分钟内有效。
- 客户端取消或断开时移除条目。可选“这个会话在这台主机上 N 分钟内不再询问”，只在内存里，锁定或改设置后失效。
- 锁定时的调用产生一条“解锁”请求；解锁后继续。锁定会拒绝所有等待中的调用。
- 错误码：`user_denied`（不要重试或改写）、`approval_pending`（什么都没执行，可以重复相同调用）。

## HTTP MCP

- 只监听 `127.0.0.1`，默认端口 7319，路径 `/mcp`。端口被占用时报错，不自动换。
- 校验 `Authorization: Bearer`、对端是本机、`Host` 和 `Origin` 是本机。
- Streamable HTTP：POST（`tools/call` 用 SSE 回应，15 秒保活，10 秒进度）、DELETE 结束会话、GET 返回 405。请求体上限 8 MB，会话上限 200。
- 协议版本：2025-11-25、2025-06-18、2025-03-26、2024-11-05。
- 每次调用的时间上限：设置优先；默认 Codex、Cursor、Claude 网页端 50 秒，magpie 45 秒，其他不限。到上限返回 `detached: true`，不终止命令。
- shell 会话按 MCP 会话隔离。

## 界面

页面：首次设置与解锁、主机、密钥、审批、MCP 连接（可复制的客户端配置）、活动记录（内存中最近约 200 条，已脱敏）、设置（审批方式、自动锁定、端口、开机启动）。托盘常驻，关闭窗口时收进托盘。审批窗口出现时不抢焦点，完整显示命令，并把控制字符、双向文字和零宽字符标出来。
