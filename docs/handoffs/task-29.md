# v2.5 第四批核心 Part3 交接

## 基线与 PR

- Base main: `40300b247a316351008c8d76a0ece5beda63decd`（PR #158 合并）
- Branch: `feat/v2.5-batch4-acp-composer`
- Draft PR: #159（`refactor(v2.5): split AcpComposer into hooks and views`）
- 源码/测试 head: `afb2318732349bf35475af2081fad9e73ddb6e63`；该 head 的线上 CI run `50761898915` 四项 SUCCESS（changes / frontend / rust-windows / quality (macos-latest)）。frontend 日志：`src/acp/AcpComposer.test.tsx (21 tests)`、`src/taskWorkbench.memo.test.tsx (5 tests)`、Test Files 49 passed、Tests 462 passed。
- 拆分/初版测试 head `61104de161408d9e07bb30435ff939b6412ac227`（run `50758732459` 四项 SUCCESS）之后，按 Gemini Neon 首轮独立复审（改后合并：0 高危 / 1 中危 / 5 低危）在 afb2318 补实交互测试断言；仅改测试，不改生产代码。
- 此 handoff 文档单独提交；最终 head 与对应 CI run 以 PR #159 body 为准。
- 过程：agentterm-dev 因 QUOTA(HTTP 429)、agentterm-dev-ds 因 NO_ADAPTER 未产出任何改动；由 lead 接手实现、提交并仅通过线上 CI 验证。

## PR #158 四项低危小债收口（commit 2ddaaa6，最终断言在 61104de）

1. `src-tauri/src/task_commands/state.rs`：`TaskLedgerState::document_store` 从 `pub(crate)` 收紧为 `pub(super)`（全仓引用只在 task_commands/queue.rs、state.rs、tests.rs 内）。
2. `src/taskWorkbench.memo.test.tsx`：真实导出 TaskCard/QueueList 的 memo 检查补充 `compare` 必须为 null（确认默认浅比较）。
3. 同文件取消与刷新用例首帧点击前补 `await waitFor(...)` 等待目标按钮，消除异步渲染时序抖动。
4. 刷新用例断言 `invoke` 第 1/2 次均以 `workbench_snapshot` 调用；TaskWorkbench 的 helper 显式传第二个 `undefined` 参数，所以断言为 `toHaveBeenNthCalledWith(1, "workbench_snapshot", undefined)` 与 `(2, …)`。

## AcpComposer.tsx 等价拆分 + 交互测试（commit 2347236）

原 `src/acp/AcpComposer.tsx` 797 行；拆分后 AcpComposer.tsx 186 + composer/model.ts 120 + composer/usePendingImages.ts 115 + composer/useAcpComposer.ts 461 + composer/ComposerViews.tsx 100 = 982 行（增加的为模块导入/类型迁移/空白与边界）。

| 模块                                   | 行数 | 职责                                                                                                                                                                                                                                                    |
| -------------------------------------- | ---: | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `src/acp/AcpComposer.tsx`              |  186 | 稳定默认导出 `memo(function AcpComposer)`，调用 hook，保留原 JSX/DOM/ARIA/className/文本                                                                                                                                                                |
| `src/acp/composer/model.ts`            |  120 | 类型 `PendingImage`/`AtMentionMatch`/`SlashItem`/`AcpComposerProps`；常量 `ALLOWED_IMAGE_MIMES`/`MAX_PENDING_IMAGES`/`MAX_IMAGE_BYTES`/`AT_SEARCH_DEBOUNCE_MS`；纯函数 `detectAtMention`/`readImageDataUrl`/`buildSlashItems`；`BUILTIN_SLASH_COMMANDS` |
| `src/acp/composer/usePendingImages.ts` |  115 | pendingImages 状态、pendingImagesRef、imageReadersRef、updateImages、abortImageReads、removeImage、addImageFiles、readingImages                                                                                                                         |
| `src/acp/composer/useAcpComposer.ts`   |  461 | draft/caret/sending/dragOver/fileMatches/popupIndex 状态与 inputRef 等 refs；session 重置、focus、textarea 高度、斜杠/@ 检测与防抖搜索、canSend、applySlashItem/applyAtFile、submitPrompt、handlePaste/Drop/KeyDown、草稿历史                           |
| `src/acp/composer/ComposerViews.tsx`   |  100 | SlashPopup（role=listbox/option, aria-selected, onMouseDown preventDefault）、AtPopup、AttachmentStrip（读取中/预览/移除）。                                                                                                                            |

- 导出兼容：`AcpComposer.tsx` 仍 default export memo 组件，Props 类型来自 `composer/model.ts` 的 `AcpComposerProps`（原内联 Props 原样搬移）。
- 原组件中的全部 useRef（input/fileInput/历史/草稿 revision/session epoch/sending/composing/pendingImages/imageReaders）均由 hook 持有，未引入外部状态或循环依赖。
- 原 JSX 的全部 aria-label/class/中文提示字符串经静态比对 42/42 仍存在，原有 13 个内部函数全部保留（2 个纯函数改 export 放 model）。

## 测试与验证边界

- `src/acp/AcpComposer.test.tsx` 基线（main 40300b24）wc -l 353 行 → 拆分初版 436 → 复审修复后 456 行；新增 3 条：
  - `navigates slash suggestions with arrow keys and runs the highlighted command`：ArrowUp 环绕到第 4 项、ArrowDown 回到第 1 项、再下到第 2 项（断言高亮文本含 `/stop`）回车执行：modelBusy:true 下 onCancelTurn 恰调用一次，onFocusConfig/onActionError/onSendPrompt 未调用，输入清空且弹窗关闭；
  - `moves through project-file matches with arrow keys and inserts the highlighted path`：断言 invoke 以 `{ sessionId: "one", query: "" }` 调用 `acp_search_project_files`；ArrowDown×2 / ArrowUp 后回车插入选中 `@b.ts ` 路径并关闭弹窗，不误发送；
  - `blocks a duplicate submit while a send is pending and re-enables after it settles`：首次点击后同一 tick 再触发一次 form submit 不重复调用；pending 时按钮显示“发送中…”且 disabled，点击与 Enter 均不重复调用；resolve(true) 后草稿清空、按钮文案恢复“发送”（此时无草稿仍不可发），输入“第二条”后按钮重新可用，点击触发第 2 次 onSendPrompt("第二条", [])。
- 既有 IME composition / keyCode 229 / Shift+Enter / @ 路径 / 重试等用例保留。线上 frontend 日志：✓ `src/acp/AcpComposer.test.tsx (21 tests)`、✓ `src/taskWorkbench.memo.test.tsx (5 tests)`、Test Files 49 passed、Tests 462 passed。
- 初次 run `50758168727`（head 2347236）：frontend 仅因新增 snapshot 断言漏了显式 undefined 参数失败（已在 61104de 修正）；rust-windows 的 project_files 既有测试因临时目录名碰撞（`create_dir ... AlreadyExists`，与本次改动无关）偶发失败，61104de 重跑通过；最终 run `50758732459` 四项全 SUCCESS。
- 本地仅源码阅读/编辑、rustfmt/prettier 源码格式化、git/gh 与只读文本对比；未本地安装依赖、运行构建、类型检查、测试或 clippy；未做真实桌面手测。未生成 target/node_modules/dist 等缓存。
- 静态等价对照→线上 CI 编译/测试（run 50761898915 全绿）→Gemini Neon 三路独立复审（首轮结论改后合并：0 高危 / 1 中危 / 5 低危；中危为斜杠测试假绿，已由 afb2318 补实；低危已补 @ 入参断言、发送恢复可发与行数更正，余下两项为既有依赖写法/类型风格未改）→二轮复核待安排。

## 未完成项（留待后续）

- `src/App.tsx`（1856 行）。
- `crates/agenttermd/src/workflow_runtime/`（8 文件 4422 行，含 tests.rs 2475 行）。
- `src-tauri/src/project_files.rs` 既有测试临时目录名 pid+nanos 偶发碰撞（CI 曾出现 AlreadyExists），留待下一 PR 单独修。
- Rust `let _ =` 审计、React Profiler 真实桌面性能基准。
- 本批不宣称 v2.5 或整个项目已完成。
