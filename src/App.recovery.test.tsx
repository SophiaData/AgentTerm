// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";
import * as projectsModule from "./projects/useProjects";
import * as toolsModule from "./tools/useTools";
import * as launcherModule from "./terminal/useLauncher";
import * as historyModule from "./terminal/useSessionHistory";
import * as recoveryModule from "./updates/useUpdateRecovery";
import type { RecoverableSession } from "./updates/types";

vi.mock("./files/ProjectFiles", () => ({ default: () => null }));
vi.mock("./terminal/SessionWorkspace", () => ({ default: () => null }));

const project = { id: "project", name: "Demo", path: "E:\\Demo" };
const cliId = "01234567-89ab-4cde-8123-456789abcdef";
const missing = (id: string): RecoverableSession => ({
  id,
  toolId: "codex",
  toolName: "Codex",
  projectPath: project.path,
  title: `未确认对话 ${id}`,
});
const exact: RecoverableSession = {
  ...missing("exact"),
  title: "可接续对话",
  cliSessionId: cliId,
};

function fixture(
  sessions: RecoverableSession[],
  startImpl: () => Promise<string | null> = async () => "session-new",
) {
  vi.spyOn(projectsModule, "useProjects").mockReturnValue({
    projects: [project],
    busy: false,
    loading: false,
    error: null,
    pendingRemoval: null,
    add: vi.fn(),
    requestRemove: vi.fn(),
    cancelRemove: vi.fn(),
    confirmRemove: vi.fn(),
    refresh: vi.fn(),
  });
  vi.spyOn(toolsModule, "useTools").mockReturnValue({
    tools: [
      {
        id: "codex",
        name: "Codex",
        state: { kind: "installed", path: "codex.exe", version: null },
      },
    ],
    loading: false,
    error: null,
    refresh: vi.fn(),
  });
  const store = launcherModule.createSessionStore(vi.fn());
  const start = vi.fn(startImpl);
  vi.spyOn(launcherModule, "useLauncher").mockReturnValue({
    ...store,
    ...store.getSnapshot(),
    session: null,
    busy: false,
    start,
  });
  vi.spyOn(historyModule, "useSessionHistory").mockReturnValue({
    records: [],
    loading: false,
    error: null,
    reload: vi.fn(),
  });
  const consumeSession = vi.fn().mockResolvedValue(undefined);
  vi.spyOn(recoveryModule, "useUpdateRecovery").mockReturnValue({
    recovery: { createdAtMs: 1, sessions, hadActiveDispatch: false },
    loading: false,
    error: null,
    reload: vi.fn(),
    consumeSession,
    dismiss: vi.fn(),
  });
  render(<App />);
  return { start, consumeSession };
}

beforeEach(() => {
  window.localStorage.clear();
  vi.stubGlobal(
    "matchMedia",
    vi.fn(() => ({
      matches: false,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    })),
  );
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const bulkButton = () =>
  screen.getByRole("button", { name: /全部恢复并继续|恢复可接续会话/ });
const rowFor = (title: string) =>
  within(screen.getByText(title).closest("li")!);

describe("exact update conversation recovery", () => {
  it.each([undefined, null, "", "   "])(
    "disables unknown recovery but allows a fresh terminal: %s",
    async (cliSessionId) => {
      const record = { ...missing("unknown"), cliSessionId };
      const { start, consumeSession } = fixture([record]);
      expect((bulkButton() as HTMLButtonElement).disabled).toBe(true);
      const row = rowFor(record.title!);
      expect(
        (row.getByRole("button", { name: "恢复并继续" }) as HTMLButtonElement)
          .disabled,
      ).toBe(true);
      expect(row.getByText(/无法确认原对话/)).toBeTruthy();
      fireEvent.click(row.getByRole("button", { name: "恢复并继续" }));
      expect(start).not.toHaveBeenCalled();
      expect(consumeSession).not.toHaveBeenCalled();

      fireEvent.click(row.getByRole("button", { name: "新开终端" }));
      await waitFor(() =>
        expect(consumeSession).toHaveBeenCalledExactlyOnceWith(record.id),
      );
      expect(start).toHaveBeenCalledExactlyOnceWith(
        project,
        expect.objectContaining({ id: "codex" }),
        {
          resume: false,
          cliSessionId: undefined,
          title: undefined,
        },
      );
    },
  );

  it("bulk recovery skips all unidentified conversations in the same project", async () => {
    const records = [
      missing("one"),
      exact,
      missing("two"),
      ...[null, "", "   "].map((cliSessionId, index) => ({
        ...missing(`blank-${index}`),
        cliSessionId,
      })),
    ];
    const { start, consumeSession } = fixture(records);
    await waitFor(() => expect(consumeSession).toHaveBeenCalledWith(exact.id));
    await waitFor(() => expect(screen.queryByText("正在恢复…")).toBeNull());
    expect(start).toHaveBeenCalledExactlyOnceWith(
      project,
      expect.objectContaining({ id: "codex" }),
      {
        resume: true,
        cliSessionId: cliId,
        title: exact.title,
      },
    );
    expect(consumeSession).toHaveBeenCalledExactlyOnceWith(exact.id);
    for (const record of records.filter((item) => item !== exact)) {
      expect(screen.getByText(record.title!)).toBeTruthy();
    }
  });

  it("keeps the exact recovery record when launch fails", async () => {
    const { start, consumeSession } = fixture([exact], async () => null);
    await waitFor(() => expect(start).toHaveBeenCalledOnce());
    expect(consumeSession).not.toHaveBeenCalled();
    expect(screen.getByText(exact.title!)).toBeTruthy();

    fireEvent.click(
      rowFor(exact.title!).getByRole("button", { name: "恢复并继续" }),
    );
    await waitFor(() => expect(start).toHaveBeenCalledTimes(2));
    expect(consumeSession).not.toHaveBeenCalled();
    expect(screen.getByText(exact.title!)).toBeTruthy();
  });
});
