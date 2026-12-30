import { describe, expect, it } from "vitest";
import {
  normalizeSessionModel,
  supportsSessionModel,
} from "./sessionModel";

describe("session model validation", () => {
  it("keeps empty input as the CLI default", () => {
    expect(normalizeSessionModel("")).toEqual({ ok: true, model: null });
    expect(normalizeSessionModel("   ")).toEqual({ ok: true, model: null });
    expect(normalizeSessionModel("  sonnet  ")).toEqual({
      ok: true,
      model: "sonnet",
    });
  });

  it("accepts aliases and custom proxy model IDs", () => {
    for (const model of [
      "sonnet",
      "opus",
      "claude-sonnet-4-5-20250929",
      "openrouter/anthropic/claude-sonnet-4",
      "us.anthropic.claude-sonnet-4-20250514-v1:0",
      "custom@proxy",
      "claude-sonnet-4[1m]",
    ]) {
      expect(normalizeSessionModel(model)).toEqual({ ok: true, model });
    }
  });

  it("rejects unsafe model IDs", () => {
    for (const model of [
      "-m",
      "/model",
      "two words",
      "bad\tmodel",
      "bad\nmodel",
      "bad\u0000model",
      "bad\u007fmodel",
      "bad&whoami",
      "bad|calc",
      "bad<file",
      "bad>file",
      "bad^escape",
      "bad%PATH%",
      "bad!value",
      'bad"quote',
      "bad(paren)",
      "bad;semi",
      "bad,comma",
      "bad=equals",
      "bad`tick",
      "bad$env",
      "bad'single",
      "bad\\path",
      "bad*glob",
      "bad?glob",
    ]) {
      expect(normalizeSessionModel(model).ok, model).toBe(false);
    }
  });

  it("bounds the model ID length", () => {
    expect(normalizeSessionModel("a".repeat(128)).ok).toBe(true);
    expect(normalizeSessionModel("a".repeat(129))).toEqual({
      ok: false,
      error: "模型 ID 最多 128 个字符",
    });
  });

  it("limits overrides to Claude Code and Codex", () => {
    expect(supportsSessionModel("claude")).toBe(true);
    expect(supportsSessionModel("codex")).toBe(true);
    expect(supportsSessionModel("agy")).toBe(false);
    expect(supportsSessionModel("dsh")).toBe(false);
  });
});
