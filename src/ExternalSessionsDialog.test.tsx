// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import ExternalSessionsDialog, {
  type ExternalSessionDiscovery,
} from "./ExternalSessionsDialog";
import type {
  ExternalSessionHistoryCollection,
} from "./ExternalSessionHistory";
import { displayPath } from "./projects/displayPath";

const mocks = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));

type Deferred<T> = {
  promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (reason?: unknown) => void;
};

function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

const LIVE_COMMAND = "list_external_sessions";
const HISTORY_COMMAND = "list_external_session_history";
const DISCARDED_LIVE_PID = 8765;
type HistoryCollection = ExternalSessionHistoryCollection;
type HistorySnapshot = HistoryCollection["snapshots"][number];
type HistoryRecord = HistorySnapshot["records"][number];
type HistoryRecordWithSentinels = HistoryRecord & {
  body?: string;
  prompt?: string;
  summary?: string;
};

function liveSnapshot(
  overrides: Partial<ExternalSessionDiscovery> = {},
): ExternalSessionDiscovery {
  return {
    capturedAtMs: Date.UTC(2026, 11, 31, 4, 0, 0),
    platform: "windows",
    available: true,
    unavailableReason: null,
    sessions: [
      {
        pid: 4312,
        toolId: "claude",
        executable: "claude.exe",
        cwd: "E:\\work\\external",
        cwdUnavailableReason: null,
        parentPid: 4100,
        parentStartedAtMs: 1_700_000_000_000,
        parentRelationshipVerified: true,
        parentUnavailableReason: null,
        terminalWindow: null,
        terminalSession: null,
        terminalUnavailableReason: "terminalNotReliablyDiscoverable",
        startedAtMs: 1_700_000_001_000,
        startedAtUnavailableReason: null,
        sessionIdentifier: {
          kind: "sessionId",
          value: "external-alive-session-1",
          source: "commandLineExplicit",
        },
        sessionIdentifierUnavailableReason: null,
        source: "externalAlive",
      },
    ],
    excludedManaged: [
      {
        runtime: "daemon",
        sessionId: "managed-session",
        toolId: "codex",
        pid: 2200,
        startedAtMs: 1_699_999_999_000,
        identityVerified: true,
        coveredDescendants: 1,
        source: "agentTermManaged",
      },
    ],
    ...overrides,
  };
}

function historyCollection(
  overrides: Partial<ExternalSessionHistoryCollection> = {},
): ExternalSessionHistoryCollection {
  return {
    snapshots: [
      {
        provider: "codex",
        available: true,
        unavailableReason: null,
        revision: "codex-revision-sentinel-8a71",
        historyState: "historicalMetadata",
        records: [
          {
            provider: "codex",
            canonicalProjectPath: "\\\\?\\E:\\work\\codex-project",
            sessionId: "codex-history-session-1",
            startedAtMs: Date.UTC(2026, 11, 30, 8, 30, 0),
            updatedAtMs: null,
            historyState: "historicalMetadata",
          },
        ],
      },
      {
        provider: "claude",
        available: true,
        unavailableReason: null,
        revision: "claude-revision-sentinel-5f23",
        historyState: "historicalMetadata",
        records: [
          {
            provider: "claude",
            canonicalProjectPath: "/Users/runner/projects/claude-project",
            sessionId: "11111111-1111-4111-8111-111111111111",
            startedAtMs: null,
            updatedAtMs: null,
            historyState: "historicalMetadata",
          },
        ],
      },
    ],
    ...overrides,
  };
}

function installInvokeRoutes(
  routes: Partial<Record<string, (() => Promise<unknown>)[]>>,
) {
  mocks.invoke.mockImplementation((command: string) => {
    const route = routes[command]?.shift();
    if (!route) {
      return Promise.reject(new Error(`unexpected command ${command}`));
    }
    try {
      return route();
    } catch (caught) {
      return Promise.reject(caught);
    }
  });
}

function expectReadOnlyActions() {
  const labels = screen
    .getAllByRole("button")
    .map((button) => button.textContent?.trim() ?? "");
  expect(labels).toHaveLength(2);
  expect(labels).toContain("刷新");
  expect(labels).toContain("关闭");
  expect(
    labels.some((label) => /接管|输入|resume|停止|继续|恢复/i.test(label)),
  ).toBe(false);
}

afterEach(cleanup);
beforeEach(() => {
  mocks.invoke.mockReset();
});

describe("ExternalSessionsDialog", () => {
  it("calls both read-only commands with empty arguments and renders separate sections", async () => {
    installInvokeRoutes({
      [LIVE_COMMAND]: [() => Promise.resolve(liveSnapshot())],
      [HISTORY_COMMAND]: [() => Promise.resolve(historyCollection())],
    });
    const onClose = vi.fn();
    render(<ExternalSessionsDialog onClose={onClose} />);

    expect(await screen.findByText("PID 4312")).toBeTruthy();
    expect(await screen.findByText("codex-history-session-1")).toBeTruthy();
    expect(mocks.invoke).toHaveBeenCalledTimes(2);
    expect(mocks.invoke).toHaveBeenCalledWith(LIVE_COMMAND, {});
    expect(mocks.invoke).toHaveBeenCalledWith(HISTORY_COMMAND, {});

    expect(screen.getByRole("heading", { name: "外部存活" })).toBeTruthy();
    expect(
      screen.getByRole("heading", { name: "CLI 历史记录" }),
    ).toBeTruthy();
    expect(screen.getByText("外部存活 1")).toBeTruthy();
    expect(screen.getAllByText("历史记录 1")).toHaveLength(2);
    expect(
      screen.getAllByText("不可发现（历史元数据未提供可靠时间）"),
    ).toHaveLength(3);
    expect(
      screen.getByText(
        new Date(Date.UTC(2026, 11, 30, 8, 30, 0)).toLocaleString("zh-CN", {
          hour12: false,
        }),
      ),
    ).toBeTruthy();
    expect(
      screen.getByText(displayPath("\\\\?\\E:\\work\\codex-project"), {
        selector: "dd",
      }),
    ).toBeTruthy();
    expect(
      screen.getByTitle(displayPath("\\\\?\\E:\\work\\codex-project")),
    ).toBeTruthy();
    expect(screen.getByText("codex-history-session-1")).toBeTruthy();
    expect(
      screen.getByText("11111111-1111-4111-8111-111111111111"),
    ).toBeTruthy();
    expect(
      screen.getAllByText(
        "历史元数据（只证明 CLI 曾保存记录，不代表当前存活）",
      ),
    ).toHaveLength(2);
    expect(
      screen.getByText(/历史只证明 CLI 曾保存记录，不代表当前存活/),
    ).toBeTruthy();
    expect(screen.queryByText(/codex-revision-sentinel-8a71/)).toBeNull();
    expect(screen.queryByText(/claude-revision-sentinel-5f23/)).toBeNull();
    expectReadOnlyActions();

    fireEvent.click(screen.getByRole("button", { name: "关闭外部会话列表" }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("isolates out-of-order responses between live and history", async () => {
    const live = deferred<ExternalSessionDiscovery>();
    const history = deferred<ExternalSessionHistoryCollection>();
    installInvokeRoutes({
      [LIVE_COMMAND]: [() => live.promise],
      [HISTORY_COMMAND]: [() => history.promise],
    });
    render(<ExternalSessionsDialog onClose={vi.fn()} />);

    await act(async () => {
      history.resolve(historyCollection());
      await Promise.resolve();
    });
    expect(await screen.findByText("codex-history-session-1")).toBeTruthy();
    expect(screen.queryByText("PID 4312")).toBeNull();

    await act(async () => {
      live.resolve(liveSnapshot());
      await Promise.resolve();
    });
    expect(await screen.findByText("PID 4312")).toBeTruthy();
    expect(screen.getByText("外部存活 1")).toBeTruthy();
    expect(screen.getByText("codex-history-session-1")).toBeTruthy();
    expect(screen.queryByText("外部存活 2")).toBeNull();
  });

  it("keeps live results visible with a fixed history error and no raw exception", async () => {
    installInvokeRoutes({
      [LIVE_COMMAND]: [() => Promise.resolve(liveSnapshot())],
      [HISTORY_COMMAND]: [
        () => Promise.reject(new Error("RAW_HISTORY_BACKEND_SECRET")),
      ],
    });
    render(<ExternalSessionsDialog onClose={vi.fn()} />);

    expect(await screen.findByText("PID 4312")).toBeTruthy();
    expect(
      await screen.findByText("无法读取 CLI 历史记录，请稍后重试。"),
    ).toBeTruthy();
    expect(screen.getByText("外部存活 1")).toBeTruthy();
    expect(screen.queryByText(/RAW_HISTORY_BACKEND_SECRET/)).toBeNull();
  });

  it("keeps history results visible with a fixed live error and no raw exception", async () => {
    installInvokeRoutes({
      [LIVE_COMMAND]: [
        () => Promise.reject(new Error("RAW_LIVE_BACKEND_SECRET")),
      ],
      [HISTORY_COMMAND]: [() => Promise.resolve(historyCollection())],
    });
    render(<ExternalSessionsDialog onClose={vi.fn()} />);

    expect(
      await screen.findByText("无法读取外部存活会话，请稍后重试。"),
    ).toBeTruthy();
    expect(await screen.findByText("codex-history-session-1")).toBeTruthy();
    expect(screen.queryByText(/RAW_LIVE_BACKEND_SECRET/)).toBeNull();
  });

  it("renders one unavailable provider without hiding another available provider", async () => {
    const collection = historyCollection();
    collection.snapshots = [
      {
        ...collection.snapshots[1],
        available: false,
        unavailableReason: "projectPathUnsupported",
        records: [],
      },
      collection.snapshots[0],
    ];
    installInvokeRoutes({
      [LIVE_COMMAND]: [() => Promise.resolve(liveSnapshot())],
      [HISTORY_COMMAND]: [() => Promise.resolve(collection)],
    });
    render(<ExternalSessionsDialog onClose={vi.fn()} />);

    expect(await screen.findByText("codex-history-session-1")).toBeTruthy();
    expect(
      screen.getByText("不可发现（项目路径无法按 Claude 目录规则安全映射）"),
    ).toBeTruthy();
    expect(screen.getByText("历史记录 0")).toBeTruthy();
    expect(screen.getByText("历史记录 1")).toBeTruthy();
    expect(screen.queryByText("当前未发现该提供方的历史记录。")).toBeNull();
  });

  it("maps every fixed unavailable reason and fails closed for unknown values", async () => {
    const reasons = [
      ["rootMissing", "未找到受信任的历史目录"],
      ["rootUnreadable", "无法读取受信任的历史目录"],
      ["rootInvalid", "受信任的历史目录类型或路径无效"],
      ["projectRegistryUnavailable", "项目列表暂时不可用"],
      ["projectPathUnsupported", "项目路径无法按 Claude 目录规则安全映射"],
      ["invalidMetadata", "历史元数据无效"],
      ["limitExceeded", "历史发现超过安全上限"],
      ["linkOrReparse", "检测到符号链接、junction 或重解析点，已失败关闭"],
      ["conflict", "历史身份或项目映射存在冲突"],
      ["futureUnknownReason", "原因未确认"],
    ] as const;
    const collection = historyCollection();
    collection.snapshots = reasons.map(
      ([reason], index): HistorySnapshot => ({
        provider: index % 2 === 0 ? "codex" : "claude",
        available: false,
        unavailableReason:
          reason as unknown as HistorySnapshot["unavailableReason"],
        revision: `reason-${index}`,
        historyState: "historicalMetadata",
        records: [],
      }),
    );
    installInvokeRoutes({
      [LIVE_COMMAND]: [() => Promise.resolve(liveSnapshot())],
      [HISTORY_COMMAND]: [() => Promise.resolve(collection)],
    });
    render(<ExternalSessionsDialog onClose={vi.fn()} />);

    for (const [, expected] of reasons) {
      expect(
        (await screen.findAllByText(`不可发现（${expected}）`)).length,
      ).toBeGreaterThan(0);
    }
  });

  it("does not render body, prompt or summary sentinels", async () => {
    const collection = historyCollection();
    collection.snapshots[0].records[0].sessionId =
      "visible-history-session-id";
    const record =
      collection.snapshots[0].records[0] as HistoryRecordWithSentinels;
    record.body = "transcript-body-sentinel";
    record.prompt = "prompt-sentinel";
    record.summary = "summary-sentinel";
    installInvokeRoutes({
      [LIVE_COMMAND]: [() => Promise.resolve(liveSnapshot())],
      [HISTORY_COMMAND]: [() => Promise.resolve(collection)],
    });
    const { container } = render(
      <ExternalSessionsDialog onClose={vi.fn()} />,
    );
    expect(await screen.findByText("visible-history-session-id")).toBeTruthy();

    const text = container.textContent ?? "";
    expect(text).not.toContain("RAW_HISTORY_BACKEND_SECRET");
    const html = container.innerHTML;
    for (const sentinel of [
      "transcript-body-sentinel",
      "prompt-sentinel",
      "summary-sentinel",
    ]) {
      expect(html).not.toContain(sentinel);
    }
  });

  it("refreshes both routes, disables refresh while either is pending, and drops stale responses", async () => {
    const firstLive = deferred<ExternalSessionDiscovery>();
    const staleLive = deferred<ExternalSessionDiscovery>();
    const firstHistory = deferred<ExternalSessionHistoryCollection>();
    const staleHistory = deferred<ExternalSessionHistoryCollection>();
    installInvokeRoutes({
      [LIVE_COMMAND]: [() => firstLive.promise, () => staleLive.promise],
      [HISTORY_COMMAND]: [
        () => firstHistory.promise,
        () => staleHistory.promise,
      ],
    });
    render(<ExternalSessionsDialog onClose={vi.fn()} />);

    const refresh = screen.getByRole("button", {
      name: "读取中…",
    }) as HTMLButtonElement;
    expect(refresh.disabled).toBe(true);

    await act(async () => {
      firstLive.resolve(liveSnapshot());
      await Promise.resolve();
    });
    expect(refresh.disabled).toBe(true);

    await act(async () => {
      firstHistory.resolve(historyCollection());
      await Promise.resolve();
    });
    await waitFor(() => expect(refresh.disabled).toBe(false));
    expect(screen.getByText("codex-history-session-1")).toBeTruthy();

    fireEvent.click(refresh);
    expect(refresh.disabled).toBe(true);
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledTimes(4));
    expect(
      mocks.invoke.mock.calls.filter(([name]) => name === LIVE_COMMAND),
    ).toHaveLength(2);
    expect(
      mocks.invoke.mock.calls.filter(([name]) => name === HISTORY_COMMAND),
    ).toHaveLength(2);

    await act(async () => {
      staleHistory.resolve(
        historyCollection({
          snapshots: [
            {
              ...historyCollection().snapshots[0],
              records: [
                {
                  ...historyCollection().snapshots[0].records[0],
                  sessionId: "stale-history-session",
                },
              ],
            },
          ],
        }),
      );
      staleLive.resolve(
        liveSnapshot({
          sessions: [
            {
              ...liveSnapshot().sessions[0],
              pid: DISCARDED_LIVE_PID,
            },
          ],
        }),
      );
      await Promise.resolve();
    });
    expect(await screen.findByText("PID 8765")).toBeTruthy();
    expect(await screen.findByText("stale-history-session")).toBeTruthy();
    expect(screen.queryByText("PID 4312")).toBeNull();
    expect(screen.queryByText("codex-history-session-1")).toBeNull();
  });

  it("ignores late responses after close and unmount without side effects", async () => {
    const live = deferred<ExternalSessionDiscovery>();
    const history = deferred<ExternalSessionHistoryCollection>();
    installInvokeRoutes({
      [LIVE_COMMAND]: [() => live.promise],
      [HISTORY_COMMAND]: [() => history.promise],
    });
    const onClose = vi.fn();
    const view = render(<ExternalSessionsDialog onClose={onClose} />);

    fireEvent.click(screen.getByRole("button", { name: "关闭外部会话列表" }));
    expect(onClose).toHaveBeenCalledTimes(1);
    await act(async () => {
      live.resolve(
        liveSnapshot({
          sessions: [
            {
              ...liveSnapshot().sessions[0],
              pid: DISCARDED_LIVE_PID,
            },
          ],
        }),
      );
      history.resolve(historyCollection());
      await Promise.resolve();
    });
    expect(view.container.textContent ?? "").not.toContain("PID 8765");
    expect(view.container.textContent ?? "").not.toContain(
      "codex-history-session-1",
    );
    expect(onClose).toHaveBeenCalledTimes(1);
    view.unmount();
    expect(view.container.textContent ?? "").not.toContain(
      "codex-history-session-1",
    );
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("shows a fixed fail-closed reason when the whole live snapshot is unavailable", async () => {
    installInvokeRoutes({
      [LIVE_COMMAND]: [
        () =>
          Promise.resolve(
            liveSnapshot({
              platform: "macOs",
              available: false,
              unavailableReason: "platformUnsupported",
              sessions: [],
              excludedManaged: [],
            }),
          ),
      ],
      [HISTORY_COMMAND]: [() => Promise.resolve(historyCollection())],
    });
    render(<ExternalSessionsDialog onClose={vi.fn()} />);
    expect(await screen.findByText("当前无法发现外部会话")).toBeTruthy();
    expect(screen.getByText("当前平台不支持只读发现")).toBeTruthy();
    expect(
      screen.queryByText("当前未发现外部存活的 Claude Code / Codex 会话。"),
    ).toBeNull();
    expect(await screen.findByText("codex-history-session-1")).toBeTruthy();
  });

  it("keeps the existing managed exclusion details and read-only action set", async () => {
    installInvokeRoutes({
      [LIVE_COMMAND]: [() => Promise.resolve(liveSnapshot())],
      [HISTORY_COMMAND]: [() => Promise.resolve(historyCollection())],
    });
    render(<ExternalSessionsDialog onClose={vi.fn()} />);
    expect(await screen.findByText("PID 4312")).toBeTruthy();
    expect(
      screen.getByText("AgentTerm 受管进程根已排除（1）"),
    ).toBeTruthy();
    expect(screen.getByText("daemon")).toBeTruthy();
    expect(screen.getByText("覆盖后代 1")).toBeTruthy();
    expect(
      screen.getByText("会话 ID external-alive-session-1"),
    ).toBeTruthy();
    expectReadOnlyActions();
  });
});
