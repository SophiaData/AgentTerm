/** True for Windows drive paths (C:\\...) and UNC paths (\\\\server\\share). */
function isWindowsPath(path: string): boolean {
  return /^[A-Za-z]:[\\/]/.test(path) || path.startsWith("\\\\");
}

/**
 * Quote a Windows path. Codex CLI strips one matching pair of quotes and then
 * treats drive / UNC paths literally (it skips POSIX shlex for them), but the
 * same token must also survive Microsoft argv parsing:
 *  - trailing separators are removed (a directory copied from Explorer often
 *    ends with `\`, which would escape the closing quote), except for a drive
 *    root where the remaining backslash is doubled;
 *  - backslashes before a quote are doubled and an embedded quote is escaped;
 *  - `$`, backtick and `%` stay expanded inside double quotes for PowerShell
 *    and cmd, so those paths use single quotes instead (Codex strips them the
 *    same way).
 */
function quoteWindowsPath(path: string): string {
  let normalized = path.replace(/\\+$/, "");
  if (normalized === "" || /^[A-Za-z]:$/.test(normalized)) {
    normalized += "\\";
  }
  if (/[$`%]/.test(normalized) && !normalized.includes("'")) {
    return `'${normalized}'`;
  }
  let escaped = "";
  let backslashes = 0;
  for (const character of normalized) {
    if (character === "\\") {
      backslashes += 1;
      continue;
    }
    if (character === '"') {
      escaped += "\\".repeat(backslashes * 2 + 1) + '"';
      backslashes = 0;
      continue;
    }
    escaped += "\\".repeat(backslashes) + character;
    backslashes = 0;
  }
  escaped += "\\".repeat(backslashes * 2);
  return `"${escaped}"`;
}

/**
 * Quote a filesystem path so a pasted list of paths reaches the CLI as one
 * argument each, even when the path contains spaces or shell metacharacters.
 */
export function quoteTerminalPath(path: string): string {
  if (!path) return "";
  if (isWindowsPath(path)) return quoteWindowsPath(path);
  return `'${path.replace(/'/g, `'\\''`)}'`;
}

export function quoteTerminalPaths(paths: string[]): string {
  return paths
    .filter((path) => path.length > 0)
    .map(quoteTerminalPath)
    .join(" ");
}
