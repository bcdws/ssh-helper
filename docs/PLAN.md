# 设计与进度

## 进度

核心、界面、打包都已完成。核心 54 个测试（`core/`，在 WSL 里跑），界面 24 个测试（`src/App.test.tsx`、`src/Security.test.tsx`），全部通过。

- [x] `policy.rs` 护栏：与原实现在约 19.7 万条生成的命令上结论完全一致；仓库里留了 3218 条样本
- [x] `redact.rs` 输出脱敏：与原实现在 4000 段文本上一致
- [x] `vault.rs`、`keys.rs`、`hostkey.rs`、`pool.rs`（密钥、密码、ssh-agent 登录，跳板机）、`transfer.rs`
- [x] `approvals.rs` 审批队列、`activity.rs` 活动记录、`core.rs` 共享状态
- [x] `tools.rs` 三个工具、`mcp.rs` HTTP MCP、`sshconfig.rs` 导入、`service.rs` 界面请求、`main.rs` stdio 循环
- [x] 界面、托盘、审批窗口
- [x] `install.rs` 把密钥安装到本机 `~/.ssh`；备份与恢复（`vault.rs`）
- [x] `nsh package`：得到目录、zip 和安装包
- [x] 0.3.0：密钥类型、PIN、询问一次、两段密钥的备份、应用内更新、发版 CI

实际跑过的：

- `tests/ssh.rs`、`tests/login.rs`、`tests/service.rs` 用本机临时 sshd（在 WSL 里跑）。
- Windows 上的 `ssh-core.exe`：连接 WSL 里的临时 sshd，执行命令（含中文输出）、上传、扫描 SSH 配置、锁定、拒绝第二个实例、stdin 关闭后退出。
- 真界面 + 真核心：设主密码、导入私钥、加主机、MCP 调用弹出审批、允许后客户端拿到结果。
- 打包后的应用：启动核心并监听端口、关到托盘、审批窗口出现且不抢焦点、再次启动时唤回主窗口、应用被强制结束后核心也退出。
- 安装包：静默安装到当前用户、运行、卸载；卸载后程序文件、快捷方式和注册项都清掉，数据保留。安装包没有代码签名。
- 换电脑（真的 Windows 核心、临时目录）：0.1.0 建的保险库用 0.2.0 打开、导出、在另一处恢复、安装密钥，Windows 自带的 OpenSSH 能读；写进 WSL 后权限是 700 / 600。0.2.0 的安装包只构建，没有试装。
- 更新：打包好的 0.3.0（另一个应用 ID 和数据目录）从本机的更新源升级到 0.3.1，核心在运行时也能替换，重启后是新版本。

还没有实测的：

- 发版 CI 和从真实的 GitHub Release 更新（`scripts/release.ps1` 在本地跑通过）
- ssh-agent 登录
- 系统的打开、保存文件对话框（界面测试里用假的代替）
- 真实的 Claude Code / Codex / Cursor 客户端（只用 HTTP 请求模拟过）
- 开机启动、只用键盘操作、读屏、减少动态效果、放大文字

已知限制：Windows 版 `ssh-keygen -m PKCS8` 生成的带口令私钥读不了，会误报“口令不正确”（在 Windows 上跑 `cargo test --lib` 时也因此有一项失败）。

## 接手须知

- 原实现：https://github.com/bcdws/dsh-ssh-helper 的 `lib/` 和 `mcp/`，护栏、脱敏和期限以它为准，DSH 部分不移植。
- 有意与原实现不同的地方：
  - 工具只保留必要参数，结果是纯文本，不返回结构化内容；失败时以 `[error: <错误码>]` 结尾。
  - 支持密码登录（含键盘交互）和跳板机。
  - 不做后台自动重连和空闲断开，下次调用时再连。
  - 本地路径必须是绝对路径；不能指向本应用的数据目录。
  - 下载先写临时文件再改名，中断时不破坏旧文件。
  - 输出过长时同时保留真正的开头和结尾（原实现只保留末尾一段）。
  - 服务器上的日志目录是 `~/.local/state/ssh-helper/logs`，可用环境变量 `SSH_HELPER_LOG_DIR` 改。
- 主机指纹在登录成功之后才固定，由 `HostKeys::pin` 回调写进保险库。
- `Pool::connection(Target)` 发现地址、用户或 `auth_id` 变化时会关掉旧连接。只换别名时连接照用，之后的错误信息和日志文件名用新名字。改密钥时要让 `auth_id` 跟着变。跳板机的地址、登录方式或指纹变化也算。
- `src/core/link.ts` 先启动 `asset:/bin/ssh-core.exe`，失败时退回 PATH 里的 `ssh-core`（`nsh run` 下没有 `asset:`）。
- `nsh.json` 的 `window` 只对第一次打开的窗口有效。从托盘重新打开的窗口用 `src/App.tsx` 里 `<Window>` 的属性，两处要一致。
- 审批窗口里不要放 `Toaster`：提示条会盖住按钮。
- NSH 的 `net` 模块不能监听端口，所以 HTTP 服务只能放在核心里。
- 写界面前先读 https://nsh.dev/docs/design-guides.md 和 https://nsh.dev/docs/coding-guides.md ，每个元素用之前查 `https://nsh.dev/elements/<名字>.md`。
- 安装包 `-setup.exe` 需要 Inno Setup 6（`winget install JRSoftware.InnoSetup`），没有它只会得到目录和 zip。
- russh 的坑：自己先发 `close()` 的通道收不到结束消息；写 stdin 会等服务器开窗口，必须和读取并行并受期限约束。两处都已处理，见 `pool.rs`。

## 保险库

- 主密码（至少 8 个字符，NFKC 归一化）→ Argon2id → 包裹随机 32 字节数据密钥（AES-256-GCM）→ 加密 JSON 内容。附加数据覆盖版本、部分名和 KDF 参数。改密码只重新包裹。
- 原子写：临时文件 → fsync → 改名。
- 内容：主机、密钥、MCP token、设置（包括审批方式）。明文 `settings.json` 只有 `{port, tokenHash}`，这样锁定时也能校验客户端身份。
- 错误码：`bad_password`、`weak_password`、`locked`、`exists`、`vault_corrupt`、`bad_pin`、`pin_off`、`bad_backup_keys`。
- 主机：`{id, alias, host, port, user, auth: key|password|agent, keyId, jumpId, remark, hidden, hostKey}`。密钥：`{id, name, privateKey, passphrase?, type, fingerprint, publicKey, createdAt, file?, sites[]}`。
- 主机的登录密码另存在保险库的 `passwords` 里，发给界面的只有 `hasPassword`。界面拿不到已保存的私钥和密码。`host.hide` 只改 `hidden`，并撤销这台主机上的“一段时间内都允许”；等待中的调用批准后也会因为找不到主机而失败，正在执行的命令不中断。使用中的密钥不能删。
- PIN（4 或 6 位）：用 PIN 派生的密钥再封装一份数据密钥，存在加密内容里；打开后留在内存里，锁定也保留。连续错 5 次停用，直到用一次主密码，重启不会重新计数。除了导出备份和更改主密码，要主密码的地方都可以用 PIN（更改主密码也算例外，否则凭 PIN 改了主密码就能导出）。
- 重启后用 PIN：`pin.json` 里的数据密钥用“PIN 派生的密钥 + 芯片保管的随机密钥”封装。随机密钥由 TPM 里的 RSA 密钥加密，解开要给出 PIN 派生的授权值；输错由芯片计数，满了就锁（通常 32 次，之后每 2 小时才恢复一次），这个限制是全机共用的，所以应用自己到 5 次就停。芯片建密钥要几秒，在 PIN 第一次输对之后放到后台做。文件里的 `salt` 要和保险库里的 PIN 一致，改 PIN、关 PIN、恢复备份都会作废它。它不进备份，换电脑无效。没有芯片时没有这个文件。
- 备份：两段密钥（各至少 8 个字符，顺序无所谓）→ Argon2id → 加密 `{整个 vault.json, 数据密钥}`，不含端口（它在 `settings.json`）。所以恢复后主密码和 PIN 都是原来的。导出要主密码。0.2.0 的备份就是 `vault.json` 本身，用主密码打开，仍然支持（恢复时另存的 `vault.<时间>.json` 也是这种）。恢复前先验证，再把原来的文件另存为 `vault.<时间>.json`。令牌也一起恢复，所以旧的客户端配置继续有效。损坏的保险库也可以这样恢复。

## 安装密钥到本机

给 git 这类自己读 `~/.ssh` 的程序用。私钥只在这里离开保险库。

- 只能在界面里发起，每次验证主密码或 PIN；MCP 没有对应的工具。
- `key.plan` 只看不写；`key.install` 带上用户看过的配置文字，不一致就拒绝（`changed`）。
- 不覆盖任何文件：同名不同内容时要求换名。`config` 先备份成 `config.bak.<时间>`，只在末尾追加（不改名替换，它可能是指向 dotfiles 的链接）；已经有这个网站的配置时不动，只提示。
- 新文件先设好权限再写内容：WSL 里用 `chmod`，Windows 上用 `icacls`。PuTTY 格式转成 OpenSSH，口令保留。
- 从 SSH 配置导入时，代码网站（GitHub 等，或用户名是 `git`）只导入密钥，并记住文件名、网站、实际地址和端口（例如 `ssh.github.com:443`）。同一把密钥在几个配置里出现，或用于几个网站，只列一行；保险库里已有的不能再选。主机改过名的，按地址、端口、用户和跳板机认出来，`savedAs` 是它现在的名字；跳板机改过名也一样能对上。
- `key.rename` 只改保险库里的名称。主机改名走 `host.save`：只改别名或备注时，“一段时间内都允许”和连接都保留，改其他任何一项都会作废全部授权。两者和删除一样，只动保险库，不碰本机的 `~/.ssh`。

## 主机指纹

首次连接时固定到保险库。跳板机逐个校验，各用自己的指纹。没有固定过、但本机 `known_hosts` 里有不一致的记录时拒绝。端口不是 22 时只看 `[主机]:端口` 的记录，不看 22 端口的。不一致就拒绝连接，界面显示新旧指纹，由用户决定是否信任新的。

## 审批

- 全局方式：`ask`（默认，询问）、`password`（询问并输入主密码或 PIN）、`off`（不询问）。放宽方式或加长不再询问的时长都要主密码或 PIN。
- 审批窗口里可以只允许这次，或一段时间内都允许。0.3.0 的 `once`（询问一次）和 `ask` 只差默认按钮，已合并：读到时当作 `ask`。时长是设置 `grantMinutes`（1–480，默认 10），以核心里的为准，界面只说要不要。
- 顺序：护栏 → 审批 → 重新检查主机和护栏 → 连接。
- 每次调用一条；两条相同的并发调用各自需要批准。
- 调用只等到客户端超时前约 3 秒（没有上限时 10 分钟），然后返回 `approval_pending`；条目留在界面上，之后的批准对相同调用生效一次，10 分钟内有效。
- 客户端取消或断开时移除条目。可选“这个会话在这台主机上一段时间内不再询问”，只在内存里，锁定或改设置后失效。
- 锁定时的调用产生一条“解锁”请求；解锁后继续。锁定会拒绝所有等待中的调用。
- 错误码：`user_denied`（不要重试或改写）、`approval_pending`（什么都没执行，可以重复相同调用）。

## 更新

- `nsh/updater`，来源是 `nsh.json` 的 `updater`：GitHub Releases 的 `latest.json`，有 `publicKey`，签名不对就拒绝。
- 打开时和每 24 小时查一次，只提醒。安装前先停掉核心（Windows 不能替换正在运行的程序），失败时重新启动核心。
- 核心静态链接 C 运行库（`core/.cargo/config.toml`），没装 VC 运行库的电脑也能运行。

## HTTP MCP

- 只监听 `127.0.0.1`，默认端口 7319，路径 `/mcp`。端口被占用时报错，不自动换。
- 校验 `Authorization: Bearer`、对端是本机、`Host` 和 `Origin` 是本机。
- Streamable HTTP：POST（`tools/call` 用 SSE 回应，15 秒保活，10 秒进度）、DELETE 结束会话、GET 返回 405。请求体上限 8 MB，会话上限 200。
- 协议版本：2025-11-25、2025-06-18、2025-03-26、2024-11-05。
- 每次调用的时间上限：设置优先；默认 Codex、Cursor、Claude 网页端 50 秒，magpie 45 秒，其他不限。到上限返回 `detached: true`，不终止命令。
- shell 会话按 MCP 会话隔离。

## 界面

页面：首次设置与解锁、主机、密钥、审批、MCP 连接（可复制的客户端配置）、活动记录（内存中最近约 200 条，已脱敏）、设置（审批方式、自动锁定、PIN、备份、端口、开机启动、更新）。托盘常驻，关闭窗口时收进托盘。审批窗口出现时不抢焦点，完整显示命令，并把控制字符、双向文字和零宽字符标出来。
