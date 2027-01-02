# 任务 84：安装态资源基线与成本可见验收

- 负责人：高廷凯 / 任务 84 执行代理
- 分支：`test/task84-resource-baseline-20270101`
- 基线：`origin/main` `9dd621bdeaac5de64af536423df16567fd109677`（任务 83 / PR #267 合并后）
- 状态：实现与校准完成；主功能精确代码 head `7b0299c8ce75a8818d3b6401a30a34566aa82180` 已依次通过 `Project quality`、仅 Windows 与仅 macOS `Build packages`，随后 Windows PTY Job 测试夹具完成无行为变更的稳定化（见“回归与负向自测”）。[PR #268](https://github.com/SophiaData/AgentTerm/pull/268) 未合并、未发布；最终 PR head 的精确门禁以 PR #268 当前 checks 为准。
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
- app 自动启动包内 `agenttermd`，确认 `/healthz` 发布 `pty/direct` 与 `pty/start` 后，通过本地认证 RPC 以与质量门相同的交互式参数启动真实官方 Claude Code CLI（隔离官方 npm 包 2.1.358）；探针应答 PTY 终端查询，等待提示符后发送固定 loopback prompt，并核对真实输出与正常退出；
- 记录 `idle-1`、`idle-2`、`cli-ready`、`active-1`、`active-2`、`post-cli-exit` 与 `post-exit`，并保存真实 PTY 累计输出字节差（不保存输出正文）；
- 结束后只针对本次启动且启动身份匹配的 app/daemon 做清理，并校验全部已观察进程身份无残留；
- `$RUNNER_TEMP/agentterm-resource-macos.json` artifact。

### 回归与负向自测

- `scripts/resource_baseline.py self-test` 纳入 `Project quality`，覆盖缺根、缺父链、PID/启动身份不一致、子进程早于父进程启动、平台命令输出超限、目录扫描超界、退出残留失败和真实全零/不可读不冒充成功。
- `src-tauri/src/resource_usage.rs` 新增缺根、异常启动时间和缺样本子进程的 partial/fail-closed 回归。
- Windows PTY Job 回归夹具的连续失败均在 20 秒内出现 `rootExited=false`，且 staged/正式 PID 文件都不存在，根因是夹具依赖 PowerShell 冷启动链。现改为 wrapper `.cmd` 直接调用当前测试二进制的 `#[ignore]` helper，helper 原子写自身 PID 后休眠；原 Job 归属、root 退出后仍存活和 Job 关闭后死亡的断言及等待阈值均保留，未改生产 Job 逻辑。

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

预算已按 GitHub-hosted runner 的真实安装态样本冻结，状态为 `calibrated`。计算口径为：冷启动增加 1 秒；每项 RSS 上限取“实测值向上取整到下一个 16 MiB”与“实测值加 15% 后再向上取整到下一个 16 MiB”的较大值，确保至少 15% 余量；`appData` 向上取整到 4 MiB，`cliProfile` 向上取整到 32 MiB；日志/transcript 单独留 2 MiB；空闲 CPU 分别允许 0.25 CPU-s，执行中工作台、daemon、Agent 与总计分别允许 0.5 CPU-s（不使用 0 作为永久上限）；退出残留硬保持 0。算法和 run 绑定写在 `scripts/resource-budgets.json` 的 `derivation`。

| 指标                                                   | 样本来源                               |                                                   实测 |                                                                                        冻结上限 |
| ------------------------------------------------------ | -------------------------------------- | -----------------------------------------------------: | ----------------------------------------------------------------------------------------------: |
| Windows 冷启动                                         | run `53214712134`（commit `5c282aed`） |                                                 733 ms |                                                                                        1,733 ms |
| Windows 空闲 RSS（workbench / daemon）                 | 同上                                   |                             364,728,320 / 15,740,928 B |                                                 436,207,616（+19.60%）/ 33,554,432（+113.17%）B |
| Windows 执行 RSS（workbench / daemon / agent / total） | 同上                                   | 461,918,208 / 24,961,024 / 210,710,528 / 697,589,760 B |  536,870,912（+16.23%）/ 33,554,432（+34.43%）/ 251,658,240（+19.43%）/ 805,306,368（+15.44%）B |
| Windows 空闲 CPU（workbench / daemon）                 | 同上                                   |                               0.015625 / 0.03125 CPU-s |                                                                               0.25 / 0.25 CPU-s |
| Windows 执行 CPU（workbench / daemon / agent / total） | 同上                                   |        0.109375 / 0.015625 / 0.015625 / 0.140625 CPU-s |                                                                     0.5 / 0.5 / 0.5 / 0.5 CPU-s |
| Windows 存储（appData / cliProfile / log-transcript）  | 同上                                   |               26,220,335 / 21,049,323 / 641,769 B 峰值 |                                                           33,554,432 / 33,554,432 / 2,097,152 B |
| macOS 冷启动                                           | run `53218654816`（commit `7edbb12d`） |                                               1,548 ms |                                                                                        2,548 ms |
| macOS 空闲 RSS（workbench / daemon）                   | 同上                                   |                               79,495,168 / 5,128,192 B |                                                 100,663,296（+26.63%）/ 16,777,216（+227.16%）B |
| macOS 执行 RSS（workbench / daemon / agent / total）   | 同上                                   |   79,446,016 / 5,472,256 / 201,195,520 / 280,985,600 B | 100,663,296（+26.71%）/ 16,777,216（+206.59%）/ 234,881,024（+16.74%）/ 335,544,320（+19.42%）B |
| macOS 空闲 CPU（workbench / daemon）                   | 同上                                   |                                      0.03 / 0.01 CPU-s |                                                                               0.25 / 0.25 CPU-s |
| macOS 执行 CPU（workbench / daemon / agent / total）   | 同上                                   |                              0 / 0 / 0.01 / 0.01 CPU-s |                                                                     0.5 / 0.5 / 0.5 / 0.5 CPU-s |
| macOS 存储（appData / cliProfile / log-transcript）    | 同上                                   |                   412,028 / 20,542,802 / 99,135 B 峰值 |                                                            4,194,304 / 33,554,432 / 2,097,152 B |
| 两平台退出残留                                         | 各自 artifact `post-exit`              |                   0 / 0（12 / 4 identities，reused 0） |                                                                                           0 / 0 |

Windows 的自校准样本 run `53214712134` 跑在 `5c282aed`；随后 `7edbb12d` 仅修改 macOS 资源探针，没有改 Windows 探针。macOS 样本 run `53218654816` 的 artifact 为 `agentterm-resource-baseline-macos-15`（digest `f695129f187c3a088925ba47720fd96fdb06d74303662ad34c1f6a4bfea90954`），记录真实官方 Claude Code 输出 2,797 B、退出码 0，以及 `post-exit` 4 个身份全部确认消失。两份 artifact 仅保留标签、计数、字节、毫秒、PID/启动身份和缺失原因，没有原始 PTY、环境、命令、凭据或路径。

## 验证

- 本机仅源码阅读、编辑和 diff 审查，未运行测试、构建、lint、格式、类型检查或 `git diff --check`；真实证据只认精确 PR head 的 GitHub Actions。
- `7edbb12dfea4bb2c13f3d702fb1b5c5db242b3c3` 的 `Project quality` run `53218643444` 已通过；同 head 的仅 macOS `Build packages` run `53218654816` 也以观察态成功（`desktop (macos-15)` 与 `macos-resource-baseline` 均成功），仅用于取得样本。
- 观察校准 run 中 Windows 为 `Build packages` `53214712134`，这些带 `observe` 预算的运行只用于提取真实样本，不作为最终门禁。
- 冻结 `calibrated` 预算后，本次回填前的精确代码 head `7b0299c8ce75a8818d3b6401a30a34566aa82180` 已依次通过三道门禁，运行 `headSha` 均与该 commit 精确一致：
  - `Project quality` run `53221315299` attempt 2 成功。首轮 `rust-windows` 的既有回归 `windows_cmd_descendant_stays_in_job_and_dies_when_job_closes` 60 秒超时（635 passed / 1 failed），仅重跑失败 job 一次后通过；未修改断言。
  - 仅 Windows `Build packages` run `53224246218` 成功：`desktop (windows-latest)`、`windows-codex-reference`、`windows-data-workbench (claude)` 与 `windows-data-workbench (codex)` 均通过，macOS、TUI、npm 与 prerelease 按参数跳过。资源 artifact `agentterm-resource-baseline-windows-latest`（id `18434559338`）评估为 `pass/calibrated`，20 checks、0 failed，退出后身份 12、PID 复用 0、残留 0。
  - 仅 macOS `Build packages` run `53226729237` 成功：`desktop (macos-15)` 与 `macos-resource-baseline` 均通过，Windows、TUI、npm 与 prerelease 按参数跳过。资源 artifact `agentterm-resource-baseline-macos-15`（id `18435839351`）评估为 `pass/calibrated`，20 checks、0 failed，真实 Agent 退出码 0、输出 2,795 B，退出后身份 5、PID 复用 0、残留 0。
- 两平台最终 artifact 均已扫描，未命中原始 PTY 输出、环境、路径或凭据。最终 PR head 的精确门禁以 [PR #268 当前 checks](https://github.com/SophiaData/AgentTerm/pull/268/checks) 为准；本节的代码验证证据固定绑定 `7b0299c8ce75a8818d3b6401a30a34566aa82180`。

## 待核实项

- GitHub-hosted runner 上的冷启动、RSS/CPU 与存储基线只代表该隔离环境，不代表 Apple Silicon 真机、Windows 真实用户桌面或长期运行。
- 真实 Apple Silicon 真机、Developer ID 签名、公证、正式安装/升级、真实在线模型账号和生产数据边界仍需单独验收。
