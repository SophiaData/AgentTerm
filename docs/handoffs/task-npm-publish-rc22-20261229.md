# Windows npm 发布（2026-12-29）

- 基线为 d6d3b2b，分支 feat/npm-publish-rc22。由 Codex 主会话负责。
- 增加 npm 清单仓库地址、GitHub Actions 手动发布、README 安装说明和开发手册。Windows 探针根据实际客户区反馈调整尺寸请求，并立即传播失败退出码。
- 主会话自审范围为本次差异，不在本机运行测试、打包或构建。
- npm 注册表当前为 rc.21，待发布 rc.22。维护者需要配置可信发布，仓库 SophiaData/AgentTerm，工作流 packages.yml。
- #210 Windows 安装态验收曾失败，见 [运行记录](https://github.com/SophiaData/AgentTerm/actions/runs/52432054026)。
