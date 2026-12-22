import { describe, expect, it } from "vitest";
import { quoteTerminalPath, quoteTerminalPaths } from "./terminalPaths";

describe("terminal path quoting", () => {
  it("wraps Windows paths with spaces in double quotes", () => {
    expect(quoteTerminalPath("C:\\Users\\me\\My Shots\\shot 1.png")).toBe(
      '"C:\\Users\\me\\My Shots\\shot 1.png"',
    );
    expect(quoteTerminalPath("\\\\server\\share\\a b\\c.txt")).toBe(
      '"\\\\server\\share\\a b\\c.txt"',
    );
  });

  it("single-quotes POSIX paths and escapes embedded quotes", () => {
    expect(quoteTerminalPath("/Users/me/my shot.png")).toBe(
      "'/Users/me/my shot.png'",
    );
    expect(quoteTerminalPath("/tmp/it's here.png")).toBe(
      "'/tmp/it'\\''s here.png'",
    );
  });

  it("joins multiple paths with a single space and skips empty entries", () => {
    expect(
      quoteTerminalPaths(["C:\\a b\\one.png", "", "C:\\two.png"]),
    ).toBe('"C:\\a b\\one.png" "C:\\two.png"');
    expect(quoteTerminalPaths([])).toBe("");
  });
});
