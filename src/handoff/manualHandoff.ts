import { isAcpTool } from "../acp/types";
import { displayPath } from "../projects/displayPath";
import type { ActiveSession } from "../terminal/useLauncher";

export const MAX_MANUAL_HANDOFF_TEXT_BYTES = 32 * 1024;

export type ManualHandoffDraftRequest = {
  id: string;
  sourceSessionId: string;
  sourceProjectPath: string;
  targetSessionId: string;
  targetProjectPath: string;
  text: string;
  validate?: () => boolean;
  complete: (inserted: boolean) => void;
};

type TargetOptions = {
  closingSource?: boolean;
  closingTarget?: boolean;
};

function workspaceKey(path: string): string {
  const normalized = displayPath(path).replace(/[\\/]+$/, "");
  const portable = normalized.replaceAll("\\", "/");
  const windowsPath = /^[A-Za-z]:\//.test(portable) || portable.startsWith("//");
  return windowsPath ? portable.toLowerCase() : portable;
}

export function sameWorkspacePath(a: string, b: string): boolean {
  return workspaceKey(a) === workspaceKey(b);
}

export function sameWorkspace(
  source: ActiveSession,
  target: ActiveSession,
): boolean {
  return sameWorkspacePath(source.info.projectPath, target.info.projectPath);
}

export function manualHandoffSourceError(
  source: ActiveSession,
  options: Pick<TargetOptions, "closingSource"> = {},
): string | null {
  if (options.closingSource) {
    return "来源会话正在结束";
  }
  if (!source.running) {
    return "来源会话已结束";
  }
  if (source.statusUnknown) {
    return "来源会话状态未知";
  }
  if (source.connectionPhase !== "ready") {
    return "来源会话尚未就绪";
  }
  return null;
}

export function manualHandoffTargetError(
  source: ActiveSession,
  target: ActiveSession,
  options: TargetOptions = {},
): string | null {
  if (source.info.id === target.info.id) {
    return "不能把任务交给当前会话";
  }
  if (!sameWorkspace(source, target)) {
    return "目标与来源不在同一项目或工作树";
  }
  const sourceError = manualHandoffSourceError(source, options);
  if (sourceError) return sourceError;
  if (options.closingTarget) {
    return "目标会话正在结束";
  }
  if (!target.running) {
    return "目标会话已结束";
  }
  if (target.statusUnknown) {
    return "目标会话状态未知";
  }
  if (target.connectionPhase !== "ready") {
    return "目标会话尚未就绪";
  }
  if (!isAcpTool(target.info.toolId)) {
    return "目标会话没有受控可编辑草稿（仅支持 ACP 对话会话）";
  }
  return null;
}

export function buildManualHandoffText(
  source: ActiveSession,
  target: ActiveSession,
  note: string,
): string {
  const normalizedNote = note.replace(/\r\n?/g, "\n").trim();
  return [
    "【手动会话任务交接】",
    `来源会话：${source.label}（${source.info.toolName}）`,
    `目标会话：${target.label}（${target.info.toolName}）`,
    "",
    "交接说明：",
    normalizedNote,
    "",
    "请先核对以上内容再手动发送。本交接由用户填写，不包含来源会话的终端输出、凭据或原生上下文，也不表示来源任务已完成。",
  ].join("\n");
}

export function manualHandoffTextError(text: string): string | null {
  if (!text.trim()) return "请填写交接说明";
  if (
    new TextEncoder().encode(text).length > MAX_MANUAL_HANDOFF_TEXT_BYTES
  ) {
    return "交接说明过长，请精简后再预览";
  }
  return null;
}

export function appendDraftText(existing: string, insertion: string): string {
  if (!existing) return insertion;
  const separator = existing.endsWith("\n\n")
    ? ""
    : existing.endsWith("\n")
      ? "\n"
      : "\n\n";
  return `${existing}${separator}${insertion}`;
}
