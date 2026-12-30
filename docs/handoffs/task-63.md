# 移动审批真实页面入口失效处理与防重放（任务 63）

- 状态：实现、审核修订与文档完成，待 GitHub Actions 验证；本任务不自行合并。
- 负责人：DeepSeek Flash 为执行者；主会话负责规划、开发审核与合并决策。
- 分支与基线：`feat/task63-mobile-pairing-20261230`，基线 `0f729d8`，独立工作树 `E:/AgentTerm-task63-mobile-pairing-20261230-codex`。
- 修改范围：`src/mobile/MobileApprovalView.tsx`、`daemonTransport.ts`、`MobileApp.tsx`、对应测试，`crates/agenttermd/src/rpc/tests.rs` 的后端移动回执测试，以及 README、CHANGELOG、架构、测试、任务台账、任务日志和本交接。
- 修改前备份：`backups/task63-mobile-pairing-20261230/`，不提交。
- 共享资源：不操作其他工作树、全局配置、真实账号、Cookie、Token、生产系统或 macOS；不增加远程管理能力。
- 验证方式：本机不运行测试、构建、lint、格式、检查、安装或打包；完整验证只走 GitHub Actions，macOS 保持暂停。

## 已实现行为

1. 浏览器移动页只从配对链接片段读取 HTTPS origin 与凭据，验证地址形式后保存在传输闭包；令牌、链接与原始异常不渲染到界面或写入日志。Tauri 继续直接调用 `daemon_rpc`。
2. 严格校验 JSON-RPC 信封、`mobile/status`、`acp/permissionList` 与 `acp/permissionRespond` 结果；同一信封同时包含 `result` 与 `error` 时视为 `invalid-response`，审批路径保持结果待核实而非明确拒绝。允许和拒绝都提交原始非零 `expectedRevision`，`Approval` 回执必须匹配 `requestId`、`sessionId`、`optionId` 与非零安全整数 `revision`，否则失败关闭；revision 由后端生成，只要求正整数，不与请求 `expectedRevision` 强比相等。
3. HTTP 401、`PAIRING_REQUIRED` 或 `paired=false` 明确显示配对不可用，并提示在桌面重新生成链接，不断言唯一原因。所有错误清空旧审批选项、停止自动请求，只保留手动核对或新链接。
4. 发送后失联、HTTP 响应畸形、回执字段不匹配或回执后列表刷新失败均显示结果待核实，不自动重发；用户手动重试只刷新状态和列表。允许/拒绝按钮在操作期间禁用，并以同步操作锁保证重复点击只提交一次。
5. 只有回执核实且状态/列表刷新成功才提示“审批已提交，待处理列表已刷新”，不声称业务动作完成。

## 回归范围

- `MobileApprovalView.test.tsx`：允许提交与列表刷新、连接未知停止自动刷新、错误隐藏旧选项、手动核对恢复、未决响应不自动重发、原始错误不出现在界面。
- `MobileApp.test.tsx`：地址片段 origin、`/rpc` 路由与认证头、允许/拒绝原始 revision、重复点击仅一次、HTTP 401、`paired=false`、未决、畸形回执、同时包含 `result` 与 `error` 的信封、自动轮询停止、手动重试只刷新以及 Tauri `daemon_rpc` 路径。
- `agenttermd` 后端回执测试：真实移动 RPC 返回 `Approval` 时，请求/会话/选项字段与请求一致，revision 为后端独立生成的正整数且不等于请求 `expectedRevision`。全部测试使用合成地址、Token、审批和回执，不访问真实凭据或设备。
