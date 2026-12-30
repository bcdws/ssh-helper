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
bin/                     ssh-core.exe，不进 git，打包前从 WSL 复制过来
scripts/release.ps1       打包、签名，结果在 dist/
.github/workflows/       ci.yml 测试；release.yml 推送 v* 标签时发版
core/                     后台核心 ssh-core.exe：Rust，SSH 连接池、保险库、审批、护栏、HTTP MCP
```

- 界面用 `process.spawn("asset:/…/ssh-core.exe")` 启动核心，两边用 stdio 逐行收发 JSON。没有管理端口。核心的 stdout 只能输出协议消息，日志写 stderr；stdin 关闭后核心退出。
- 不用 Node，不用 Electron，没有 DSH 相关代码。

## 开发

- 界面：需要 NSH 0.11.1 或更新（`nsh upgrade`）。`nsh check`、`nsh build`、`nsh test`、`nsh run`。不需要 Rust。
- 核心：Windows 上没有 Rust，用 WSL 里的 Rust 编译。在 Windows 终端里可以直接这样调：
  ```powershell
  # 测试（需要 WSL 里有 /usr/sbin/sshd 和 ssh-keygen）
  wsl bash -lc 'cd /mnt/d/work2/SshHelper.NSH/core && CARGO_TARGET_DIR=$HOME/.cache/ssh-helper-target cargo test'
  # 生成 ssh-core.exe，在 WSL 的 ~/.cache/ssh-helper-target-win/x86_64-pc-windows-msvc/release/
  wsl bash -lc 'cd /mnt/d/work2/SshHelper.NSH/core && CARGO_TARGET_DIR=$HOME/.cache/ssh-helper-target-win cargo xwin build --release --target x86_64-pc-windows-msvc'
  # 复制到 bin/，再打包（结果在 .nsh/out/）
  wsl bash -lc 'mkdir -p /mnt/d/work2/SshHelper.NSH/bin && cp $HOME/.cache/ssh-helper-target-win/x86_64-pc-windows-msvc/release/ssh-core.exe /mnt/d/work2/SshHelper.NSH/bin/'
  nsh package --target windows
  ```
  编译产物不要放在 `/mnt/d`，很慢。
- `asset:/` 程序在 `nsh run` 下不可用，只在打包后的应用里可用。

## 发版

应用用 `nsh/updater` 从 GitHub Releases 更新，清单要有签名。

1. 改 `nsh.json` 的 `version` 和 `build`、`core/Cargo.toml` 的 `version`（跑一次 cargo 让 `Cargo.lock` 跟上），在 `CHANGELOG.md` 顶部加这个版本的一节。
2. 提交到 `main`，再推送标签：`git tag v0.3.0 && git push origin v0.3.0`。CI 会先测试，再编译、打包、签名、发布。标签和版本不一致就失败。

- 签名私钥放在仓库的 Actions secret `UPDATE_KEY` 里，对应的公钥是 `nsh.json` 的 `updater.publicKey`。私钥不进仓库，要另外备份：丢了的话，已安装的应用收不到更新，只能手动重装。
- 应用匿名下载，所以放 Release 的仓库必须公开。
- 本地试打包：`pwsh scripts/release.ps1 -Tag v<版本> -Key <私钥文件>`。

## 规则

- 工具固定 3 个：`ssh_hosts`、`ssh_run`、`ssh_transfer`。读、搜、改文件都走 `ssh_run`，不加文件工具。
- 护栏（`core/src/policy.rs`）留在工具内部，只拦会让机器报废的命令。误报按 bug 处理。改规则时同时补 `core/tests` 里拦截和放行两类用例。
- 没有按主机分级的标记。
- 应用从不自己删除服务器上的文件。
- 私钥只能通过界面里的“安装到本机”和“导出备份”离开保险库，每次都要主密码，PIN 不行。不给 AI 提供对应的工具。安装从不覆盖已有文件。
- PIN 只能解锁和批准。用它封装的数据密钥只存在保险库内容里和内存里，不能明文放在文件头：几位数字挡不住离线穷举。
- 错误提示不能透露隐藏主机的存在。私钥、口令、主密码不能出现在日志、错误信息或发给界面的数据里。
- 审批方式存在保险库里，不放明文配置：否则本机的 AI 改一个文件就能关掉询问。
- 测试用的主机一律用 TEST-NET 地址（`192.0.2.x`），或测试自己起的本机临时 sshd。不改 `~/.ssh/config`，不连接真实服务器。
