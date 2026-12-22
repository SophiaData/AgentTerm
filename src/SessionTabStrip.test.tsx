// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { displayPath } from "./projects/displayPath";
import SessionTabStrip from "./SessionTabStrip";
import type { ActiveSession } from "./terminal/useLauncher";
import type { SessionActivity } from "./terminal/useSessionActivity";

afterEach(cleanup);

function makeSession(
  id: string,
  overrides: Partial<ActiveSession> & { label?: string } = {},
): ActiveSession {
  return {
    info: {
      id,
      toolId: "codex",
      toolName: "Codex",
      projectPath: "E:\\AgentTerm",
    },
    label: overrides.label ?? `Codex · ${id}`,
    titleSource: "default",
    running: true,
    statusUnknown: false,
    exitReason: null,
    closeError: null,
    ...overrides,
  };
}

type Props = Parameters<typeof SessionTabStrip>[0];

function makeProps(overrides: Partial<Props> = {}): Props {
  return {
    sessions: [makeSession("s-1"), makeSession("s-2")],
    activeId: "s-1",
    sessionActivities: {},
    launcherStarting: false,
    onSelectSession: vi.fn(),
    onRequestClose: vi.fn(),
    onShowLauncher: vi.fn(),
    ...overrides,
  };
}

describe("SessionTabStrip", () => {
  it("renders the tab list with the selected tab and its wiring", () => {
    const onSelectSession = vi.fn();
    render(<SessionTabStrip {...makeProps({ onSelectSession })} />);
    expect(screen.getByRole("tablist", { name: "已打开的会话" })).toBeTruthy();
    const tabs = screen.getAllByRole("tab") as HTMLButtonElement[];
    expect(tabs).toHaveLength(2);
    expect(tabs[0].id).toBe("tab-s-1");
    expect(tabs[0].getAttribute("aria-controls")).toBe("pane-s-1");
    expect(tabs[0].getAttribute("aria-selected")).toBe("true");
    expect(tabs[1].getAttribute("aria-selected")).toBe("false");
    expect(tabs[0].tabIndex).toBe(0);
    expect(tabs[1].tabIndex).toBe(-1);
    expect(tabs[0].getAttribute("title")).toBe(displayPath("E:\\AgentTerm"));
    expect(tabs[0].textContent).toContain("Codex");
    expect(tabs[0].textContent).toContain("Codex · s-1");
    fireEvent.click(tabs[1]);
    expect(onSelectSession).toHaveBeenCalledWith(makeSession("s-2"));
  });

  it("makes the first tab tabbable when no session is active", () => {
    render(<SessionTabStrip {...makeProps({ activeId: null })} />);
    const tabs = screen.getAllByRole("tab") as HTMLButtonElement[];
    expect(tabs[0].tabIndex).toBe(0);
    expect(tabs[1].tabIndex).toBe(-1);
    expect(tabs[0].getAttribute("aria-selected")).toBe("false");
  });

  it("closes a tab from its close button or Cmd/Ctrl+W, never from bare Backspace", () => {
    const onRequestClose = vi.fn();
    render(<SessionTabStrip {...makeProps({ onRequestClose })} />);
    const tabs = screen.getAllByRole("tab");
    fireEvent.click(screen.getByRole("button", { name: "关闭 Codex · s-2" }));
    expect(onRequestClose).toHaveBeenCalledWith(makeSession("s-2"));
    onRequestClose.mockClear();
    const backspaceEvent = new KeyboardEvent("keydown", {
      key: "Backspace",
      bubbles: true,
      cancelable: true,
    });
    tabs[1].dispatchEvent(backspaceEvent);
    expect(backspaceEvent.defaultPrevented).toBe(false);
    expect(onRequestClose).not.toHaveBeenCalled();
    const closeEvent = new KeyboardEvent("keydown", {
      key: "w",
      ctrlKey: true,
      bubbles: true,
      cancelable: true,
    });
    tabs[0].dispatchEvent(closeEvent);
    expect(closeEvent.defaultPrevented).toBe(true);
    expect(onRequestClose).toHaveBeenCalledWith(makeSession("s-1"));
    onRequestClose.mockClear();
    const commandEvent = new KeyboardEvent("keydown", {
      key: "W",
      metaKey: true,
      bubbles: true,
      cancelable: true,
    });
    tabs[1].dispatchEvent(commandEvent);
    expect(onRequestClose).toHaveBeenCalledWith(makeSession("s-2"));
  });

  it("moves focus with ArrowRight/ArrowLeft/Home/End and wraps around", () => {
    render(<SessionTabStrip {...makeProps()} />);
    const tabs = screen.getAllByRole("tab") as HTMLButtonElement[];
    tabs[0].focus();
    fireEvent.keyDown(tabs[0], { key: "ArrowRight" });
    expect(document.activeElement).toBe(tabs[1]);
    fireEvent.keyDown(tabs[1], { key: "ArrowRight" });
    expect(document.activeElement).toBe(tabs[0]);
    fireEvent.keyDown(tabs[0], { key: "ArrowLeft" });
    expect(document.activeElement).toBe(tabs[1]);
    fireEvent.keyDown(tabs[1], { key: "Home" });
    expect(document.activeElement).toBe(tabs[0]);
    fireEvent.keyDown(tabs[0], { key: "End" });
    expect(document.activeElement).toBe(tabs[1]);
  });

  it("ignores unrelated keys without preventing their default action", () => {
    render(<SessionTabStrip {...makeProps()} />);
    const tabs = screen.getAllByRole("tab") as HTMLButtonElement[];
    tabs[0].focus();
    const event = new KeyboardEvent("keydown", {
      key: "a",
      bubbles: true,
      cancelable: true,
    });
    tabs[0].dispatchEvent(event);
    expect(event.defaultPrevented).toBe(false);
    expect(document.activeElement).toBe(tabs[0]);
  });

  it("marks only a running, known, working session as working", () => {
    const sessions = [
      makeSession("s-1"),
      makeSession("s-2"),
      makeSession("s-3"),
    ];
    const sessionActivities: Record<string, SessionActivity> = {
      "s-1": "working",
      "s-2": "working",
      "s-3": "idle",
    };
    render(
      <SessionTabStrip
        {...makeProps({
          sessions: [
            sessions[0],
            { ...sessions[1], statusUnknown: true },
            { ...sessions[2], running: false },
          ],
          sessionActivities,
        })}
      />,
    );
    const tabs = screen.getAllByRole("tab") as HTMLButtonElement[];
    expect(tabs[0].className).toBe("workspace-tab is-working");
    expect(tabs[0].textContent).toContain("输出中");
    expect(tabs[1].className).toBe("workspace-tab");
    expect(tabs[1].querySelector(".session-dot.is-unknown")).toBeTruthy();
    expect(tabs[1].textContent).not.toContain("输出中");
    expect(tabs[2].className).toBe("workspace-tab");
    expect(tabs[2].querySelector(".session-dot.is-running")).toBeNull();
  });

  it("opens a new session from the add button unless the launcher is starting", () => {
    const onShowLauncher = vi.fn();
    const view = render(<SessionTabStrip {...makeProps({ onShowLauncher })} />);
    const add = screen.getByRole("button", {
      name: "新建会话",
    }) as HTMLButtonElement;
    expect(add.disabled).toBe(false);
    fireEvent.click(add);
    expect(onShowLauncher).toHaveBeenCalledTimes(1);
    view.rerender(
      <SessionTabStrip
        {...makeProps({ onShowLauncher, launcherStarting: true })}
      />,
    );
    expect(
      (screen.getByRole("button", { name: "新建会话" }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
  });
});
