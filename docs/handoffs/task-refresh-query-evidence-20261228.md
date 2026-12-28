# 只读查询结果续查

- 负责人为 Codex 主会话，基线 `04c1cae`，分支 `codex/task-refresh-query-evidence-20261228`。改动限定在本机只读网关、任务证据预览与 IPC。
- 任务预览检验已登记 JSON 的内容哈希、引擎、状态与作业号。刷新只调用 `get_query_result`，保持 SQL 哈希、首次查询时间和查询范围。再次核对任务代次后登记新证据，旧版留存。
- 主 Agent 自检实际差异。Windows Rust 与前端回归由 GitHub Actions 验证。业务表任务卡原生验收待补。
