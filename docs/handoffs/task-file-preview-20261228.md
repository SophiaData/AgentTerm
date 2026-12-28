# 文件与产物预览

- 负责人为 Codex 主会话，分支 codex/task-file-preview-20261228，基线 main（0610efa）。
- 范围为文件树与任务产物的只读 Markdown、图片及 PDF 预览。限制路径及体积，校验图片类型和已登记版本。PDF 按页渲染，关闭时清理 worker。
- 项目文件可引用到当前活动会话输入。主 Agent 自检核对了会话与项目绑定、预览渲染和清理。[Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52319974141) 的 Windows Rust、引用回归、打包 PDF 分页和清理通过。#186 已合入 main（06c1a3a）。macOS 与原生安装待验。
