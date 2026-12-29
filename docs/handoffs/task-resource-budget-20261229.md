# 受管 CLI 诊断日志上限（2026-12-29）

- 基线为 origin/main 4be3959，分支为 feat/resource-budget-20261229，由 Codex 主会话负责。
- 改动范围为 crates/agenttermd/src/process.rs、workflow worker/driver、测试记录、更新日志和任务台账。Coder/Reviewer stderr 由 daemon 后台排空，磁盘只保留 DIAGNOSTIC_LIMIT 尾部和截断标记。
- 未在本机运行测试、构建或完整质量检查。GitHub Actions 是本轮唯一验证来源。
- 真实业务数据、真实账号、移动设备、macOS 真机和签名公证不在本切片证据范围内。
