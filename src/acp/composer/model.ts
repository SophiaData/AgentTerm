import type { ReactNode } from "react";
import type { AcpCommandSpec, AcpImageAttachment, AcpPhase } from "../types";
import type { FileReferenceRequest } from "../../files/ProjectFiles";
import type { ManualHandoffDraftRequest } from "../../handoff/manualHandoff";

export const ALLOWED_IMAGE_MIMES = new Set([
  "image/png",
  "image/jpeg",
  "image/webp",
  "image/gif",
]);
export const MAX_PENDING_IMAGES = 4;
export const MAX_IMAGE_BYTES = 6 * 1024 * 1024;
export const AT_SEARCH_DEBOUNCE_MS = 100;

export type PendingImage = AcpImageAttachment & {
  id: string;
  previewUrl: string;
  reading: boolean;
};

export type AtMentionMatch = {
  query: string;
  start: number;
  end: number;
};

export type SlashItem = {
  name: string;
  description: string;
  inputHint?: string | null;
  local?: "model" | "stop" | "copy" | "clear";
};

export const BUILTIN_SLASH_COMMANDS: SlashItem[] = [
  { name: "model", description: "切换模型或思考强度", local: "model" },
  { name: "stop", description: "停止当前正在执行的轮次", local: "stop" },
  { name: "copy", description: "复制最近一条助手回复", local: "copy" },
  { name: "clear", description: "清空输入框、附件与提示", local: "clear" },
];

export function detectAtMention(
  text: string,
  caret: number,
): AtMentionMatch | null {
  const before = text.slice(0, caret);
  const match = before.match(/(?:^|\s)@([^\s@]{0,80})$/);
  if (!match) return null;
  const query = match[1] ?? "";
  const atIndex = before.lastIndexOf("@");
  if (atIndex < 0) return null;
  return { query, start: atIndex, end: caret };
}

export function readImageDataUrl(
  file: File,
  reader: FileReader,
): Promise<{
  mimeType: string;
  data: string;
  previewUrl: string;
}> {
  return new Promise((resolve, reject) => {
    reader.onload = () => {
      const result = typeof reader.result === "string" ? reader.result : "";
      const comma = result.indexOf(",");
      if (comma < 0 || !result.slice(comma + 1).trim()) {
        reject(new Error("无法读取图片内容"));
        return;
      }
      const data = result.slice(comma + 1).replace(/\s+/g, "");
      resolve({ mimeType: file.type, data, previewUrl: result });
    };
    reader.onerror = () => reject(new Error("读取图片文件失败"));
    reader.onabort = () => reject(new Error("图片读取已取消"));
    reader.readAsDataURL(file);
  });
}

export function buildSlashItems(
  slashMatch: RegExpMatchArray | null,
  availableCommands: AcpCommandSpec[],
): SlashItem[] {
  if (!slashMatch) return [];
  const query = slashMatch[1].toLowerCase();
  const merged: SlashItem[] = [...BUILTIN_SLASH_COMMANDS];
  const seen = new Set(merged.map((c) => c.name));
  for (const cmd of availableCommands) {
    if (!seen.has(cmd.name)) {
      seen.add(cmd.name);
      merged.push({
        name: cmd.name,
        description: cmd.description,
        inputHint: cmd.inputHint,
      });
    }
  }
  return merged.filter((item) => item.name.toLowerCase().includes(query));
}

export type AcpComposerProps = {
  sessionId: string;
  projectPath?: string;
  phase: AcpPhase;
  running: boolean;
  busy: boolean;
  modelBusy: boolean;
  visible: boolean;
  focused: boolean;
  focusRequest: number;
  availableCommands: AcpCommandSpec[];
  lastAssistantText: string | null;
  footerLeft?: ReactNode;
  stopping?: boolean;
  stopUnconfirmed?: boolean;
  onSendPrompt: (
    text: string,
    images: AcpImageAttachment[],
  ) => Promise<boolean>;
  onCancelTurn: () => Promise<void>;
  onFocusConfig: () => void;
  onActionError: (message: string | null) => void;
  fileReference?: FileReferenceRequest;
  handoffDraft?: ManualHandoffDraftRequest;
};
