# 任务 84：安装态资源基线与成本可见验收

- 负责人：高廷凯 / 任务 84 执行代理
- 分支：`test/task84-resource-baseline-20270101`
- 基线：`origin/main` `9dd621bdeaac5de64af536423df16567fd109677`（任务 83 / PR #267 合并后）
- 状态：实现与校准中，PR 待创建/验证；未合并、未发布。
- 修改范围：共享资源采样与预算校验脚本、Windows/macOS 安装态资源探针接线、质量门自测、任务 84 交接及对应状态文档。
- 边界：只使用 GitHub-hosted runner 的隔离安装包、隔离目录、本地回环 fixture 和真实官方 Claude Code CLI；不访问真实账号、生产数据或用户真实项目，不终止任何非本探针进程。

## 问题

PRD 的“成本可见”和架构“轻量化与资源生命周期”要求两个平台分别记录冷启动、空闲工作台与 daemon、执行中工作台与 Agent 子进程、日志/transcript/缓存增长和退出残留，并用实测预算做回归。此前 Windows 只打印部分资源行和日志总量，macOS 只打印桌面/daemon 采样；没有每 commit 的机器可读 JSON，也没有可执行预算、退出残留身份核验和负向校验。

## 机制

### 共享采样与预算校验

`scripts/resource_baseline.py` 负责跨平台采样与失败关闭：

- 进程表只读取有界字段：PID、父 PID、RSS 字节、累计 CPU 秒、启动时间；Windows 通过无 profile 的 PowerShell `Win32_Process`，macOS 通过固定列 `/bin/ps`。命令有超时和输出字节上限，超限、不可读、缺字段均显式失败。
- 以桌面根进程、内置 daemon 进程和 Agent 根进程拆分计量。`workbench` 为桌面进程树中排除 daemon 与 Agent 后的桌面/WebView/辅助进程，`daemon` 为 daemon 子树排除 Agent 后的进程，`agent` 为官方 CLI 根及其后代，另有 `total` 合并值。
- 每个采样点记录进程身份（PID、父 PID、启动时间）、角色、RSS 字节、累计 CPU 秒和父链完整性。缺根进程、缺 daemon、父链断裂、启动时间倒置、PID 复用身份变化、同阶段 Agent 消失或进程指标不可读时失败关闭；空闲 Agent 不存在显示为 `unavailable` 的 `not_started`，不写 0 冒充成功。
- 隔离目录只统计文件名后缀与文件字节总数，不读取正文、不跟随符号链接；产出的标签为 `appData`、`cliProfile`，并区分 `logTranscriptBytes` 与 `otherBytes`。条目数、深度或总字节超界时失败关闭。
- 退出时按采集中观察到的全部 PID + 启动时间确认无同身份残余；仅 PID 相同但启动时间不同计为 PID 复用，不误报残留；无法读取身份时失败关闭。
- `scripts/resource-budgets.json` 保存校准后的平台上界与推导记录。`observe` 仅用于首个校准 head 采集真实样本；最终 PR head 使用 `calibrated` 并由 `evaluate` 对每个指标执行上界断言。

### Windows 安装态

复用 `scripts/check-native-file-reference.ps1` 的 NSIS 安装态真实 Claude loopback UI 流程，不替换或放宽原审批、会话隔离、重启续接断言。探针新增：

- 启动到主窗口可见的冷启动毫秒；
- CLI 启动前空闲双采样 `idle-1`/`idle-2`；
- 原流程的 `cli-ready`、`active-1`、`active-2` 与审批后阶段采样；
- 最终正常退出后的全身份残留确认、隔离目录扫描与预算评估；
- `$RUNNER_TEMP/agentterm-resource-windows.json` artifact。

### macOS 安装态

新增 `scripts/macos-resource-host.swift` 与 `scripts/check-macos-packaged-resources.py`，挂载安装态 DMG 后运行其中 `.app`：

- Swift host 只负责启动 app、确认主窗口可见、记录真实冷启动时间并按文件信号走正常退出；
- app 自动启动包内 `agenttermd`，确认 `/healthz` 发布 `pty/direct` 与 `pty/start` 后，通过本地认证 RPC 启动真实官方 Claude Code CLI（隔离官方 npm 包 2.1.358）执行一次性 loopback prompt；不使用回显程序伪装 Agent；
- 记录 `idle-1`、`idle-2`、`cli-ready`、`active-1`、`active-2`、`post-cli-exit` 与 `post-exit`，并保存真实 PTY 累计输出字节差（不保存输出正文）；
- 结束后只针对本次启动且启动身份匹配的 app/daemon 做清理，并校验全部已观察进程身份无残留；
- `$RUNNER_TEMP/agentterm-resource-macos.json` artifact。

### 回归与负向自测

- `scripts/resource_baseline.py self-test` 纳入 `Project quality`，覆盖缺根、缺父链、PID/启动身份不一致、子进程早于父进程启动、平台命令输出超限、目录扫描超界、退出残留失败和真实全零/不可读不冒充成功。
- `src-tauri/src/resource_usage.rs` 新增缺根、异常启动时间和缺样本子进程的 partial/fail-closed 回归。

## 采样定义

- 冷启动：app 进程启动到主窗口可见，单位 ms。
- 空闲 RSS：`idle-1`/`idle-2` 各分组 RSS 峰值，工作台与 daemon 分开，单位 bytes。
- 空闲 CPU：`idle-2 - idle-1` 的累计 CPU 秒差及换算百分比，单位 CPU-s / %。
- 执行 RSS：`cli-ready`、`active-1`、`active-2` 各分组 RSS 峰值，单位 bytes。
- 执行 CPU：`active-2 - active-1` 的累计 CPU 秒差及换算百分比，单位 CPU-s / %。
- 存储：`appData` 与 `cliProfile` 的峰值、相对基线的增长、`.log/.jsonl/.ndjson` 字节，单位 bytes。
- 真实输出：macOS 为 daemon PTY `endOffset - startOffset`；两平台同时记录磁盘 transcript/log 字节，单位 bytes。
- 退出残留：正常退出后同 PID+启动身份仍存在的已观察进程数，单位 count。

## 预算推导

待校准：将在精确 PR head 上串行触发仅 Windows 与仅 macOS `Build packages`，读取真实 JSON artifact 后登记冷启动、工作台/daemon/Agent RSS 与 CPU、存储峰值/增长预算及 hosted runner 余量；不使用固定假数字。

## 验证

- 本机仅源码阅读、编辑和 diff 审查，未运行测试、构建、lint、格式、类型检查或 `git diff --check`；真实证据只认精确 PR head 的 GitHub Actions。
- `Project quality`、仅 Windows 与仅 macOS `Build packages` 的精确 head、run、artifact 名称和实测结果待回填。

## 待核实项

- GitHub-hosted runner 上的冷启动、RSS/CPU 与存储基线只代表该隔离环境，不代表 Apple Silicon 真机、Windows 真实用户桌面或长期运行。
- 真实 Apple Silicon 真机、Developer ID 签名、公证、正式安装/升级、真实在线模型账号和生产数据边界仍需单独验收。
