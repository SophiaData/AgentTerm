# 只读数据任务与建模草稿

- 负责人为 Codex 主会话，分支 codex/task-readonly-data-20261228，基线 main（970c61a）。当前任务限定产品只读取证和本地草稿。
- 任务卡调用本机 8001 网关的查询提交、作业状态和词根校验入口。MaxCompute 取证保存作业号、时间、范围、哈希及数量。Hologres 建模草稿可用，查询入口需后端只读会话保证。
- 草稿从显式字段映射生成设计、字段 CSV、调度、DDL、DML 和完整 DDL 的逐列词根回执。使用版本化文件名并拒绝覆盖已有不同内容。草稿由用户按生产授权流程处理。
- 主 Agent 自检核对网关分块响应与字典校验契约。[Windows Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52317335560) 的相关回归通过。#184 已合入 main（61f6f91）。

## 真实网关回执

- 负责人为 Codex 主会话，基线 `640e6e3`，分支 `codex/task-data-gateway-evidence-20261228`。改动范围为查询摘要的终态校验及回归，沿用既有网关与任务产物入口。
- 2026-12-28 19:44–19:45 UTC，通过本机 `127.0.0.1:8001/mcp` 提交 MaxCompute `SELECT 1`。范围为常量表达式，无表和分区。按同一作业号从 `RUNNING` 读到 `SUCCESS`，共 1 行、5 字符。
- SQL SHA-256 为 `e004ebd5b5532a4b85984a62f8ad48a81aa3460c1ca07701f386135d72cdecf5`。结果 SHA-256 为 `03d5c78064dda861841d5d1aa73ecd49d9ef22c4a7081cce6e5e2cfba469096a`。本次为网关协议探针，公开记录使用作业号 SHA-256 `9b9d519844cc125c97148c3d9a035b06b13bd7575f829590e8bbe028b772673d`。
- 19:45 UTC，Hologres 草稿的 `order_id`、`order_create_time`、`order_amt` 全部通过词根检查。DDL SHA-256 为 `5edb9cad975002a11bacd46bb851901d04fa100fb3d8fdcd4712b8f38c810010`。MaxCompute 草稿同三列及静态分区列 `dt` 全部通过。DDL SHA-256 为 `caf4f31f047907d5be1962a9e51dae3275933e2c84737db44dc3d51a4b4d496a`。
- Rust 回归覆盖完整空结果、运行中占位计数及不完整终态。主 Agent 对实际差异自检，回归结果见该分支 PR 的 GitHub Actions。任务卡原生交互、业务表端到端和 macOS 仍待验。
