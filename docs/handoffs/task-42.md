# ACP 后台虚拟滚动与恢复

任务分支 `fix/p3-acp-render-visibility`，基线 `b27fa89`。实施由 DeepSeek 承担，主代理复核差异与线上质量门，Gemini 独立复核。

## 范围

- ACP 长会话的聊天面板隐藏后，布局测量可能归零。虚拟窗口应保持有界，且应在重新可见后使用实际视口。
- ACP 快照与退出事件的原生订阅仍由对话持有。命令输入草稿、协议日志和已展开的条目应能跨视图切换保持。

## 验收

- 回归测试覆盖可见到隐藏、初始隐藏、隐藏时流式更新和恢复。使用同一提交上的 GitHub Actions 验证。
- 基线是 [PR #173](https://github.com/SophiaData/AgentTerm/pull/173) 合并提交，对应 [主线检查](https://github.com/SophiaData/AgentTerm/actions/runs/51226146568)。
- 原生窗口、真实 WebView 滚动和性能采样需要 [桌面验收](task-39.md#人工真实桌面-react-profiler-采样与桌面验收清单未执行)。
