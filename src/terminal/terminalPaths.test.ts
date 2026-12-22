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

  it("strips trailing separators from copied directories and doubles a drive root backslash", () => {
    expect(quoteTerminalPath("C:\\Users\\me\\My Shots\\")).toBe(
      '"C:\\Users\\me\\My Shots"',
    );
    expect(quoteTerminalPath("C:\\")).toBe('"C:\\\\"');
    expect(quoteTerminalPath("\\\\server\\share\\dir\\")).toBe(
      '"\\\\server\\share\\dir"',
    );
    expect(quoteTerminalPath("C:\\dir\\sub\\\\")).toBe('"C:\\dir\\sub"');
  });

  it("escapes embedded double quotes and backslashes before them", () => {
    expect(quoteTerminalPath('C:\\a"b\\x.png')).toBe('"C:\\a\\"b\\x.png"');
    expect(quoteTerminalPath('C:\\a\\\\"b')).toBe('"C:\\a\\\\\\\\\\"b"');
  });

  it("uses single quotes when a Windows path contains $, backtick or % expansion characters", () => {
    expect(quoteTerminalPath("C:\\Users\\me\\$HOME\\x.png")).toBe(
      "'C:\\Users\\me\\$HOME\\x.png'",
    );
    expect(quoteTerminalPath("C:\\a`b\\x.png")).toBe("'C:\\a`b\\x.png'");
    expect(quoteTerminalPath("C:\\100%\\x.png")).toBe("'C:\\100%\\x.png'");
  });

  it("keeps single-quote-containing Windows paths double quoted", () => {
    expect(quoteTerminalPath("C:\\O'Brien\\x.png")).toBe(
      '"C:\\O\'Brien\\x.png"',
    );
    expect(quoteTerminalPath("C:\\O'Brien\\$x.png")).toBe(
      '"C:\\O\'Brien\\$x.png"',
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
    expect(quoteTerminalPaths(["C:\\a b\\one.png", "", "C:\\two.png"])).toBe(
      '"C:\\a b\\one.png" "C:\\two.png"',
    );
    expect(quoteTerminalPaths([])).toBe("");
  });
});
