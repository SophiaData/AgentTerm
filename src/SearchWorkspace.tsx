import { useEffect, useId, useMemo, useRef, useState } from "react";
import DeliveryIcon from "./DeliveryIcon";
import "./SearchWorkspace.css";

export type SearchResultKind = "task" | "project" | "session" | "page";
export interface SearchResult {
  id: string;
  kind: SearchResultKind;
  title: string;
  subtitle: string | null;
  detail: string | null;
  ended?: boolean;
}

interface Props {
  results: SearchResult[];
  loading: boolean;
  error: string | null;
  onSelect: (id: string) => void;
  onClose: () => void;
  onRetry?: () => void;
  onMore?: () => void;
}

const groups = [
  { kind: "project", label: "项目", icon: "folder" },
  { kind: "task", label: "任务", icon: "local" },
  { kind: "session", label: "会话", icon: "terminal" },
  { kind: "page", label: "前往", icon: "right" },
  { kind: "ended", label: "已结束", icon: "check" },
] as const;

function directHit(result: SearchResult, query: string) {
  if (!query) return false;
  if (result.title.toLowerCase() === query) return true;
  const issue = result.subtitle?.match(/^#(\d+)(?:\s|$)/);
  return !!issue && (query === issue[1] || query === "#" + issue[1]);
}

export default function SearchWorkspace({
  results,
  loading,
  error,
  onSelect,
  onClose,
  onRetry,
  onMore,
}: Props) {
  const dialog = useRef<HTMLDialogElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const restoreFocus = useRef(true);
  const base = useId();
  const [query, setQuery] = useState("");
  const [highlight, setHighlight] = useState<string | null>(null);
  const buckets = useMemo(() => {
    const needle = query.trim().toLowerCase();
    const words = needle.split(/\s+/).filter(Boolean);
    const byGroup = new Map<string, SearchResult[]>();
    for (const item of results) {
      const text = [item.title, item.subtitle, item.detail, item.id]
        .filter(Boolean)
        .join(" ")
        .toLowerCase();
      if (!words.every((word) => text.includes(word))) continue;
      const key = item.ended && !directHit(item, needle) ? "ended" : item.kind;
      const bucket = byGroup.get(key) ?? [];
      bucket.push(item);
      byGroup.set(key, bucket);
    }
    return groups
      .map((group) => ({ ...group, items: byGroup.get(group.kind) ?? [] }))
      .filter((group) => group.items.length);
  }, [query, results]);
  const flat = useMemo(
    () => buckets.flatMap((group) => group.items),
    [buckets],
  );
  const active = flat.find((item) => item.id === highlight) ?? flat[0];
  const optionId = (id: string) => base + "-option-" + encodeURIComponent(id);
  useEffect(() => {
    const previous = document.activeElement;
    const node = dialog.current!;
    node.showModal();
    input.current?.focus();
    return () => {
      node.close();
      if (
        restoreFocus.current &&
        previous instanceof HTMLElement &&
        previous.isConnected &&
        !previous.closest("[hidden]")
      )
        previous.focus({ preventScroll: true });
    };
  }, []);
  useEffect(() => {
    list.current
      ?.querySelector<HTMLElement>('[aria-selected="true"]')
      ?.scrollIntoView?.({ block: "nearest" });
  }, [active?.id]);
  const open = (id: string) => {
    restoreFocus.current = false;
    onSelect(id);
  };
  return (
    <dialog
      className="search-palette"
      aria-label="全局搜索"
      ref={dialog}
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
      onClick={(event) => {
        if (event.target !== dialog.current) return;
        const box = event.currentTarget.getBoundingClientRect();
        if (
          event.clientX < box.left ||
          event.clientX > box.right ||
          event.clientY < box.top ||
          event.clientY > box.bottom
        )
          onClose();
      }}
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing || event.keyCode === 229) return;
        if (event.key === "Escape") {
          event.preventDefault();
          event.stopPropagation();
          onClose();
          return;
        }
        if (event.target !== input.current || !active) return;
        if (event.key === "Enter") {
          event.preventDefault();
          open(active.id);
        } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
          event.preventDefault();
          const index = flat.indexOf(active);
          setHighlight(
            flat[
              (index + (event.key === "ArrowDown" ? 1 : -1) + flat.length) %
                flat.length
            ].id,
          );
        }
      }}
    >
      <div className="search-line">
        <DeliveryIcon name="search" />
        <input
          ref={input}
          role="combobox"
          aria-label="搜索任务、项目和会话"
          aria-autocomplete="list"
          aria-expanded={true}
          aria-controls={base}
          aria-activedescendant={active ? optionId(active.id) : undefined}
          placeholder="搜索任务、项目和会话…"
          value={query}
          onChange={(event) => {
            setQuery(event.target.value);
            setHighlight(null);
          }}
        />
        <button type="button" aria-label="关闭搜索" onClick={onClose}>
          <kbd>Esc</kbd>
        </button>
      </div>
      {error && (
        <div role="alert" className="search-alert">
          <span>{error}</span>
          {onRetry && (
            <button type="button" onClick={onRetry}>
              重新读取
            </button>
          )}
        </div>
      )}
      {loading && (
        <p role="status" className="search-status">
          正在读取工作区…
        </p>
      )}
      <div
        className="search-list"
        role="listbox"
        aria-label="搜索结果"
        ref={list}
        id={base}
      >
        {buckets.map((group) => (
          <div
            key={group.kind}
            role="group"
            aria-label={group.label}
            className="search-group"
          >
            <div className="search-group-title" aria-hidden="true">
              {group.label}
            </div>
            {group.items.map((item) => (
              <div
                key={item.id}
                id={optionId(item.id)}
                role="option"
                aria-selected={active?.id === item.id}
                className="search-option"
                onMouseMove={() => setHighlight(item.id)}
                onClick={() => open(item.id)}
              >
                <DeliveryIcon name={group.icon} />
                <span>{item.title}</span>
                {item.subtitle && <small>{item.subtitle}</small>}
              </div>
            ))}
          </div>
        ))}
      </div>
      {!loading && !error && !flat.length && (
        <p role="status" className="search-empty">
          {query.trim() ? "没有匹配的结果" : "暂无可搜索的记录"}
        </p>
      )}
      <footer className="search-keys">
        {onMore && (
          <button type="button" disabled={loading} onClick={onMore}>
            加载更早的任务
          </button>
        )}
        <span>
          <kbd>↑</kbd> <kbd>↓</kbd> 选择
        </span>
        <span>
          <kbd>↵</kbd> 打开
        </span>
      </footer>
    </dialog>
  );
}
