# ACP 审批策略影子模式基础（任务 72）

- 状态：实现、测试与文档已完成，待创建独立 PR 并由 GitHub Actions 验证。本任务不自行合并。
- 负责人：执行代理负责当前工作树开发与文档，主会话负责规划、审核和合并决策。
- 分支与基线：`feat/task72-acp-policy-shadow-20261230`，基线 `origin/main` `1daa900cddaa3c9e363d36337d77c9ac3374ddbd`。
- 修改前备份：`backups/task72-acp-policy-shadow-20261230/`，不提交。
- 修改范围：`src-tauri/src/acp/`、`src-tauri/src/lib.rs`、`src-tauri/src/sessions/mod.rs`、`src/acp/`、`src/styles.css`，以及 README、PRD、架构、测试、更新日志、任务台账、12 月任务日志和本交接。
- 共享资源：不操作其他工作树、全局配置、真实账号、Cookie、Token、生产数据或 macOS，不读取或落盘真实凭据。
- 验证方式：本机不运行测试、构建、lint、格式、检查、安装或打包（包括 `git diff --check`）。完整验证只走 GitHub Actions，macOS 保持暂停。

## 已实现行为

1. 新增 `AcpPolicyStore` 本地追加日志存储，文件为 `agentterm-acp-policy-shadow.json`，默认关闭。存储固定 schema 1、乐观并发 revision、逐条 SHA-256 摘要、文件锁和有界重试，最多保留 64 条策略与 64 条审计，日志达到 1 MiB 时通过既有 `journal::replace_and_archive` 压缩归档。
2. 存储只接受 `read`、`allow_once` 和 `singleProjectFile` 范围。项目输入解析为 canonical 路径并去除 Windows verbatim 前缀后保存，等价路径别名归一到同一稳定值。目标相对路径逐段拒绝符号链接与 Windows 重解析点/junction，普通真实文件必须存在且位于项目目录内。过期 revision、损坏或篡改日志、未知字段、符号链接或非普通文件均失败关闭，原文件不被覆盖。
3. `session/request_permission` 被接受时生成 `AcpPermissionObservation`，只包含项目路径、CLI 会话、权限代次、请求 ID、`tool_call_id` 和结构化选项类型。标题、描述、选项文案、终端输出、工具调用展示字段和格式化 `rawInput` 均不参与范围推断。
4. 权限代次由独立的单调计数分配，覆盖当前请求、排队请求以及清空队列后的新请求，不会因队列提升或取消而复用。现有前台权限确认仍使用同一代次语义。
5. 策略评估要求唯一 `allow_once`、没有永久或不支持选项、具有可信 tool kind/target scope、匹配唯一策略，否则返回明确的失败关闭原因。当前 ACP 权限请求没有可信的结构化 tool kind 与目标范围，真实请求因此全部失败关闭。
6. `AcpPolicyStore::record_shadow` 只返回审计，不接收也不持有 `AcpWriter`。ACP reader 在写回人工响应之外调用只读观察钩子，存储写入失败只记录日志，不阻断人工审批。任何命中都只记录 `wouldAllowOnceShadowOnly`，`auto_response_sent` 恒为 `false`。
7. 桌面权限栏只读展示默认关闭、当前请求缺少可信结构化范围、策略数量、revision、对应影子审计与 `autoResponseSent=false`。Tauri 仅注册本机策略快照、开关、增加和移除命令，不加入 daemon、移动端或远程白名单，界面不提供策略开关或自动响应按钮。

## 安全与范围边界

- 当前变更保持影子模式，任何策略命中都不会发送自动批准或拒绝。现有 `Alt+Y`、`Alt+N` 和按钮仍只执行用户显式触发并由 Rust 再次校验的一次性动作。
- 不写 CLI 配置，不持久化用户已经作出的审批选择，不扩大移动或远程白名单，不修改 daemon 后台 PTY 能力。
- 策略存储失败按安全优先处理。每次操作都重新校验存储摘要与 revision，过期写入和损坏日志不会产生新记录。
- `rawInput` 目前只用于界面展示并已格式化为字符串，不作为策略评估或权限范围的信任来源。

## 回归范围

- `src-tauri/src/acp/policy.rs`：默认关闭、revision 冲突、等价项目路径归一、普通真实文件通过、符号链接/junction 拒绝、损坏与篡改、永久选项、缺失选项、歧义选项、缺少可信范围、多策略歧义、匹配仅影子、审计 `auto_response_sent=false`，以及指纹与日志持久化。
- `src-tauri/src/acp/tests.rs`：观察对象排除标题、描述、选项文案、工具展示字段与 `rawInput`，被接受请求不产生自动 outgoing 响应，队列清空后权限代次不复用。
- `src/acp/AcpSessionView.test.tsx`：权限栏只读展示默认关闭、失败关闭说明、策略数量、revision、对应审计与 `autoResponseSent=false`，并确认不调用 `acp_respond_permission` 或 `acp_respond_permission_action`。

## 设计与文档关联

- 模块与边界说明见[架构](../architecture.md)的“ACP 审批策略影子模式基础”。
- 其他 ADR 暂无新增。产品范围见 [PRD](../PRD.md)，用户可见摘要见 [README](../../README.md) 与[更新日志](../../CHANGELOG.md)，测试记录见[测试记录](../testing.md)。

## 验证与主审

- 待提交独立 PR 后由 GitHub Actions 执行完整 `Project quality`。同一最终精确 head 还需额外执行仅 Windows 的 `Build packages`，参数为 `platform=windows`、`include_tui=false`、`publish_prerelease=false`、`publish_npm=false`。
- 主审需重点核对策略完全失败关闭、权限代次的队列语义、观察字段不读取展示文本或 `rawInput`、`record_shadow` 无写回能力、桌面无自动响应入口，以及移动端、远程端和 daemon 白名单未扩大。
- 当前未在本地运行任何测试、构建、lint、格式、检查、安装或打包，也未合并、发布或操作生产环境。
