# 只读数据任务与建模草稿

- 负责人为 Codex 主会话，分支 codex/task-readonly-data-20261228，基线 main（970c61a）。当前任务限定产品只读取证和本地草稿。
- 任务卡调用本机 8001 网关的查询提交、作业状态和词根校验入口。MaxCompute 取证保存作业号、时间、范围、哈希及数量。Hologres 建模草稿可用，查询入口需后端只读会话保证。
- 草稿从显式字段映射生成设计、字段 CSV、调度、DDL、DML 和完整 DDL 的逐列词根回执。使用版本化文件名并拒绝覆盖已有不同内容。草稿由用户按生产授权流程处理。
- 主 Agent 自检核对网关分块响应与字典校验契约。[Windows Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52317335560) 的相关回归通过。#184 已合入 main（61f6f91）。真实网关、词根和 macOS 待验。
