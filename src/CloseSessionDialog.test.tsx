// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import CloseSessionDialog from "./CloseSessionDialog";
import type { ActiveSession } from "./terminal/useLauncher";

afterEach(cleanup);

const session: ActiveSession = {
  info: {
    id: "s-1",
    toolId: "codex",
    toolName: "Codex",
    projectPath: "E:\\AgentTerm",
  },
  label: "Codex · 登录修复",
  titleSource: "manual",
  running: true,
  statusUnknown: false,
  exitReason: null,
  closeError: null,
};

type Props = Parameters<typeof CloseSessionDialog>[0];

function makeProps(overrides: Partial<Props> = {}): Props {
  return {
    session,
    launcherBusy: false,
    onContinue: vi.fn(),
    onConfirm: vi.fn(),
    ...overrides,
  };
}

describe("CloseSessionDialog", () => {
  it("renders a modal alert dialog for a running session", () => {
    render(<CloseSessionDialog {...makeProps()} />);
    const dialog = screen.getByRole("alertdialog", {
      name: "确认结束运行中的会话",
    });
    expect(dialog.getAttribute("aria-modal")).toBe("true");
    expect(dialog.textContent).toContain("“Codex · 登录修复”仍在运行。");
    expect(dialog.textContent).toContain("结束会停止这个 CLI");
    expect(screen.getByRole("button", { name: "继续使用" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "确认结束" })).toBeTruthy();
  });

  it("focuses the continue button when it opens", () => {
    render(<CloseSessionDialog {...makeProps()} />);
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "继续使用" }),
    );
  });

  it("explains that the session keeps running with an unknown status", () => {
    render(
      <CloseSessionDialog
        {...makeProps({ session: { ...session, statusUnknown: true } })}
      />,
    );
    const dialog = screen.getByRole("alertdialog");
    expect(dialog.textContent).toContain(
      "“Codex · 登录修复”仍在后台运行，当前连接状态未知。",
    );
    expect(dialog.textContent).not.toContain("仍在运行");
  });

  it("reports continue and confirm without closing the dialog itself", () => {
    const onContinue = vi.fn();
    const onConfirm = vi.fn();
    render(<CloseSessionDialog {...makeProps({ onContinue, onConfirm })} />);
    fireEvent.click(screen.getByRole("button", { name: "继续使用" }));
    expect(onContinue).toHaveBeenCalledTimes(1);
    expect(onConfirm).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "确认结束" }));
    expect(onConfirm).toHaveBeenCalledTimes(1);
    expect(onContinue).toHaveBeenCalledTimes(1);
  });

  it("disables both actions while the launcher is busy", () => {
    const onContinue = vi.fn();
    const onConfirm = vi.fn();
    render(
      <CloseSessionDialog
        {...makeProps({ launcherBusy: true, onContinue, onConfirm })}
      />,
    );
    const keep = screen.getByRole("button", {
      name: "继续使用",
    }) as HTMLButtonElement;
    const end = screen.getByRole("button", {
      name: "确认结束",
    }) as HTMLButtonElement;
    expect(keep.disabled).toBe(true);
    expect(end.disabled).toBe(true);
    fireEvent.click(keep);
    fireEvent.click(end);
    expect(onContinue).not.toHaveBeenCalled();
    expect(onConfirm).not.toHaveBeenCalled();
  });
});
