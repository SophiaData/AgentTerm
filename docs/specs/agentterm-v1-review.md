# SPEC-AT-001 文档核对与主代理自审

日期：2026-12-02。对象为本次规格文档和直接入口变更，代码基线 `a36e36f`。不包括其他工作树的未提交代码，不执行模型或生产任务。

> 本文件保留规格阶段的文档检查证据，不能代表后续源码差异。2026-12-03 开始实施，当前代码范围与实测结果见 [M1 存储切片](agentterm-m1-storage.md) 和 [测试记录](../testing.md)。

## 1. 交付清单

- [核心研究](../research/multica-orca-core.md)：固定 Multica、Orca 和 AgentTerm 基线，区分本轮直接证据与历史研究。
- [产品规格](agentterm-v1.md)：目标、首版范围、并发规则、CLI、轻量目标与迁移。
- [运行契约](agentterm-v1-runtime.md)：身份、状态、派发、集成、适配能力、版本验收与故障。
- [验收计划](agentterm-v1-acceptance.md)：AT-01–AT-15 对应 A01–A27，M0–M5 顺序。
- [任务文档与脚本验收](agentterm-v1-script-acceptance.md)：必需文档、执行日志、冻结脚本契约、真实运行回执与确定性判定。
- PRD、architecture、tasks、testing、两份旧 Multica 入口、CHANGELOG 和任务日志：只更新方向、入口和证据状态，不改旧验收结果。

## 2. 声明—证据索引

| 声明                              | 出处                                                                                                    | 证据原文或实际观察                                                                             |
| --------------------------------- | ------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------- |
| 一个主任务内可并行是已确认方向    | 本轮用户选项回复；[规格 §1](agentterm-v1.md#1-产品定位与决策来源)                                       | “一个主任务，内部可并行（推荐）”；具体默认执行位仍为设计提案                                   |
| 现有受管 Agent 返回结构化文本改动 | `src-tauri/src/delivery/agents.rs` BuildReport；`engine.rs` agent_result；`workspace.rs` validate_edits | `pub edits: Vec<FileEdit>`，宿主校验允许路径后保存 patch，再处理写入                           |
| 当前交付模型不是通用并行依赖图    | `delivery/model.rs` Item/Workflow；`engine.rs` advance                                                  | Item 为 role/instruction/paths/acceptance，advance 核对最后未决尝试和当前 item；新图列为待实现 |
| Multica 按执行器统一接口          | 固定参考 `server/pkg/agent/agent.go:19`                                                                 | `Execute(ctx context.Context, prompt string, opts ExecOptions) (*Session, error)`              |
| Multica 终态持久化不是无条件成功  | 固定参考 `daemon.go:6818`                                                                               | 保存失败时仍尝试在线回调；研究明确未照搬为我们的启动策略                                       |
| Orca 启动回执超时按原身份核实     | 固定参考 `worker-start-timeout.ts:12`                                                                   | `orchestration.requestShow` 使用原 requestId；pending 分支标 `workerDeathInferred: false`      |
| Orca 完成报告不等于测试通过       | 固定参考 `orchestration.mdx:72`                                                                         | “Finished work is succeeded even when results are bad”                                         |
| Chat/CLI 延续不总是同一进程       | 固定参考 `native-chat.mdx:26`                                                                           | “Both actions open a new tab with a copy of the conversation”                                  |
| 本轮只交付文档                    | Git 差异范围与本地文档校验                                                                              | 没有 src、src-tauri 或配置改动；并行能力和 A 项均未验                                          |

固定参考的精确 URL 和范围见 [研究](../research/multica-orca-core.md)。自检脚本和摘要保存在 `backups/spec-research/`，不将本机备份路径作为正式文档唯一证据。

## 3. 文档脚本检查结果

本节的通过仅指实际脚本断言覆盖的文档机械项，不以模型回读意见签发验收。主代理回读用于起草和修订，不构成产品或文档语义正确性的验收证据；文档语义、可实现性与运行效果均不由下列结构检查证明。

实际检查结果：

- 六份新文档、八份入口/记录文档，Git 已跟踪差异只落在预定八份文档；新增产物均为 Markdown。
- 15 项需求均映射到 27 项验收场景，编号完整且没有重复。
- 本地链接和固定参考路径/源码行号均有脚本核对；数量以 `backups/spec-research/document-check.json` 实际回执为准。来源按本轮固定原文检查，不声称逐条重新请求线上链接。
- 14 份交付文档通过 Prettier、UTF-8/BOM/行尾和 `git diff --check`。
- 新脚本验收条款字面存在、旧模型门槛措辞缺失、JSON 示例可解析的检查通过；这些检查不证明运行器已实现。
- 新增正文与 diff 的有限凭据模式检查未命中；该检查不是完整安全审计。

首次自检脚本未兼容格式化后的表格对齐空格，导致验收编号未被提取；修正解析规则后重新核对通过。该失败属于文档检查脚本，不是产品测试或产品缺陷。

本轮按 [项目工作协议](../workflow.md#主-agent-单任务推进) 由主代理串行自审，并遵循用户明确要求：没有调用 cc，也没有取得 cc 审核回执。文档核对和脚本检查均由主代理执行，不称为独立审查。

## 4. 未验证与后续承接

- 没有运行 Multica/Orca 实机或测试，也没有审完整服务端和全部执行器；引用范围以研究文档为准。
- 新并行调度、适配器完整能力、资源预算、数据迁移、脚本运行器和 A01–A27 均待实现验收；文档检查不能替代这些结果。
- 默认执行位、structured_patch 首版执行模式、轻量数值预算需要 M0 评审；用户已确认的任务内并行原则不再重复询问。
- 原工作树未提交代码不在本次改动中，后续合入应重核基线差异。文档工作树本地待提交，不自动推送、合并或安装。
- 先前串行收尾日期粗估不适用于此次并行范围；M1 后更新估算。
