import { describe, expect, it } from "vitest";
import type { ActiveSession } from "../terminal/useLauncher";
import {
  MAX_MANUAL_HANDOFF_TEXT_BYTES,
  appendDraftText,
  buildManualHandoffText,
  manualHandoffSourceError,
  manualHandoffTargetError,
  manualHandoffTextError,
  sameWorkspacePath,
} from "./manualHandoff";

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

describe("manual session handoff", () => {
  it("normalizes Windows workspace paths while keeping POSIX paths case-sensitive", () => {
    expect(sameWorkspacePath("\\\\?\\E:\\Repo\\", "e:/repo")).toBe(true);
    expect(sameWorkspacePath("/work/repo/", "/work/repo")).toBe(true);
    expect(sameWorkspacePath("/work/repo", "/work/REPO")).toBe(false);
  });

  it("rejects a transfer unless both sessions are ready for a same-workspace draft", () => {
    const source = session("source");
    const target = session("target");

    expect(manualHandoffTargetError(source, source)).toContain("当前会话");
    expect(
      manualHandoffTargetError(source, target, { closingSource: true }),
    ).toContain("来源会话正在结束");
    expect(
      manualHandoffTargetError(source, target, { closingTarget: true }),
    ).toContain("目标会话正在结束");
  });

  it.each([
    {
      label: "跨项目",
      source: session("source"),
      target: session("target", {
        info: { projectPath: "E:\\Other" },
      }),
      expected: "同一项目或工作树",
    },
    {
      label: "来源已退出",
      source: session("source", {
        running: false,
        connectionPhase: "exited",
      }),
      target: session("target"),
      expected: "来源会话已结束",
    },
    {
      label: "来源状态未知",
      source: session("source", { statusUnknown: true }),
      target: session("target"),
      expected: "来源会话状态未知",
    },
    {
      label: "来源未就绪",
      source: session("source", { connectionPhase: "connecting" }),
      target: session("target"),
      expected: "来源会话尚未就绪",
    },
    {
      label: "目标已退出",
      source: session("source"),
      target: session("target", {
        running: false,
        connectionPhase: "exited",
      }),
      expected: "目标会话已结束",
    },
    {
      label: "目标状态未知",
      source: session("source"),
      target: session("target", { statusUnknown: true }),
      expected: "目标会话状态未知",
    },
    {
      label: "目标未就绪",
      source: session("source"),
      target: session("target", { connectionPhase: "connecting" }),
      expected: "目标会话尚未就绪",
    },
    {
      label: "目标没有受控草稿",
      source: session("source"),
      target: session("target", {
        info: { toolId: "codex", toolName: "Codex" },
      }),
      expected: "仅支持 ACP 对话会话",
    },
  ])("rejects $label", ({ source, target, expected }) => {
    expect(manualHandoffTargetError(source, target)).toContain(expected);
  });

  it("reports source readiness separately for toolbar and dialog gating", () => {
    expect(manualHandoffSourceError(session("source"))).toBeNull();
    expect(
      manualHandoffSourceError(
        session("source", { connectionPhase: "connecting" }),
      ),
    ).toBe("来源会话尚未就绪");
  });

  it("builds a self-contained preview without copying local paths or terminal output", () => {
    const source = session("source", {
      label: "排查来源",
      info: { toolId: "claude", toolName: "Claude Code" },
    });
    const target = session("target", { label: "接手目标" });
    const text = buildManualHandoffText(
      source,
      target,
      "  第一行\r\n第二行  ",
    );

    expect(text).toContain("来源会话：排查来源（Claude Code）");
    expect(text).toContain("目标会话：接手目标（DeepSeek Harness）");
    expect(text).toContain("第一行\n第二行");
    expect(text).toContain("请先核对以上内容再手动发送");
    expect(text).toContain("不包含来源会话的终端输出、凭据或原生上下文");
    expect(text).not.toContain("E:\\AgentTerm");
  });

  it("bounds the preview by UTF-8 bytes and rejects blank notes", () => {
    expect(manualHandoffTextError(" \n ")).toBe("请填写交接说明");
    expect(
      manualHandoffTextError("字".repeat(MAX_MANUAL_HANDOFF_TEXT_BYTES)),
    ).toContain("交接说明过长");
    expect(manualHandoffTextError("说明")).toBeNull();
  });

  it("appends to an existing draft without replacing it", () => {
    expect(appendDraftText("", "交接")).toBe("交接");
    expect(appendDraftText("已有草稿", "交接")).toBe("已有草稿\n\n交接");
    expect(appendDraftText("已有草稿\n", "交接")).toBe("已有草稿\n\n交接");
    expect(appendDraftText("已有草稿\n\n", "交接")).toBe(
      "已有草稿\n\n交接",
    );
  });
});
