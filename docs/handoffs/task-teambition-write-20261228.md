# 受控 Teambition 操作

- 负责人为 Codex 主会话，分支 codex/task-teambition-write-20261228，基线 main（be010c3）。
- 需求登记使用数据仓库项目，状态回写使用明确任务 ID。执行前核对对象、动作和产物、弹出原生确认并记录待核实回执。状态写入经过同任务回查，成功回执由连接器标记。
- 主 Agent 自检核对 CLI 参数和持久回执。[Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52338838071) 模拟回执与拒绝重放通过。#193 已合入 main（5fa35c8）。真实 Teambition 操作按具体任务授权验收。
