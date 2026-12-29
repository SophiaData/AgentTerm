# 真实 Codex 在线模型与账号证据边界

- 任务 42 初始记录由 DeepSeek Flash 在分支 `task-desktop-codex-real-approval-20261229` 创建，基线 `1374e426dc9e1022a0b233a4382cf7fe376e2310`。
- 本次由任务 43 分支 `feat/external-turn-20261230` 修正状态口径：PRD 只要求真实 CLI、本机已有配置可用与阶段用户验收；用户重新登录、完成手动步骤或明确签字均不是研发前提，也不作为继续开发后续任务的条件。
- 真实 CLI 基线：任务 41 的 PR #222 已合入 main，主线 [Project quality 52564820619](https://github.com/SophiaData/AgentTerm/actions/runs/52564820619) 的 `changes`、`frontend`、`rust-windows` 成功，macOS 按安排暂停；[Windows Build packages 52562447057](https://github.com/SophiaData/AgentTerm/actions/runs/52562447057) 的 `desktop (windows-latest)`、`windows-codex-reference`、`windows-data-workbench` 成功。这些证明隔离环境、真实 Codex 0.180.0 二进制与本地 `/v1/responses` 回环下的批准、Esc Abort 和继续输入，不代表真实在线模型或真实账号通过。
- 当前状态：真实在线模型/账号证据尚未验证，不记为通过；该缺口不构成研发阻塞，也不要求用户先登录或签字。

## 真实在线模型与账号证据边界

- 不得把本地回环 fixture 或隔离测试写成真实在线通过。
- 如后续取得真实在线模型/账号证据，按需记录候选 SHA、构建运行号、artifact/SHA-256、脱敏动作与结果；不得记录账号、令牌、Cookie、原始对话、屏幕或模型日志。
- 只有取得并绑定脱敏真实证据时，才可将“真实在线模型/账号已验证”单独记为通过；缺失该证据只限制对应表述，不阻塞后续任务开发。

## 完成与验收口径

- PRD 的“阶段用户验收”在阶段收口时按实际证据进行，不以预先手动登录或明确签字作为开工或继续开发前提。
- 回环证据、真实在线模型/账号证据和用户阶段验收分开记录，互不替代。
