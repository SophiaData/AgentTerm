# Windows 安装态数据任务

- 负责人为 Codex 主会话，基线 `27d9b21`，分支 `codex/task-windows-data-workbench-20261228`。改动限定在 Windows 安装态探针和台账。
- CI 的隔离网关仅接受 MaxCompute 常量查询和固定作业状态读取。原生任务卡提交一笔查询，保存运行中回执，从已核对的文件预览续查，再比对结果产物中的原作业号、查询时间、范围和 SQL 哈希。
- 主 Agent 自检实际差异。运行环境为 GitHub Windows 托管 runner。真实线上常量网关证据见[只读数据任务记录](task-readonly-data-20261228.md)。真实业务数据、建模任务卡、macOS 待分别验收。
