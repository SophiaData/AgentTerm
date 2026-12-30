// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ActiveSession } from "../terminal/useLauncher";
import ManualHandoffDialog from "./ManualHandoffDialog";

type SessionOverrides = Partial<Omit<ActiveSession, "info">> & {
  info?: Partial<ActiveSession["info"]>;
};

function session(
  id: string,
  overrides: SessionOverrides = {},
): ActiveSession {
  return {
    info: {
      id,
      toolId: "dsh",
      toolName: "DeepSeek Harness",
      projectPath: "E:\\AgentTerm",
      ...overrides.info,
    },
    label: overrides.label ?? `会话 ${id}`,
    titleSource: overrides.titleSource ?? "default",
    running: overrides.running ?? true,
    statusUnknown: overrides.statusUnknown ?? false,
    connectionPhase: overrides.connectionPhase ?? "ready",
    exitReason: overrides.exitReason ?? null,
    closeError: overrides.closeError ?? null,
  };
}

afterEach(cleanup);

describe("ManualHandoffDialog", () => {
  it("requires an explicit target and note, previews the result, and confirms draft-only text", async () => {
    const source = session("source", {
      label: "排查来源",
      info: { toolId: "claude", toolName: "Claude Code" },
    });
    const target = session("target", { label: "接手目标" });
    const connecting = session("connecting", {
      label: "尚未就绪",
      connectionPhase: "connecting",
    });
    const terminal = session("terminal", {
      label: "终端目标",
      info: { toolId: "codex", toolName: "Codex" },
    });
    const crossProject = session("cross", {
      label: "跨项目目标",
      info: { projectPath: "E:\\Other" },
    });
    const onConfirm = vi.fn();
    const user = userEvent.setup();

    render(
      <ManualHandoffDialog
        source={source}
        sessions={[source, target, connecting, terminal, crossProject]}
        closingId={null}
        onCancel={vi.fn()}
        onConfirm={onConfirm}
      />,
    );

    expect(
      screen.getByRole("dialog", { name: "把任务交给已有会话" }),
    ).toBeTruthy();
    expect(
      screen.queryByRole("radio", { name: "交接目标：跨项目目标" }),
    ).toBeNull();
    const targetRadio = screen.getByRole("radio", {
      name: "交接目标：接手目标",
    }) as HTMLInputElement;
    const connectingRadio = screen.getByRole("radio", {
      name: "交接目标：尚未就绪",
    }) as HTMLInputElement;
    const terminalRadio = screen.getByRole("radio", {
      name: "交接目标：终端目标",
    }) as HTMLInputElement;
    const confirm = screen.getByRole("button", {
      name: "放入目标草稿",
    }) as HTMLButtonElement;

    expect(targetRadio.checked).toBe(false);
    expect(connectingRadio.disabled).toBe(true);
    expect(terminalRadio.disabled).toBe(true);
    expect(confirm.disabled).toBe(true);

    await user.click(targetRadio);
    await user.type(screen.getByLabelText("交接说明"), "继续核对发布清单");

    expect(confirm.disabled).toBe(false);
    const preview = screen.getByLabelText("交接预览").textContent ?? "";
    expect(preview).toContain("排查来源");
    expect(preview).toContain("接手目标");
    expect(preview).toContain("继续核对发布清单");
    expect(preview).toContain("请先核对以上内容再手动发送");
    expect(preview).not.toContain("E:\\AgentTerm");

    await user.click(confirm);
    expect(onConfirm).toHaveBeenCalledOnce();
    expect(onConfirm.mock.calls[0][0]).toBe("target");
    expect(onConfirm.mock.calls[0][1]).toBe(preview);
  });

  it("disables confirmation for blank notes and invalidates a selected target after it exits", async () => {
    const source = session("source");
    const target = session("target", { label: "接手目标" });
    const onConfirm = vi.fn();
    const user = userEvent.setup();
    const view = render(
      <ManualHandoffDialog
        source={source}
        sessions={[source, target]}
        closingId={null}
        onCancel={vi.fn()}
        onConfirm={onConfirm}
      />,
    );

    await user.click(
      screen.getByRole("radio", { name: "交接目标：接手目标" }),
    );
    expect(
      (
        screen.getByRole("button", {
          name: "放入目标草稿",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(true);

    view.rerender(
      <ManualHandoffDialog
        source={source}
        sessions={[
          source,
          { ...target, running: false, connectionPhase: "exited" },
        ]}
        closingId={null}
        onCancel={vi.fn()}
        onConfirm={onConfirm}
      />,
    );
    const exitedRadio = screen.getByRole("radio", {
      name: "交接目标：接手目标",
    }) as HTMLInputElement;
    expect(exitedRadio.disabled).toBe(true);
    expect(screen.queryByLabelText("交接预览")).toBeNull();
    expect(
      (
        screen.getByRole("button", {
          name: "放入目标草稿",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(true);
  });

  it("shows a clear empty state and supports Escape cancellation", () => {
    const source = session("source");
    const otherProject = session("other", {
      info: { projectPath: "E:\\Other" },
    });
    const onCancel = vi.fn();
    render(
      <ManualHandoffDialog
        source={source}
        sessions={[source, otherProject]}
        closingId={null}
        onCancel={onCancel}
        onConfirm={vi.fn()}
      />,
    );

    expect(
      screen.getByText(/当前没有其他同项目或同工作树的已打开会话/),
    ).toBeTruthy();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(onCancel).toHaveBeenCalledOnce();
  });
});
