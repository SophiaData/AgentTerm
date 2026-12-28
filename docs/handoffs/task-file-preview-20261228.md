# 文件与产物预览

- 负责人为 Codex 主会话，分支 codex/task-file-preview-20261228，基线 main（0610efa）。
- 范围为文件树与任务产物的只读 Markdown、图片及 PDF 预览。限制路径及体积，校验图片类型和已登记版本。PDF 按页渲染，关闭时清理 worker。
- 项目文件可引用到当前活动会话输入。主 Agent 自检核对了会话与项目绑定、预览渲染和清理。待 GitHub Actions 的打包前端、Windows Rust 和引用回归。macOS 与原生打包探针待平台验收。
