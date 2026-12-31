# AGENTS.md

SSH Helper：Windows 桌面应用。在界面里管理 SSH 主机和私钥（加密保存），通过本机 HTTP 向 AI 客户端提供 MCP 服务，每次操作可以要求先批准或输入主密码。

设计与进度见 [docs/PLAN.md](docs/PLAN.md)，动手前先读。

## 结构

```
nsh.json  App.tsx  src/   界面：NSH（Native Shell）TSX，只负责显示和输入
  src/core/              核心进程的连接、消息类型、状态
  src/ui/                组件和图标；页面只用这里的组件，规则见 DESIGN.md
  src/pages/             各个页面
  src/test/              界面测试用的假核心
bin/                     ssh-core.exe，不进 git，打包前从编译结果复制过来
scripts/release.ps1       打包、签名，结果在 dist/
.github/workflows/       ci.yml 测试；release.yml 推送 v* 标签时发版；actions/prepare 两边共用的编译和缓存
core/                     后台核心 ssh-core.exe：Rust，SSH 连接池、保险库、审批、护栏、HTTP MCP
```

- 界面用 `process.spawn("asset:/…/ssh-core.exe")` 启动核心，两边用 stdio 逐行收发 JSON。没有管理端口。核心的 stdout 只能输出协议消息，日志写 stderr；stdin 关闭后核心退出。
- 不用 Node，不用 Electron，没有 DSH 相关代码。

## 开发

- 界面：需要 NSH 0.11.1 或更新（`nsh upgrade`）。`nsh check`、`nsh build`、`nsh test`、`nsh run`。不需要 Rust。
- 核心：在 Windows 上编译，需要 Rust（`x86_64-pc-windows-msvc`）和 Visual Studio 生成工具（C++ 链接器、Windows SDK）。编译产物放在仓库外。在 PowerShell 里：
  ```powershell
  $env:CARGO_TARGET_DIR = "$env:LOCALAPPDATA\ssh-helper-target"
  cd D:\work2\SshHelper.NSH\core
  cargo build --release --locked --target x86_64-pc-windows-msvc
  # 复制到 bin/，再打包（结果在 .nsh/out/）
  cd ..
  New-Item -ItemType Directory -Force bin | Out-Null
  Copy-Item "$env:CARGO_TARGET_DIR\x86_64-pc-windows-msvc\release\ssh-core.exe" bin\
  nsh package --target windows
  ```
- 核心测试要用到 Linux 的 sshd，在 WSL 里跑（需要 `/usr/sbin/sshd` 和 `ssh-keygen`），CI 里也会跑：
  ```powershell
  wsl bash -lc 'cd /mnt/d/work2/SshHelper.NSH/core && CARGO_TARGET_DIR=$HOME/.cache/ssh-helper-target cargo test'
  ```
- `asset:/` 程序在 `nsh run` 下不可用，只在打包后的应用里可用。

## 发版

应用用 `nsh/updater` 从 GitHub Releases 更新，清单要有签名。

1. 改 `nsh.json` 的 `version` 和 `build`、`core/Cargo.toml` 的 `version`（跑一次 cargo 让 `Cargo.lock` 跟上），在 `CHANGELOG.md` 顶部加这个版本的一节。
2. 提交到 `main`，再推送标签：`git tag v0.3.0 && git push origin v0.3.0`。CI 会先测试，再编译、打包、签名、发布。标签和版本不一致就失败。

- `main` 上的 CI 每次都试打包一遍，存下核心的依赖和 NSH 的运行程序；发版只读这份缓存。换了 NSH 或 Rust 版本后，先推 `main`，等它的 CI 跑完再推标签，否则发版要从头编译（约 10 分钟）。
- 签名私钥放在仓库的 Actions secret `UPDATE_KEY` 里，对应的公钥是 `nsh.json` 的 `updater.publicKey`。私钥不进仓库，要另外备份：丢了的话，已安装的应用收不到更新，只能手动重装。
- 应用匿名下载，所以放 Release 的仓库必须公开。
- 本地试打包：`pwsh scripts/release.ps1 -Tag v<版本> -Key <私钥文件>`。

## 规则

- 工具固定 3 个：`ssh_hosts`、`ssh_run`、`ssh_transfer`。读、搜、改文件都走 `ssh_run`，不加文件工具。
- 工具层保持薄：AI 自己会的不替它做，也不在说明里教。工具只负责它做不到的（连接、审批、护栏、脱敏），说明只写它猜不到的事实，错误要说清楚。
- 护栏（`core/src/policy.rs`）留在工具内部，只拦会让机器报废的命令。误报按 bug 处理。改规则时同时补 `core/tests` 里拦截和放行两类用例。
- 没有按主机分级的标记。
- 应用从不自己删除服务器上的文件。
- 终端（`core/src/terminal.rs`、`src/TerminalWindow.tsx`）是给用户自己用的，不经过审批和护栏。不给 AI 任何途径读到或输入，里面的内容不记录、不写日志。
- 导入是复制一份，之后应用和本机的 `~/.ssh` 互不相干：在应用里改名、删除，都不动本机的密钥文件和 SSH 配置。写 `~/.ssh` 的只有“安装到本机”。
- 私钥只能通过界面里的“安装到本机”和“导出备份”离开保险库，每次都要验证：安装用主密码或 PIN，导出只认主密码。不给 AI 提供对应的工具。安装从不覆盖已有文件。
- 设了 PIN 之后，要主密码的地方都可以用 PIN，只有两处例外：导出备份、更改主密码。几位数字挡不住离线穷举，所以重新打开应用后能用 PIN，全靠安全芯片（TPM，`core/src/chip.rs`）限制次数：没有芯片就仍要主密码，不能改成只用 PIN 封装或 DPAPI 封装存在磁盘上（本机的 AI 能读能试）。
- 错误提示不能透露隐藏主机的存在。私钥、口令、主密码不能出现在日志、错误信息或发给界面的数据里。
- 审批方式存在保险库里，不放明文配置：否则本机的 AI 改一个文件就能关掉询问。
- 测试用的主机一律用 TEST-NET 地址（`192.0.2.x`），或测试自己起的本机临时 sshd。不改 `~/.ssh/config`，不连接真实服务器。
