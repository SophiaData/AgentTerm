# PR-2 壳子大减法 + 视觉清仓 + 交互精致化（任务 41）

负责人 `lead`（未启用子代理）。分支 `feat/p1-chrome-diet-and-visual-polish`，基线 `main` `038a1e0`（PR #172 合并）。Draft PR [#173](https://github.com/SophiaData/AgentTerm/pull/173)。本轮只推进 PR-2。

## 本批改动

- 会话顶栏：`.threads-toolbar`、`.session-header`、`.session-context`、`.session-view-switcher` 合并为 `SessionPanel` 内一条 36px `.at-session-bar`；路径只在标题 tooltip；视图（对话）、调试、分屏、文件、差异、结束会话收进右侧图标组。`threads-toolbar` 与 App 内对应 JSX 删除，动作经 `SessionWorkspace` 透传。纵向 chrome 预算：顶栏 40 + 标签条 30 + 会话条 36 = 106px（`.workspace-tabs` 由 39/44px 收到 30px）。
- macOS：`src-tauri/tauri.conf.json` 窗口启用 `titleBarStyle: "Overlay"`；`main.tsx` 按平台写 `html[data-platform="macos"]`；CSS 给 rail 顶部让出 30px，`.at-topbar` 加 `-webkit-app-region: drag` 与 `data-tauri-drag-region`。
- 布局：`App.tsx` 的 `matchMedia` 与 `styles.css` 窄屏断点统一为 960px；窄屏侧栏遮罩仍由既有 backdrop 提供，键盘 Esc 优先关闭侧栏；新增 `ResizeHandle`（pointer capture 拖动、方向键 8px / Shift 32px 微调、双击复位）挂在左侧上下文侧栏与右侧抽屉，宽度经 `--at-sidebar-width` / `--at-side-width` 写入 `.at-shell` 网格；去重底栏「主题」「远程」按钮（保留在 rail）。
- 文案：`APP_SPACES` 标签改「收件箱 / 会话 / 看板 / 流转 / 自动化」；Board、Auto、Inbox 的 h1 同步；`Context`→「上下文」、`Review`→「审阅」、`Runtime`→「运行态」、`Ask Orchestrator`→「编排助手」、`Command Palette`→「命令面板」、`AGENT WORKSPACE`→「Agent 工作区」。
- ACP 视图：`PTY` 按钮改为「协议日志」，收进「调试」开关；对话与协议日志双视图都挂载、用 `hidden` 切换，切走不再卸载；欢迎页重复的工作目录行删除（路径在顶栏 chip 的 tooltip）。`AcpRawSessionView` 的回调改 ref 读取、effect 只依赖 `session.id`；快照 120ms 节流合并，`exited` / `error` 立即 flush。
- 渲染热点：新增 `src/shared/liveIndicators.tsx` 的 `ElapsedTimer` / `RateLimitCountdown` 叶组件自持 1Hz 定时器；`AcpSessionView` 删掉 `elapsedSec` 定时 state，`AppShell` 删掉 `clock`；`sessionActivities` 与 `shellCommands` 用 `useMemo` 保持引用稳定（handler 经 ref 取最新）。
- ACP feed：条目多于 80 且测到视口高度时按 `scrollTop/clientHeight` 切片渲染，前后用 `.acp-feed-spacer` 撑高；`onScroll` 更新视口；短会话或高度为 0 时全量渲染。`AcpRichText` 对常见语言的围栏代码做轻量 token 着色（`.acp-tok-keyword/string/comment/number`），不引入依赖。
- 交互：Command Palette 支持 ↑/↓、Home、End 移动高亮，Enter 执行高亮项，`aria-selected` + `.is-active` + `aria-activedescendant`；主题/设置弹层在外部 `pointerdown` 关闭；取消裸单键 `c`/`d`，改 `Cmd/Ctrl+B` 与 `Cmd/Ctrl+Shift+D`；标签页不再因 Backspace 直接关闭，改 `Cmd/Ctrl+W`；`WorkspaceStartView` 去掉 `>_` 与底部免责声明，点 CLI 选项即启动（不再先选再点主按钮），busy 用状态行提示。
- 样式：新增/覆盖的 chrome 规则使用 `--at-*` token；全站 `font-size: 10px` 提升到 11px；新增 `.at-resize-handle`、`.at-session-bar`、`.at-session-actions`、`.session-view-pane` 等规则。
- 文档：`docs/tasks.md` 更新基线与唯一下一项，本文。

## 复审修复（第二轮）

- macOS 标题栏：`.at-topbar` 内的 `button` / `a` / `input` 与 `.at-topbar-actions` 补 `-webkit-app-region: no-drag`；`.at-context-shell` 加 `padding-top: 30px`，`.at-topbar` 加 `padding-left: 30px`，在侧栏展开、收起及窄屏下都避开约 72×28px 的红绿灯覆盖区（rail 仍 `padding-top: 30px`）。
- ACP 虚拟滚动：新增 `src/acp/feedWindow.ts` 的 `computeFeedWindow`；行高改由 per-entry 的 `Map<string, number>` 记录，`ResizeObserver` 监听每个已渲染行、`getBoundingClientRect` 首测，未测量行用 56px 估算，不再用 `scrollHeight / 条目数` 反推均高；spacer 高度由前缀和（含 14px flex gap）算出。`onScroll` 的 viewport 更新合并到一次 `requestAnimationFrame` 并在卸载时取消。`useLayoutEffect` 在首帧读 `clientHeight` / `scrollTop` 并订阅容器与行，>80 条首次加载即窗口化；`scrollToBottom` 同步 viewport 状态。
- ACP 对话负责监听原生快照及退出事件，并向协议日志共享最新快照。日志可见时每 120ms 合并绘制，退出和错误快照立即刷新。隐藏时保留草稿，停止订阅共享快照和序列化，重新显示时在首帧绘制前取最新快照。
- 高亮：`AcpRichText` 按语言选择注释语法（`#`：py/sh/yaml/toml；`//`：ts/js/rust；`/* */`：css；`<!-- -->`：html/xml；json 无注释），修复 CSS `#fff`、JS `#field`、Rust `#[derive]` 被误染注释。
- 布局与禁用态：`layout.ts` 导出 `DEFAULT_SIDEBAR_WIDTH = 236`、`DEFAULT_SIDE_WIDTH = 420`（及 min/max），`App.tsx` 初始 state、`AppShell.tsx` 默认值与 `ResizeHandle` 双击复位统一引用；`≤1359px` 的固定右抽屉宽度用 `min(var(--at-side-width, 420px), calc(100vw - var(--at-rail-width)))`；Runtime Inspector 抽屉也挂同一 `ResizeHandle`，从文件/差异入口打开时关闭 inspector，`canSplit` 恢复 `currentSession` 判定。`SessionPanel` / `SessionWorkspace` 新增 `filesDisabled` / `worktreeDisabled`，`App.tsx` 以 `!fileProject` 传入，恢复文件/差异按钮禁用态。
- 样式清理：残余 17 处 `font-size: 8px/9px` 全部提到 11px；删除 `.threads-toolbar`、`.session-context`（含 `.workspace-terminal-stage` 覆盖）与 `.session-view-switcher`；删除重复的 `.workspace-tabs` 块并把 30px 高度、`3px 12px` padding、11px 字号、24px close 合并进基础规则；删除旧 `.session-workspace` 布局断点，自动化规则在 960px 使用窄屏布局。`ResizeHandle` hover 阴影改为贴面板边缘（start 用 `inset -2px 0 0`，end 用 `inset 2px 0 0`）。
- 其它：`Cmd/Ctrl+B` 增加 `!event.shiftKey`；Palette 高亮变化时 `scrollIntoView({ block: "nearest" })`；底栏删除 `工作槽 X/Y`（保留右侧「运行态」按钮计数）；ACP 状态条移入 `.acp-feed-wrap` 并改为 26px 绝对定位悬浮条，`.acp-feed` 顶部 padding 36px 留位，顶部 chrome 回到 106px；`Diff`/`Bot Comms`/`Split` → 差异/协作/分栏，`Needs you` → 待你决策，`Bot Comms`/`Runtime Inspector` kicker 中文化。
- 新增 / 扩展测试：`src/acp/feedWindow.test.ts`（测量高度、估算回退、overscan、底部夹取、spacer 高度守恒）；`AcpSessionView.reading.test.tsx`（mock `clientHeight` / `getBoundingClientRect` 的 120 条消息首帧窗口化与滚动后窗口移动；CSS/JS/Rust/Python 注释高亮）；`src/acp/AcpRawSessionView.test.tsx`（隐藏态不更新、显示后 flush 最新快照）；`AppShell.test.tsx`（Shift+B 不触发、Palette scrollIntoView、Inspector 抽屉可拖拽、无工作槽）；`SessionPanel.test.tsx`（files/diff disabled）。

## 正确性复核补修

- 停靠右抽屉可见时，侧栏与抽屉共用窗口宽度预算，给会话区预留 480px。固定抽屉可继续拖宽。窗口变化只调整实际宽度，保留用户保存的偏好。
- 工具与思考卡片的展开状态按会话内条目保存。虚拟列表首测和尺寸变化均以边框盒记账。
- 新增布局预算、已打开卡片跨滚动窗口、边框盒测量、隐藏日志限频及单订阅生命周期测试。
- 当前质量门见 [PR #173 的检查](https://github.com/SophiaData/AgentTerm/pull/173/checks)。原生窗口和真实 WebView 滚动仍待验证。

## 验证

- GitHub Actions run [51039280889](https://github.com/SophiaData/AgentTerm/actions/runs/51039280889)（提交 `0c9635c`，复审修复后）四项全绿：`changes`、`frontend`、`rust-windows`、`quality (macos-latest)` 全部 SUCCESS。
  - `frontend`：`pnpm check:frontend` 通过（契约测试、prettier `format:check`、eslint、typecheck、vitest 62 个文件 592 个测试通过、build）。
  - `rust-windows`：cargo fmt / clippy / test 通过，571 passed、6 ignored、0 failed。
  - `quality (macos-latest)`：577 passed、6 ignored、0 failed。
- 首轮 run [51019080070](https://github.com/SophiaData/AgentTerm/actions/runs/51019080070)（提交 `8dfbb39`）四项全绿（frontend 60 个文件 580 个测试）。
- 新增测试：`src/shared/liveIndicators.test.tsx`（耗时 1Hz 自增、失活归零、限流倒计时到「可重试」）；`src/terminal/SessionPanel.test.tsx`（对话切协议日志保持挂载；路径进 tooltip 与分屏/文件/差异/关闭动作）。
- 扩展测试：`AppShell.test.tsx`（Palette 上下键高亮 Enter 执行、主题弹层外点关闭、窄屏 Esc 关侧栏、键盘拖宽 handle；旧 `C`/`D` 标题断言改新快捷键）；`SessionTabStrip.test.tsx`（Backspace 不再关窗，Ctrl+W / Cmd+W 关闭）；`WorkspaceStartView.test.tsx`（1-click 启动、无 `>_` 与免责声明、busy 禁用选项）；`AcpSessionView.reading.test.tsx`（TypeScript 围栏高亮 token 与原文保留）；`AcpSessionView.test.tsx` 代码文本断言改为 `textContent`；`App.dom.test.tsx` 适配中文标签与 SessionWorkspace mock 的「差异」按钮。

## 未验证边界

- 本地未运行 cargo / pnpm / vitest；以上全部来自 GitHub Actions。
- 真实桌面窗口的 macOS 融合标题栏、拖拽调宽与 36px 顶栏未在真机做视觉验收；jsdom 只覆盖键盘与状态逻辑。
- ACP feed 虚拟滚动的单测依赖 mock 的 `clientHeight` / `getBoundingClientRect`（jsdom 无真实布局，`clientHeight === 0` 时仍回退全量渲染）；真实浏览器长会话的测量精度与滚动稳定性未验证。
- 旧 `--color-*` 变量层仍被既有规则引用，未整体迁移到 `--at-*`；本次只保证新增/覆盖的 chrome 规则用 `--at-*`。
- 文案中文化覆盖 rail 标签与主要标题/按钮，`Worktree` 作为技术名词保留；`docs/tasks.md` 的 `工作流` 等页面内文案与更深的混合文案未逐条清理。
