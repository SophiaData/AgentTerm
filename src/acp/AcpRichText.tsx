import {
  Fragment,
  memo,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";

type Segment =
  | { type: "text"; content: string }
  | { type: "code"; lang: string; content: string; copyText: string };

function splitCodeFences(source: string): Segment[] {
  const segments: Segment[] = [];
  const lines = source.match(/[^\r\n]*(?:\r\n|\r|\n|$)/g) ?? [];
  let mode: "text" | "code" = "text";
  let fenceLang = "";
  let buffer: string[] = [];
  let rawCode: string[] = [];

  const flush = () => {
    if (mode === "code") {
      segments.push({
        type: "code",
        lang: fenceLang,
        content: buffer.join("\n"),
        copyText: rawCode.join(""),
      });
    } else if (buffer.length > 0) {
      const joined = buffer.join("\n");
      if (joined.length > 0) {
        segments.push({ type: "text", content: joined });
      }
    }
    buffer = [];
    rawCode = [];
  };

  for (const rawLine of lines) {
    if (!rawLine) continue;
    const line = rawLine.replace(/(?:\r\n|\r|\n)$/, "");
    if (mode === "text") {
      const open = line.match(/^```([A-Za-z0-9_+-]*)\s*$/);
      if (open) {
        flush();
        mode = "code";
        fenceLang = open[1] ?? "";
        continue;
      }
      buffer.push(line);
    } else {
      if (/^```\s*$/.test(line)) {
        flush();
        mode = "text";
        fenceLang = "";
        continue;
      }
      buffer.push(line);
      rawCode.push(rawLine);
    }
  }
  flush();
  return segments;
}

type TableAlign = "left" | "center" | "right";

function isSafeLinkHref(rawUrl: string): boolean {
  return /^(?:https?:\/\/|mailto:)/i.test(rawUrl.trim());
}

function renderInline(text: string): ReactNode[] {
  const nodes: ReactNode[] = [];
  const tokenRegex =
    /(`[^`\n]+`|\[[^\]\n]+\]\((?:[^()\s\n]|\([^()\s\n]*\))+\)|\*\*[^*\n]+\*\*|~~[^~\n]+~~|\*[^\s*\n](?:[^*\n]*[^\s*\n])?\*)/g;
  let lastIndex = 0;
  let key = 0;
  for (const match of text.matchAll(tokenRegex)) {
    const start = match.index ?? 0;
    if (start > lastIndex) {
      nodes.push(text.slice(lastIndex, start));
    }
    const token = match[0];
    if (token.startsWith("`") && token.endsWith("`")) {
      nodes.push(
        <code key={`ic-${key++}`} className="acp-inline-code">
          {token.slice(1, -1)}
        </code>,
      );
    } else if (token.startsWith("[")) {
      const linkMatch = token.match(
        /^\[([^\]\n]+)\]\(((?:[^()\s\n]|\([^()\s\n]*\))+)\)$/,
      );
      const href = linkMatch?.[2].trim() ?? "";
      if (linkMatch && isSafeLinkHref(href)) {
        nodes.push(
          <a
            key={`lk-${key++}`}
            className="acp-rich-link"
            href={href}
            target="_blank"
            rel="noopener noreferrer"
            referrerPolicy="no-referrer"
            title={href}
          >
            {linkMatch[1]}
          </a>,
        );
      } else if (linkMatch) {
        nodes.push(
          <span key={`lk-${key++}`} className="acp-rich-file-ref" title={href}>
            {linkMatch[1]}
          </span>,
        );
      } else {
        nodes.push(token);
      }
    } else if (token.startsWith("**") && token.endsWith("**")) {
      nodes.push(<strong key={`b-${key++}`}>{token.slice(2, -2)}</strong>);
    } else if (token.startsWith("~~") && token.endsWith("~~")) {
      nodes.push(<del key={`d-${key++}`}>{token.slice(2, -2)}</del>);
    } else if (token.startsWith("*") && token.endsWith("*")) {
      nodes.push(<em key={`em-${key++}`}>{token.slice(1, -1)}</em>);
    }
    lastIndex = start + token.length;
  }
  if (lastIndex < text.length) {
    nodes.push(text.slice(lastIndex));
  }
  return nodes;
}

function splitTableCells(line: string): string[] {
  let trimmed = line.trim();
  if (trimmed.startsWith("|")) trimmed = trimmed.slice(1);
  if (trimmed.endsWith("|")) trimmed = trimmed.slice(0, -1);

  const cells: string[] = [];
  let current = "";
  let inCode = false;
  for (let i = 0; i < trimmed.length; i += 1) {
    const ch = trimmed[i];
    if (ch === "\\" && i + 1 < trimmed.length && trimmed[i + 1] === "|") {
      current += "|";
      i += 1;
      continue;
    }
    if (ch === "`") {
      inCode = !inCode;
      current += ch;
      continue;
    }
    if (ch === "|" && !inCode) {
      cells.push(current.trim());
      current = "";
      continue;
    }
    current += ch;
  }
  cells.push(current.trim());
  return cells;
}

function parseTableSeparator(line: string): TableAlign[] | null {
  if (!line.includes("|")) return null;
  const cells = splitTableCells(line);
  if (cells.length === 0) return null;
  const aligns: TableAlign[] = [];
  for (const cell of cells) {
    if (!/^:?-{1,}:?$/.test(cell)) return null;
    if (cell.startsWith(":") && cell.endsWith(":")) aligns.push("center");
    else if (cell.endsWith(":")) aligns.push("right");
    else aligns.push("left");
  }
  return aligns;
}

function renderListItem(item: string): ReactNode {
  const trimmed = item.trim();
  const taskMatch = trimmed.match(/^\[([ xX])\]\s+([\s\S]*)$/);
  if (!taskMatch) return renderInline(item);
  const checked = taskMatch[1].toLowerCase() === "x";
  return (
    <span className={`acp-rich-task${checked ? " is-checked" : ""}`}>
      <span
        className="acp-rich-task-box"
        role="checkbox"
        aria-checked={checked}
        aria-label={checked ? "已完成" : "未完成"}
      >
        {checked ? "✓" : ""}
      </span>
      <span>{renderInline(taskMatch[2])}</span>
    </span>
  );
}

function renderTextBlocks(text: string, blockKeyPrefix: string): ReactNode[] {
  const lines = text.split("\n");
  const blocks: ReactNode[] = [];
  let listType: "ul" | "ol" | null = null;
  let listItems: string[] = [];
  let paraLines: string[] = [];
  let quoteLines: string[] = [];
  let index = 0;

  const flushParagraph = () => {
    if (paraLines.length === 0) return;
    blocks.push(
      <p key={`${blockKeyPrefix}-p-${index++}`} className="acp-rich-p">
        {paraLines.map((line, lineIdx) => (
          <Fragment key={lineIdx}>
            {lineIdx > 0 ? <br /> : null}
            {renderInline(line)}
          </Fragment>
        ))}
      </p>,
    );
    paraLines = [];
  };

  const flushList = () => {
    if (!listType || listItems.length === 0) return;
    const Tag = listType;
    blocks.push(
      <Tag key={`${blockKeyPrefix}-l-${index++}`} className="acp-rich-list">
        {listItems.map((item, itemIdx) => (
          <li key={itemIdx}>{renderListItem(item)}</li>
        ))}
      </Tag>,
    );
    listType = null;
    listItems = [];
  };

  const flushQuote = () => {
    if (quoteLines.length === 0) return;
    blocks.push(
      <blockquote
        key={`${blockKeyPrefix}-q-${index++}`}
        className="acp-rich-quote"
      >
        {quoteLines.map((line, lineIdx) => (
          <Fragment key={lineIdx}>
            {lineIdx > 0 ? <br /> : null}
            {renderInline(line)}
          </Fragment>
        ))}
      </blockquote>,
    );
    quoteLines = [];
  };

  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i];

    // GFM Markdown table: header row + separator row
    if (line.includes("|") && i + 1 < lines.length) {
      const aligns = parseTableSeparator(lines[i + 1]);
      if (aligns) {
        const headers = splitTableCells(line);
        if (headers.length === aligns.length) {
          flushParagraph();
          flushList();
          flushQuote();
          const rows: string[][] = [];
          let rowIdx = i + 2;
          while (rowIdx < lines.length) {
            const candidate = lines[rowIdx];
            if (candidate.trim() === "" || !candidate.includes("|")) break;
            rows.push(splitTableCells(candidate));
            rowIdx += 1;
          }
          i = rowIdx - 1;
          blocks.push(
            <div
              key={`${blockKeyPrefix}-t-${index++}`}
              className="acp-table-wrap"
            >
              <table className="acp-rich-table">
                <thead>
                  <tr>
                    {headers.map((cell, cIdx) => (
                      <th
                        key={cIdx}
                        style={{ textAlign: aligns[cIdx] ?? "left" }}
                      >
                        {renderInline(cell)}
                      </th>
                    ))}
                  </tr>
                </thead>
                {rows.length > 0 ? (
                  <tbody>
                    {rows.map((row, rIdx) => (
                      <tr key={rIdx}>
                        {headers.map((_, cIdx) => (
                          <td
                            key={cIdx}
                            style={{ textAlign: aligns[cIdx] ?? "left" }}
                          >
                            {renderInline(row[cIdx] ?? "")}
                          </td>
                        ))}
                      </tr>
                    ))}
                  </tbody>
                ) : null}
              </table>
            </div>,
          );
          continue;
        }
      }
    }

    if (/^\s*(?:[-*_]){3,}\s*$/.test(line)) {
      flushParagraph();
      flushList();
      flushQuote();
      blocks.push(
        <hr key={`${blockKeyPrefix}-hr-${index++}`} className="acp-rich-hr" />,
      );
      continue;
    }

    const heading = line.match(/^(#{1,4})\s+(.+)$/);
    if (heading) {
      flushParagraph();
      flushList();
      flushQuote();
      blocks.push(
        <div
          key={`${blockKeyPrefix}-h-${index++}`}
          className={`acp-rich-heading is-h${heading[1].length}`}
        >
          {renderInline(heading[2])}
        </div>,
      );
      continue;
    }

    const bullet = line.match(/^\s*[-*]\s+(.+)$/);
    if (bullet) {
      flushParagraph();
      flushQuote();
      if (listType === "ol") flushList();
      listType = "ul";
      listItems.push(bullet[1]);
      continue;
    }

    const ordered = line.match(/^\s*\d+\.\s+(.+)$/);
    if (ordered) {
      flushParagraph();
      flushQuote();
      if (listType === "ul") flushList();
      listType = "ol";
      listItems.push(ordered[1]);
      continue;
    }

    const quote = line.match(/^>\s?(.*)$/);
    if (quote) {
      flushParagraph();
      flushList();
      quoteLines.push(quote[1]);
      continue;
    }

    if (line.trim() === "") {
      flushParagraph();
      flushList();
      flushQuote();
      continue;
    }

    flushList();
    flushQuote();
    paraLines.push(line);
  }

  flushParagraph();
  flushList();
  flushQuote();
  return blocks;
}

export async function copyToClipboard(text: string): Promise<boolean> {
  try {
    const { writeText } = await import("@tauri-apps/plugin-clipboard-manager");
    await writeText(text);
    return true;
  } catch {
    if (typeof navigator !== "undefined" && navigator.clipboard?.writeText) {
      try {
        await navigator.clipboard.writeText(text);
        return true;
      } catch {
        return false;
      }
    }
    return false;
  }
}

export function AcpCopyButton({
  text,
  label = "复制",
}: {
  text: string;
  label?: string;
}) {
  const [copied, setCopied] = useState(false);
  const timerRef = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  useEffect(() => {
    return () => clearTimeout(timerRef.current);
  }, []);

  return (
    <button
      type="button"
      className="acp-copy-btn"
      onClick={() => {
        void copyToClipboard(text).then((ok) => {
          if (!ok) return;
          setCopied(true);
          clearTimeout(timerRef.current);
          timerRef.current = setTimeout(() => setCopied(false), 1600);
        });
      }}
    >
      {copied ? "已复制" : label}
    </button>
  );
}

export type ExtractedDiff = {
  path?: string;
  lines: string[];
};

function diffLineKind(line: string): "hunk" | "meta" | "add" | "del" | "ctx" {
  if (line.startsWith("@@")) return "hunk";
  if (
    line.startsWith("--- ") ||
    line.startsWith("+++ ") ||
    line.startsWith("diff --git") ||
    line.startsWith("*** ")
  ) {
    return "meta";
  }
  if (line.startsWith("+")) return "add";
  if (line.startsWith("-")) return "del";
  return "ctx";
}

export function AcpDiffBlock({ lines }: { lines: string[] }) {
  return (
    <div className="acp-diff-block" role="region" aria-label="代码变更对比">
      {lines.map((line, index) => (
        <div
          key={`diff-${index}`}
          className={`acp-diff-line is-${diffLineKind(line)}`}
        >
          {line || " "}
        </div>
      ))}
    </div>
  );
}

function buildPairDiffLines(before: string, after: string): string[] {
  const out: string[] = [];
  for (const line of before.replace(/\r\n?/g, "\n").split("\n")) {
    out.push(`- ${line}`);
  }
  for (const line of after.replace(/\r\n?/g, "\n").split("\n")) {
    out.push(`+ ${line}`);
  }
  return out;
}

export function extractToolDiff(
  _title: string,
  input?: string | null,
  detail?: string | null,
): ExtractedDiff | null {
  if (input) {
    try {
      const parsed = JSON.parse(input) as Record<string, unknown>;
      if (parsed && typeof parsed === "object") {
        const filePath =
          typeof parsed.file_path === "string"
            ? parsed.file_path
            : typeof parsed.path === "string"
              ? parsed.path
              : undefined;
        const pairs: [string, string][] = [
          ["old_string", "new_string"],
          ["oldText", "newText"],
          ["old_str", "new_str"],
          ["before", "after"],
        ];
        for (const [oldKey, newKey] of pairs) {
          const oldVal = parsed[oldKey];
          const newVal = parsed[newKey];
          if (typeof oldVal === "string" && typeof newVal === "string") {
            return {
              path: filePath,
              lines: buildPairDiffLines(oldVal, newVal),
            };
          }
        }
        const patch =
          typeof parsed.patch === "string"
            ? parsed.patch
            : typeof parsed.diff === "string"
              ? parsed.diff
              : null;
        if (patch) {
          return {
            path: filePath,
            lines: patch.replace(/\r\n?/g, "\n").split("\n"),
          };
        }
      }
    } catch {
      // Non-JSON rawInput falls through cleanly to detail inspection.
    }
  }
  if (detail) {
    const normalized = detail.replace(/\r\n?/g, "\n");
    const lines = normalized.split("\n");
    const hasUnified =
      lines.some((line) => line.startsWith("@@")) &&
      lines.some((line) => line.startsWith("---") || line.startsWith("+++"));
    if (hasUnified || normalized.includes("*** Begin Patch")) {
      return { lines };
    }
  }
  return null;
}

const HIGHLIGHT_LANGUAGES = new Set([
  "ts",
  "tsx",
  "typescript",
  "js",
  "jsx",
  "javascript",
  "json",
  "rs",
  "rust",
  "py",
  "python",
  "sh",
  "bash",
  "zsh",
  "shell",
  "css",
  "html",
  "xml",
  "yaml",
  "yml",
  "toml",
]);

const HASH_COMMENT_LANGUAGES = new Set([
  "py",
  "python",
  "sh",
  "bash",
  "zsh",
  "shell",
  "yaml",
  "yml",
  "toml",
]);

const SLASH_COMMENT_LANGUAGES = new Set([
  "ts",
  "tsx",
  "typescript",
  "js",
  "jsx",
  "javascript",
  "rs",
  "rust",
]);

const CODE_STRING_SOURCE = [
  /"(?:[^"\\\n]|\\.)*"/.source,
  /'(?:[^'\\\n]|\\.)*'/.source,
  /`(?:[^`\\]|\\.)*`/.source,
].join("|");

const CODE_KEYWORD_SOURCE =
  "\\b(?:const|let|var|function|return|if|else|for|while|match|struct|enum|impl|fn|pub|use|mod|import|export|from|async|await|try|catch|throw|new|class|extends|typeof|instanceof|interface|type|def|elif|in|not|and|or|None|True|False|true|false|null|undefined|self|this|package|func|go|defer|select|switch|case|break|continue|default|yield)\\b";

/** Only the comment syntax the fenced language actually supports is coloured. */
function commentSourceFor(language: string): string | null {
  const lower = language.toLowerCase();
  if (HASH_COMMENT_LANGUAGES.has(lower)) return "#[^\\n]*";
  if (SLASH_COMMENT_LANGUAGES.has(lower)) return "\\/\\/[^\\n]*";
  if (lower === "css") return "\\/\\*[\\s\\S]*?\\*\\/";
  if (lower === "html" || lower === "xml") return "<!--[\\s\\S]*?-->";
  return null;
}

const codeTokenPatterns = new Map<string, RegExp>();

function codeTokenPattern(language: string): RegExp {
  const cached = codeTokenPatterns.get(language);
  if (cached) return cached;
  const comment = commentSourceFor(language);
  const parts: string[] = [];
  if (comment) parts.push(`(?<comment>${comment})`);
  parts.push(
    `(?<string>${CODE_STRING_SOURCE})`,
    "(?<number>\\b\\d+(?:\\.\\d+)?\\b)",
    `(?<keyword>${CODE_KEYWORD_SOURCE})`,
  );
  const pattern = new RegExp(parts.join("|"), "g");
  codeTokenPatterns.set(language, pattern);
  return pattern;
}

/** Lightweight token colouring for fenced code; never evaluates the text. */
function highlightCode(content: string, language: string): ReactNode[] {
  const nodes: ReactNode[] = [];
  let last = 0;
  let key = 0;
  for (const match of content.matchAll(codeTokenPattern(language))) {
    const index = match.index ?? 0;
    if (index > last) nodes.push(content.slice(last, index));
    const groups: Record<string, string> = match.groups ?? {};
    const className = groups.comment
      ? "acp-tok-comment"
      : groups.string
        ? "acp-tok-string"
        : groups.number
          ? "acp-tok-number"
          : "acp-tok-keyword";
    nodes.push(
      <span key={`tok-${key++}`} className={className}>
        {match[0]}
      </span>,
    );
    last = index + match[0].length;
  }
  if (last < content.length) nodes.push(content.slice(last));
  return nodes;
}

const AcpRichText = memo(function AcpRichText({ text }: { text: string }) {
  const segments = splitCodeFences(text);
  return (
    <div className="acp-rich">
      {segments.map((segment, index) =>
        segment.type === "code" ? (
          <div key={`seg-${index}`} className="acp-code-block">
            <div className="acp-code-header">
              <span>{segment.lang || "code"}</span>
              <AcpCopyButton text={segment.copyText} />
            </div>
            {segment.lang.toLowerCase() === "diff" ||
            segment.lang.toLowerCase() === "patch" ? (
              <AcpDiffBlock lines={segment.content.split("\n")} />
            ) : (
              <pre className="acp-code-pre">
                <code>
                  {HIGHLIGHT_LANGUAGES.has(segment.lang.toLowerCase())
                    ? highlightCode(segment.content, segment.lang.toLowerCase())
                    : segment.content}
                </code>
              </pre>
            )}
          </div>
        ) : (
          <Fragment key={`seg-${index}`}>
            {renderTextBlocks(segment.content, `seg-${index}`)}
          </Fragment>
        ),
      )}
    </div>
  );
});

export default AcpRichText;
