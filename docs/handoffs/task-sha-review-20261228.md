# SHA 绑定、独立复核与人工交付

- 负责人为 Codex 主会话，分支 codex/task-sha-review-20261228，基线 main（507576a）。仅占用当前工作树，串行集成。
- 变更及回归范围为 SQLite 检查点、daemon Git 复核和看板放行。拒绝过期 SHA、脏树、缺少独立评审证据的交付，重启保留占用，人工放行后释放租约。旧数据兼容性随本任务验证。
- 主 Agent 串行自检发现人工确认缺少界面版本绑定、重启丢失人工租约。已补齐看板到 RPC 的运行 ID 和 SHA 校验、恢复时的租约轮换以及旧请求和过期租约回归。对应 [PR #180](https://github.com/SophiaData/AgentTerm/pull/180)。

## 已合入

GitHub run 52275728271 的前端、Windows 通过，macOS 两次因 runner 容量取消，第三次实际执行时重启进程回归失败。已修正 worker 在关停时读取子进程退出状态的竞态，并补充失败诊断。修复后 run 52282380001 的前端和 Windows 通过。macOS 26 连续两次无人接单，改用同架构的 macOS 15 GitHub 执行机，沿用全部验收步骤。

[最终提交 e888fc0 四项通过](https://github.com/SophiaData/AgentTerm/actions/runs/52287632634)，#180 已合入 main（87176b6）。[完整候选](complete-agentterm-20261225.md) 继续核对集成后的双平台回归。
