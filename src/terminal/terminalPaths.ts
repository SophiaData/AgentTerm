/**
 * Quote a filesystem path so a pasted list of paths reaches the CLI as one
 * argument each, even when the path contains spaces or shell metacharacters.
 */
export function quoteTerminalPath(path: string): string {
  if (!path) return "";
  if (/^[A-Za-z]:[\\/]/.test(path) || path.startsWith("\\\\")) {
    return `"${path.replace(/"/g, '\\"')}"`;
  }
  return `'${path.replace(/'/g, `'\\''`)}'`;
}

export function quoteTerminalPaths(paths: string[]): string {
  return paths
    .filter((path) => path.length > 0)
    .map(quoteTerminalPath)
    .join(" ");
}
