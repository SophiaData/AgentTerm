# AgentTerm 界面设计规范 v2.0

> 状态：生效中。本文是 AgentTerm v2.0 路线图 PR 1–4 的唯一设计真相源。
> 适用范围：`src/` 桌面 WebView 界面。Rust 数据模型与生产自动化不在本轮范围。

## 0. 不可变基线

AgentTerm v2.0 是纯中性、克制的桌面工作台，不是营销看板。

- 92% 的界面使用无彩色黑白灰；语义色只表达成功、信息、警告、错误和 Diff。
- 禁止蓝紫霓虹渐变、发光大边框、玻璃拟态、装饰性阴影和廉价“后台默认绿”大面积铺色。
- 结构服从信息密度：边界用 1px 描边，层级用表面明度差，不靠粗重阴影。
- 每个操作必须连接真实能力。尚未接入的 Inbox / Auto 只显示说明型空态，不放假按钮。
- 主题切换只能改变颜色令牌，不得改变结构尺寸；切换过程 `CLS = 0`。

## 1. 五区信息架构

| 一级空间   | 职责                        | v2.0 数据状态                         |
| ---------- | --------------------------- | ------------------------------------- |
| `Inbox`    | 待你决策的事项              | 说明型空态，PR 3 接入真实数据         |
| `Threads`  | 1:1 会话与 Worktree IDE     | 挂载现有会话、3-Scope Diff 与文件面板 |
| `Board`    | 5 列、多 Worktree 看板      | 直接挂载现有 `BoardPanel`             |
| `Workflow` | 自动流转拓扑与 Bot 通信审计 | 直接挂载现有 `WorkflowGraphView`      |
| `Auto`     | 定时与事件自动化            | v2.0 轻量占位，v2.1 接入真实能力      |

旧版右栏 `TaskWorkbench` 不再占用主布局。任务决策统一进入 `Board`，会话交付统一进入 `Threads` 的 Worktree 审阅。

## 2. 固定壳层与尺寸

以下尺寸在所有主题和断点中保持不变：

```css
--at-rail-width: 56px;
--at-topbar-height: 40px;
--at-statusbar-height: 30px;
--at-radius-sm: 4px;
--at-radius-md: 6px;
--at-radius-lg: 8px;
--at-border-width: 1px;
--at-motion-fast: 150ms cubic-bezier(0.2, 0, 0, 1);
--at-motion-base: 200ms cubic-bezier(0.2, 0, 0, 1);
```

### 2.1 最左图标导航栏

- 宽 56px，顶部保留克制的单色 `AT` 徽标。
- 常驻且仅常驻 5 个一级空间图标：`Inbox / Threads / Board / Workflow / Auto`。
- 底部放主题切换、远程配对、设置入口；不显示 4 个常驻绿色 CLI 大胶囊。

### 2.2 上下文侧边栏

- 按“仓库 → Worktree / 会话”分组，显示 6px 状态圆点。
- Diff 统计必须使用 `tabular-nums`。
- 底部用一条紧凑 Runtime 健康条汇总运行态，替代旧版 4 个绿色大胶囊。
- 可收起；移动/窄布局以遮罩抽屉呈现。

### 2.3 顶栏

全局顶栏硬上限为 4 项：

1. 面包屑；
2. Command Palette 触发器；
3. 最多 1 个分支 / Worktree 上下文芯片；
4. 侧栏切换分段按钮。

不得加入多胶囊操作区。Windows 沿用原生、与 OS 对齐的窗口控制，不自行绘制伪窗口按钮。快捷键标签按平台显示 `Ctrl+K / Ctrl+J` 或 `⌘K / ⌘J`。

### 2.4 主工作区

- `Threads` 保留会话视图、`Latest Turn | Branch | Unstaged` 3-Scope 切换骨架和 Worktree Diff。
- `Board` 是 5 列看板，列宽可横向扩展，卡片不挤入侧栏。
- `Workflow` 展示自动流转拓扑和 Bot 通信审计；没有任务或图数据时显示局部空态。
- `Inbox` 与 `Auto` 只显示标题、当前边界和后续接入说明，不伪造数据与操作。

### 2.5 状态栏

- 固定高 30px，始终显示在窗口底部。
- 左侧：真实活跃会话数 + Daemon 连接态。
- 右侧：次级描边风格的 `Ask Orchestrator` 触发器，以及主题和远程快捷入口。
- 高对比实心主按钮只留给关键确认动作，例如关闭运行会话、覆盖或生产写入。
- Daemon 离线时，在状态栏上方显示 28px 重连横幅；不得只把状态点变红。

## 3. 响应式断点

| 宽度          | 布局规则                                       |
| ------------- | ---------------------------------------------- |
| `≥ 1600px`    | 五区全展开；右侧默认 60% Diff / 40% 次面板分屏 |
| `1360–1599px` | 右侧默认单 Tab：`Diff                          | Bot Comms | Split`，防止代码折行 |
| `< 1360px`    | 右侧收起为滑出抽屉；`D` 切换，`Esc` 关闭       |

补充约束：

- `< 1100px` 时上下文侧边栏改为遮罩抽屉，但左侧 56px 导航栏仍保留。
- 主区域使用 `minmax(0, 1fr)`，代码区必须允许单行横向滚动，不得强制换行。
- 断点只改变布局与呈现方式，不改变令牌定义的尺寸上限。

## 4. 主题与颜色令牌

5 套主题通过同一组 `--at-*` Token 表达。所有正文、次级文字、语义文字、按钮文字和 Diff 文字均按 WCAG 2.1 AA 设计，对比度至少 4.5:1；非文本图形至少 3:1。

### 4.1 通用语义映射

| Token                                   | 用途                 |
| --------------------------------------- | -------------------- |
| `--at-surface-app`                      | 窗口背景             |
| `--at-surface-rail`                     | 左导航栏             |
| `--at-surface-sidebar`                  | 上下文侧栏           |
| `--at-surface-canvas`                   | 主画布 / 终端背景    |
| `--at-surface`                          | 卡片与主面板         |
| `--at-surface-elevated`                 | 浮层、弹层           |
| `--at-surface-active`                   | 选中、按下、当前空间 |
| `--at-border-subtle`                    | 分隔线               |
| `--at-border-default`                   | 输入框、次级按钮     |
| `--at-border-strong`                    | 悬停、强调边界       |
| `--at-text-primary`                     | 标题、正文           |
| `--at-text-secondary`                   | 说明、次操作         |
| `--at-text-tertiary`                    | 路径、时间、弱提示   |
| `--at-accent`                           | 主题唯一强调色       |
| `--at-on-accent`                        | 强调色上的文字       |
| `--at-status-ok`                        | 成功、在线           |
| `--at-status-info`                      | 信息、同步           |
| `--at-status-warn`                      | 警告、待确认         |
| `--at-status-err`                       | 失败、危险           |
| `--at-diff-add-bg` / `--at-diff-add-fg` | 新增行背景 / 文字    |
| `--at-diff-del-bg` / `--at-diff-del-fg` | 删除行背景 / 文字    |
| `--at-canvas-dot`                       | 画布点阵             |

### 4.2 Dark · Obsidian（默认）

| 组         | 值                                                                                                                                |
| ---------- | --------------------------------------------------------------------------------------------------------------------------------- |
| surface    | app `#0D0E11` / rail `#0F1115` / sidebar `#121419` / canvas `#0B0C0F` / surface `#161920` / elevated `#1D212A` / active `#232833` |
| border     | subtle `#1F242E` / default `#2A303C` / strong `#3C4454`                                                                           |
| text       | primary `#ECEEF2` / secondary `#B4BAC6` / muted `#8B93A4`                                                                         |
| accent     | `#ECEEF2` / on-accent `#0D0E11`                                                                                                   |
| status     | ok `#34D399` / info `#22D3EE` / warn `#FBBF24` / err `#F87171`                                                                    |
| diff       | add `#11281E` / `#6EE7B7`；del `#2B1418` / `#FDA4AF`                                                                              |
| canvas-dot | `#252A35`                                                                                                                         |

### 4.3 Light · Paper Light

| 组         | 值                                                                                                                                |
| ---------- | --------------------------------------------------------------------------------------------------------------------------------- |
| surface    | app `#F4F5F7` / rail `#ECEEF2` / sidebar `#F8F9FB` / canvas `#F4F5F7` / surface `#FFFFFF` / elevated `#FFFFFF` / active `#E6E9EF` |
| border     | subtle `#E5E8EE` / default `#D4D8E0` / strong `#B8BFCC`                                                                           |
| text       | primary `#111318` / secondary `#3F4652` / muted `#5E6675`                                                                         |
| accent     | `#111318` / on-accent `#FFFFFF`                                                                                                   |
| status     | ok `#047857` / info `#0E7490` / warn `#B45309` / err `#B91C1C`                                                                    |
| diff       | add `#E7F8EF` / `#065F46`；del `#FDECEC` / `#9F1239`                                                                              |
| canvas-dot | `#D7DCE4`                                                                                                                         |

### 4.4 Warm · Warm Gray

| 组         | 值                                                                                                                                |
| ---------- | --------------------------------------------------------------------------------------------------------------------------------- |
| surface    | app `#F3F1ED` / rail `#EBE7E0` / sidebar `#F7F5F1` / canvas `#F3F1ED` / surface `#FDFCFA` / elevated `#FFFFFF` / active `#E8E3DA` |
| border     | subtle `#E5E0D7` / default `#D5CEC2` / strong `#B8AFA2`                                                                           |
| text       | primary `#1C1917` / secondary `#44403C` / muted `#665F58`                                                                         |
| accent     | `#292524` / on-accent `#FDFCFA`                                                                                                   |
| status     | ok `#15803D` / info `#0F766E` / warn `#A16207` / err `#B91C1C`                                                                    |
| diff       | add `#E8F4EC` / `#14532D`；del `#FAECEA` / `#881337`                                                                              |
| canvas-dot | `#D8D1C6`                                                                                                                         |

### 4.5 Nord

| 组         | 值                                                                                                                                |
| ---------- | --------------------------------------------------------------------------------------------------------------------------------- |
| surface    | app `#242933` / rail `#20252E` / sidebar `#292E39` / canvas `#222730` / surface `#2E3440` / elevated `#3B4252` / active `#3B4252` |
| border     | subtle `#383F4E` / default `#434C5E` / strong `#566177`                                                                           |
| text       | primary `#ECEFF4` / secondary `#C8D0DE` / muted `#9AA5B8`                                                                         |
| accent     | `#88C0D0` / on-accent `#111318`                                                                                                   |
| status     | ok `#A3BE8C` / info `#88C0D0` / warn `#EBCB8B` / err `#F08A93`                                                                    |
| diff       | add `#273832` / `#A3BE8C`；del `#3D2930` / `#F0A4AC`                                                                              |
| canvas-dot | `#394150`                                                                                                                         |

### 4.6 Forest

| 组         | 值                                                                                                                                |
| ---------- | --------------------------------------------------------------------------------------------------------------------------------- |
| surface    | app `#0D1411` / rail `#0F1713` / sidebar `#121C17` / canvas `#0B110E` / surface `#16231D` / elevated `#1D2E26` / active `#22362C` |
| border     | subtle `#1F3128` / default `#2A4135` / strong `#3B5A49`                                                                           |
| text       | primary `#E7F0EB` / secondary `#B2C4BA` / muted `#879E92`                                                                         |
| accent     | `#4ADE80` / on-accent `#0B110E`                                                                                                   |
| status     | ok `#4ADE80` / info `#2DD4BF` / warn `#FACC15` / err `#F87171`                                                                    |
| diff       | add `#142E22` / `#6EE7B7`；del `#2F181C` / `#FCA5A5`                                                                              |
| canvas-dot | `#22362C`                                                                                                                         |

## 5. 字体、数值与滚动条

```css
--at-font-sans:
  "Inter", "Segoe UI", "Microsoft YaHei UI", "PingFang SC", "Hiragino Sans",
  "Noto Sans CJK SC", system-ui, sans-serif;
--at-font-mono:
  "JetBrains Mono", "Cascadia Code", "SF Mono", "Microsoft YaHei UI",
  "PingFang SC", ui-monospace, Consolas, monospace;
```

- 桌面应用不联网加载 webfont，缺失字体回落到上述本地栈。
- 路径、命令、代码、版本号使用 mono；正文使用 sans。
- 所有数值、行号、时间戳、Diff 统计强制 `font-variant-numeric: tabular-nums`。
- 全局自定义滚动条：透明轨道、8px 细滑块、`scrollbar-width: thin`。
- 可滚动容器统一 `scrollbar-gutter: stable`，彻底替代 Windows WebView2 默认 17px 粗滚动条。
- 不隐藏滚动条；颜色随主题变幻，轨道保持透明。

## 6. 动效与性能

- 仅允许 `transform` 和 `opacity` 动画，时长 150–200ms。
- 不通过动画修改 `width`、`height`、`grid-template-columns`，不制造布局抖动。
- 主题切换只替换 CSS 变量；严禁重建树或切换不同尺寸组件。
- `prefers-reduced-motion: reduce` 时移除位移、缩放和过渡，保留必要的即时状态变化。
- 主界面目标 `CLS = 0`；字体、图标、状态条、滚动条均预留稳定尺寸。

## 7. 非快乐路径

### 7.1 空态

- 位于目标区域内部，标题 + 当前边界 + 下一步说明，最大行宽 420px。
- 不使用插画、emoji 或伪数据按钮。
- Inbox 与 Auto 的 v2.0 文案必须明确“后续版本接入”，不承诺当前能力。

### 7.2 局部骨架加载态

- 只覆盖正在加载的列表、图或卡片，不锁死整个壳层。
- 骨架块使用 `--at-surface-active`，尺寸与最终内容一致。
- 超过 400ms 才显示骨架，避免快请求闪烁。

### 7.3 内联错误态

- 错误出现在失败对象附近，使用 `role="alert"`。
- 文案格式为“发生了什么 + 用户可做的下一步”；禁止只显示错误码。
- 不因局部错误关闭导航栏、侧栏或状态栏。

### 7.4 Daemon 离线

- 状态栏连接态改为 `Offline / Reconnecting`，使用文字 + 图标 + 错误色。
- 状态栏上方出现 28px 重连横幅，保留“重试连接”真实操作和最后检查时间。
- 无 Daemon 时仍可阅读已有内容；不伪造“在线”或假成功反馈。

## 8. 组件与交互

### 8.1 按钮

| 变体      | 用法                 | 规则                                               |
| --------- | -------------------- | -------------------------------------------------- |
| Primary   | 每屏关键确认         | 实心 `--at-accent`，文字 `--at-on-accent`          |
| Secondary | 普通操作             | 透明底 + `--at-border-default` 描边                |
| Ghost     | 工具栏、取消         | 无描边，hover 用 `--at-surface-active`             |
| Danger    | 结束会话、不可逆动作 | 错误色描边与文字，不使用大面积红色实心             |
| Icon      | 导航与状态栏         | 16px 图标，命中区至少 28×28px，必须有 `aria-label` |

### 8.2 输入与 IME

- 所有输入框和全局快捷键在处理 Enter、Escape 或单键命令前，必须统一守卫：

```ts
event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229;
```

- 全局快捷键：`Ctrl/⌘+K` 打开 Command Palette，`Ctrl/⌘+J` 打开 Ask Orchestrator，`C` 切换上下文侧栏，`D` 切换右侧抽屉，`Esc` 关闭当前浮层。
- 单键 `C` / `D` 在输入框、文本域、下拉框、`contenteditable` 中不得触发。
- 焦点态使用 2px 可见轮廓；不得只靠颜色表达状态。

### 8.3 Command Palette 与状态表达

- Palette 是真实命令入口：切换五区、切换主题、聚焦当前会话和打开远程配对。
- 状态统一为“图标 + 文字 + 颜色”。灰度截图中仍可区分运行、离线、警告和失败。
- 主题菜单使用 `menuitemradio`；当前主题带可读选中标记。

## 9. 无障碍与验收

- 正文、状态文字、按钮文字和 Diff 文字对比度 ≥4.5:1。
- 键盘可完成：五区切换、主题切换、侧栏切换、右侧抽屉与浮层关闭。
- 导航使用 `<nav>`，当前空间带 `aria-current="page"`，图标按钮均有名称。
- 主壳层在 1280 / 1440 / 1920 三档宽度下无横向页面滚动、无顶栏溢出。
- 同一内容在 5 套主题下结构尺寸一致，主题切换 `CLS = 0`。
- 旧版 4 个绿色 CLI 大胶囊、旧多胶囊顶栏和右栏 `TaskWorkbench` 不得回归。
- `pnpm run check` 与既有 Rust 测试通过；`Cargo.toml` 不新增依赖。

## 10. PR 边界

- PR 1 只建立设计系统、主题、五区壳层和非快乐路径基础，不改后端数据库 Schema、不新增 Rust 依赖。
- PR 2–4 必须引用本文的 Token、尺寸、断点与交互约束，不得自行定义第二套视觉语言。
- 任何新增颜色先证明对比度，再进入主题 Token；任何新增顶栏动作都必须替换现有 4 项之一，而不是追加。
