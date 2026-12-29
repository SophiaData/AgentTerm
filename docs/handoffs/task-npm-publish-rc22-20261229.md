# Windows npm 发布（2026-12-29）

- 基线为 d6d3b2b，分支 feat/npm-publish-rc22。由 Codex 主会话负责。
- 增加 npm 清单仓库地址、GitHub Actions 手动发布、README 安装说明和开发手册。Windows 探针根据实际客户区反馈调整尺寸请求，并立即传播失败退出码。
- 主会话自审范围为本次差异，不在本机运行测试、打包或构建。
- npm 注册表当前为 rc.21，待发布 rc.22。维护者需要配置可信发布，仓库 SophiaData/AgentTerm，工作流 packages.yml。
- #210 Windows 安装态验收曾失败，见 [运行记录](https://github.com/SophiaData/AgentTerm/actions/runs/52432054026)。
- PR #211 的 [Windows 验收](https://github.com/SophiaData/AgentTerm/actions/runs/52435469411) 两次缺少 session-b 回执。探针先关闭前一轮文件引用提示并等待其消失，再等当前引用完成，沿用首会话的两秒输入等待。最小窗口改为独立步骤，双会话失败仍会阻止发布。
- run `52439618279` 和 `52441609310` 的双会话检查均通过。独立最小窗口步骤即使配置 Claude CLI 后仍遇到空的 UI Automation 树。改为使用原生文件引用验收的桌面实例，等待启动器就绪后缩放，核对客户区及入口，再恢复尺寸并继续会话验收。
- 主线发布 run `52445134980` 已通过 Windows 桌面、npm 包移动 HTTPS、data workbench 和质量门。发布步骤在全局安装 npm@11.16.0 时因 runner 缺少 `promise-retry` 失败，修复为 Node.js 24.24.0 内置 npm 11.21.3 后重跑。
- 主线发布 run `52448200863` 已通过 Windows 桌面、npm 包移动 HTTPS、data workbench 和质量门。npm 11.21.3 将未加 `./` 的 tarball 路径当作 git 规格，发布前失败。修复为显式相对路径后重跑。
