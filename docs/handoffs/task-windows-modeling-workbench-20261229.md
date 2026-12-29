# Windows 安装态建模草稿

- 负责人为 Codex 主会话，基线 `06f89db`，分支 `codex/task-windows-modeling-workbench-20261229`。改动范围为现有数据任务验收探针和台账。
- 使用合成字段映射生成 Hologres 设计、字段 CSV、调度、DDL、DML 和逐列词根回执。CI 隔离网关核对收到的完整 DDL。探针比对 DDL 哈希、DML 投影、设计引用与字段列表。
- GitHub Windows runner 执行整个安装态流程。线上词根字典探针另见[只读数据任务记录](task-readonly-data-20261228.md)。本任务不在生产执行 SQL。
