export const SESSION_MODEL_MAX_CHARS = 128;

const FORBIDDEN_MODEL_CHARS = new Set([
  "&",
  "|",
  "<",
  ">",
  "^",
  "%",
  "!",
  '"',
  "(",
  ")",
  ";",
  ",",
  "=",
  "`",
  "$",
  "'",
  "\\",
  "*",
  "?",
]);

export type SessionModelValidation =
  | { ok: true; model: string | null }
  | { ok: false; error: string };

export function supportsSessionModel(toolId: string): boolean {
  return toolId === "claude" || toolId === "codex";
}

export function normalizeSessionModel(raw: string): SessionModelValidation {
  for (const ch of raw) {
    const code = ch.codePointAt(0) ?? 0;
    if (code < 0x20 || (code >= 0x7f && code <= 0x9f)) {
      return { ok: false, error: "模型 ID 不能包含控制字符或换行" };
    }
  }
  const value = raw.trim();
  if (!value) return { ok: true, model: null };
  if (value.startsWith("-") || value.startsWith("/")) {
    return {
      ok: false,
      error: "模型 ID 不能以 - 或 / 开头，避免被当作命令行开关",
    };
  }
  if (/\s/u.test(value)) {
    return { ok: false, error: "模型 ID 不能包含空白或控制字符" };
  }
  for (const ch of value) {
    if (FORBIDDEN_MODEL_CHARS.has(ch)) {
      return { ok: false, error: "模型 ID 不能包含命令行特殊字符" };
    }
  }
  if (Array.from(value).length > SESSION_MODEL_MAX_CHARS) {
    return {
      ok: false,
      error: `模型 ID 最多 ${SESSION_MODEL_MAX_CHARS} 个字符`,
    };
  }
  return { ok: true, model: value };
}
