import {
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import DeliveryIcon from "./DeliveryIcon";
import "./WorkInbox.css";

export interface WorkInboxProps {
  scope: string | null;
  visible?: boolean;
  sourceError?: string | null;
  onRetrySource?: () => void;
  onOpenTask: (id: string) => void;
}
type Notice = {
  id: string;
  revision: number;
  targetId: string;
  title: string;
  message: string;
  createdAtMs: number;
  updatedAtMs: number;
  read: boolean;
  archived: boolean;
  snoozedUntilMs: number | null;
  current: boolean;
};
type Inbox = {
  scope: string;
  revision: number;
  notices: Notice[];
  sourceError: string | null;
};
type Action = "read" | "unread" | "archive" | "restore" | "snooze" | "unsnooze";
const tabs = { inbox: "收件箱", snoozed: "稍后", archived: "归档" } as const;
type Tab = keyof typeof tabs;
const tabKeys: Tab[] = ["inbox", "snoozed", "archived"];
const emptyText = {
  inbox: "暂无工作通知",
  snoozed: "暂无延后通知",
  archived: "暂无已归档通知",
};
const initialCount = 5;
const minute = 60_000;
const hour = 60 * minute;
const day = 24 * hour;
const absoluteTime = new Intl.DateTimeFormat("zh-CN", {
  dateStyle: "medium",
  timeStyle: "short",
});
const relativeTime = new Intl.RelativeTimeFormat("zh-CN", {
  numeric: "always",
  style: "short",
});

function timeLabel(stamp: number, now: number) {
  const delta = stamp - now;
  const magnitude = Math.abs(delta);
  if (magnitude < minute) return delta > 0 ? "即将提醒" : "刚刚";
  if (magnitude < hour)
    return relativeTime.format(Math.trunc(delta / minute), "minute");
  if (magnitude < day)
    return relativeTime.format(Math.trunc(delta / hour), "hour");
  return relativeTime.format(Math.trunc(delta / day), "day");
}

function tabOf(row: Notice): Tab {
  return row.archived
    ? "archived"
    : row.snoozedUntilMs === null
      ? "inbox"
      : "snoozed";
}
function validStamp(value: unknown): value is number {
  return (
    typeof value === "number" &&
    Number.isSafeInteger(value) &&
    value > 0 &&
    value <= 8_640_000_000_000_000
  );
}
function textField(value: unknown) {
  return typeof value === "string" && value.trim().length > 0;
}
function checked(value: Inbox, scope: string): Inbox {
  if (
    !value ||
    value.scope !== scope ||
    !Number.isSafeInteger(value.revision) ||
    value.revision < 0 ||
    !(value.sourceError === null || textField(value.sourceError)) ||
    !Array.isArray(value.notices)
  ) {
    throw new Error("无法核实当前来源的收件箱回执");
  }
  const ids = new Set<string>();
  for (const row of value.notices) {
    if (
      !row ||
      typeof row.id !== "string" ||
      !/^[a-f0-9]{64}$/.test(row.id) ||
      ids.has(row.id) ||
      !textField(row.targetId) ||
      !textField(row.title) ||
      !textField(row.message) ||
      !Number.isSafeInteger(row.revision) ||
      row.revision < 1 ||
      row.revision > value.revision ||
      typeof row.current !== "boolean" ||
      typeof row.read !== "boolean" ||
      typeof row.archived !== "boolean" ||
      !validStamp(row.createdAtMs) ||
      !validStamp(row.updatedAtMs) ||
      row.updatedAtMs < row.createdAtMs ||
      (row.snoozedUntilMs !== null &&
        (!validStamp(row.snoozedUntilMs) || row.archived))
    ) {
      throw new Error("收件箱通知记录损坏");
    }
    ids.add(row.id);
  }
  return value;
}
function applied(row: Notice, action: Action, until?: number) {
  switch (action) {
    case "read":
      return row.read;
    case "unread":
      return !row.read;
    case "archive":
      return row.archived && row.snoozedUntilMs === null;
    case "restore":
    case "unsnooze":
      return !row.archived && row.snoozedUntilMs === null;
    case "snooze":
      return !row.archived && row.snoozedUntilMs === until;
  }
}
function errorText(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}

type MenuItem = { label: string; choose: () => void; checked?: boolean };
function MenuButton({
  label,
  tools = false,
  disabled = false,
  items,
}: {
  label: string;
  tools?: boolean;
  disabled?: boolean;
  items: MenuItem[];
}) {
  const [open, setOpen] = useState(false);
  const wrapper = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const lastFirst = useRef(false);
  const id = useId();
  useLayoutEffect(() => {
    if (!open) return;
    const buttons = menu.current?.querySelectorAll("button");
    buttons?.[lastFirst.current ? buttons.length - 1 : 0]?.focus();
  }, [open]);
  useEffect(() => {
    if (!open) return;
    const closeOutside = (event: PointerEvent) => {
      if (
        event.target instanceof Node &&
        !wrapper.current?.contains(event.target)
      )
        setOpen(false);
    };
    document.addEventListener("pointerdown", closeOutside);
    return () => document.removeEventListener("pointerdown", closeOutside);
  }, [open]);
  const close = () => {
    setOpen(false);
    trigger.current?.focus();
  };
  return (
    <div
      className="work-inbox-menu-wrap"
      ref={wrapper}
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget)) setOpen(false);
      }}
    >
      <button
        ref={trigger}
        type="button"
        className="work-inbox-menu-trigger"
        aria-label={label}
        title={label}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        aria-disabled={disabled}
        onClick={() => {
          if (!disabled) {
            lastFirst.current = false;
            setOpen(!open);
          }
        }}
        onKeyDown={(event) => {
          if (
            !disabled &&
            (event.key === "ArrowDown" || event.key === "ArrowUp")
          ) {
            event.preventDefault();
            event.stopPropagation();
            lastFirst.current = event.key === "ArrowUp";
            setOpen(true);
          }
        }}
      >
        <DeliveryIcon name={tools ? "sliders" : "more"} />
      </button>
      {open && !disabled && (
        <div
          ref={menu}
          id={id}
          role="menu"
          aria-label={label}
          className="work-inbox-menu"
          onKeyDown={(event) => {
            if (event.key === "Escape" || event.key === "Tab") {
              if (event.key === "Escape") {
                event.preventDefault();
                event.stopPropagation();
              }
              close();
              return;
            }
            const buttons = Array.from(
              event.currentTarget.querySelectorAll("button"),
            );
            const index = buttons.indexOf(
              document.activeElement as HTMLButtonElement,
            );
            const next = {
              ArrowDown: (index + 1) % buttons.length,
              ArrowUp: (index - 1 + buttons.length) % buttons.length,
              Home: 0,
              End: buttons.length - 1,
            }[event.key];
            if (next !== undefined) {
              event.preventDefault();
              event.stopPropagation();
              buttons[next]?.focus();
            }
          }}
        >
          {items.map((item) => (
            <button
              key={item.label}
              type="button"
              tabIndex={-1}
              role={
                item.checked === undefined ? "menuitem" : "menuitemcheckbox"
              }
              aria-checked={item.checked}
              onClick={() => {
                close();
                item.choose();
              }}
            >
              {item.label}
              {item.checked && <DeliveryIcon name="check" />}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

function ScopedInbox({
  scope,
  sourceError,
  onRetrySource,
  onOpenTask,
}: Omit<WorkInboxProps, "scope" | "visible"> & { scope: string }) {
  const [data, setData] = useState<Inbox | null>(null);
  const [readError, setReadError] = useState("");
  const [actionError, setActionError] = useState("");
  const [busy, setBusy] = useState(false);
  const [tab, setTab] = useState<Tab>("inbox");
  const [unreadOnly, setUnreadOnly] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const [now, setNow] = useState(Date.now);
  const mounted = useRef(false);
  const acting = useRef(false);
  const serial = useRef(0);
  const dirty = useRef(false);
  const openTask = useRef(onOpenTask);
  const outerError = useRef(sourceError);
  const focusTarget = useRef<HTMLElement | null>(null);
  const activeTab = useRef<HTMLButtonElement>(null);
  const listId = useId();
  useLayoutEffect(() => {
    openTask.current = onOpenTask;
    outerError.current = sourceError;
  }, [onOpenTask, sourceError]);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      serial.current++;
    };
  }, []);
  // Keep keyboard navigation in this pane when an action or an external refresh moves its focused row.
  useLayoutEffect(() => {
    const previous = focusTarget.current;
    if (
      previous &&
      !previous.isConnected &&
      document.activeElement === document.body
    )
      activeTab.current?.focus();
  }, [data, expanded, unreadOnly, tab, busy]);
  const read = useCallback(async () => {
    if (!mounted.current) return;
    if (acting.current) {
      dirty.current = true;
      return;
    }
    const version = ++serial.current;
    try {
      const next = checked(
        await invoke<Inbox>("work_inbox_view", { scope }),
        scope,
      );
      if (!mounted.current || version !== serial.current) return;
      setData((previous) =>
        !previous || next.revision >= previous.revision ? next : previous,
      );
      setReadError("");
      setNow(Date.now());
    } catch (error) {
      if (mounted.current && version === serial.current)
        setReadError(errorText(error));
    }
  }, [scope]);
  useEffect(() => {
    let disposed = false;
    let stop: (() => void) | undefined;
    let poll: number | undefined;
    const refresh = () => {
      if (!disposed) void read();
    };
    refresh();
    window.addEventListener("focus", refresh);
    void listen("work-inbox-changed", refresh)
      .then((unlisten) => {
        if (disposed) unlisten();
        else {
          stop = unlisten;
          refresh();
        }
      })
      .catch(() => {
        if (!disposed) poll = window.setInterval(refresh, 30_000);
      });
    return () => {
      disposed = true;
      stop?.();
      window.clearInterval(poll);
      window.removeEventListener("focus", refresh);
    };
  }, [read]);
  useEffect(() => {
    if (!data || readError) return;
    const due = data.notices.reduce(
      (first, n) => Math.min(first, n.snoozedUntilMs ?? Infinity),
      Infinity,
    );
    if (due === Infinity) return;
    const delay = Math.min(2_147_000_000, Math.max(250, due - Date.now() + 20));
    const timer = window.setTimeout(() => void read(), delay);
    return () => window.clearTimeout(timer);
  }, [data, read, readError]);
  const hasRows = !!data?.notices.length;
  useEffect(() => {
    if (!hasRows) return;
    const timer = window.setInterval(() => setNow(Date.now()), minute);
    return () => window.clearInterval(timer);
  }, [hasRows]);

  const unavailable = !data || !!readError || !!sourceError;
  async function act(
    item: Notice,
    action: Action,
    untilMs?: number,
    open = false,
  ) {
    if (acting.current || unavailable) return;
    acting.current = true;
    ++serial.current;
    setBusy(true);
    setActionError("");
    try {
      const next = checked(
        await invoke<Inbox>("work_inbox_update", {
          scope,
          request: {
            id: item.id,
            expectedRevision: item.revision,
            action,
            ...(untilMs === undefined ? {} : { untilMs }),
          },
        }),
        scope,
      );
      if (!mounted.current) return;
      const row = next.notices.find((n) => n.id === item.id);
      if (
        next.revision < data.revision ||
        !row ||
        row.revision < item.revision ||
        (row.revision === item.revision && !applied(item, action, untilMs)) ||
        !applied(row, action, untilMs)
      ) {
        throw new Error("无法核实这条通知的更新回执");
      }
      setData(next);
      setReadError("");
      setNow(Date.now());
      if (open && !outerError.current) openTask.current(row.targetId);
    } catch (error) {
      if (mounted.current) {
        setActionError(errorText(error));
        dirty.current = true;
      }
    } finally {
      acting.current = false;
      if (mounted.current) {
        setBusy(false);
        if (dirty.current) {
          dirty.current = false;
          void read();
        }
      }
    }
  }
  const rows = (data?.notices ?? []).filter(
    (row) => tabOf(row) === tab && (!unreadOnly || !row.read),
  );
  const warning = readError || sourceError || data?.sourceError;
  const retry = () => {
    if (sourceError) onRetrySource?.();
    void read();
  };
  const disabled = busy || unavailable;
  return (
    <section
      className="work-inbox"
      aria-label="工作通知收件箱"
      onFocusCapture={(event) => {
        focusTarget.current = event.target;
      }}
    >
      <div className="work-inbox-toolbar">
        <div className="work-inbox-tabs" role="group" aria-label="通知范围">
          {tabKeys.map((key) => (
            <button
              key={key}
              type="button"
              ref={tab === key ? activeTab : undefined}
              aria-pressed={tab === key}
              onClick={() => {
                setTab(key);
                setExpanded(false);
              }}
            >
              {key === "archived" ? (
                <svg
                  viewBox="0 0 24 24"
                  fill="none"
                  stroke="currentColor"
                  strokeWidth="1.65"
                  strokeLinejoin="round"
                  aria-hidden="true"
                >
                  <path d="M3 4h18v5H3zM5 9v11h14V9m-10 4h6" />
                </svg>
              ) : (
                <DeliveryIcon name={key === "inbox" ? "inbox" : "schedule"} />
              )}
              {tabs[key]}
            </button>
          ))}
        </div>
        <MenuButton
          label="收件箱工具"
          tools
          items={[
            { label: "刷新", choose: retry },
            {
              label: "只看未读",
              checked: unreadOnly,
              choose: () => {
                setUnreadOnly(!unreadOnly);
                setExpanded(false);
              },
            },
          ]}
        />
      </div>
      {warning && (
        <div role="alert" className="work-inbox-error">
          <span>{warning}</span>
          <button type="button" onClick={retry}>
            重新读取
          </button>
        </div>
      )}
      {actionError && (
        <p role="alert" className="work-inbox-error">
          {actionError}
        </p>
      )}
      {!data && !warning && <p role="status">正在读取通知…</p>}
      {data && !warning && !rows.length && (
        <p>{unreadOnly ? "没有匹配的未读通知" : emptyText[tab]}</p>
      )}
      <ul id={listId} aria-label={tabs[tab] + "通知"}>
        {(expanded ? rows : rows.slice(0, initialCount)).map((row) => {
          const stamp = row.snoozedUntilMs ?? row.updatedAtMs;
          const reason = (row.current ? "" : "已变化 · ") + row.message;
          const items: MenuItem[] = [
            {
              label: row.read ? "标为未读" : "标为已读",
              choose: () => void act(row, row.read ? "unread" : "read"),
            },
          ];
          if (tab === "inbox") {
            items.push(
              {
                label: "延后 1 小时",
                choose: () => void act(row, "snooze", Date.now() + hour),
              },
              {
                label: "延后 24 小时",
                choose: () => void act(row, "snooze", Date.now() + day),
              },
            );
          }
          if (tab === "snoozed")
            items.push({
              label: "提前移回",
              choose: () => void act(row, "unsnooze"),
            });
          items.push({
            label: row.archived ? "恢复" : "归档",
            choose: () => void act(row, row.archived ? "restore" : "archive"),
          });
          return (
            <li key={row.id} data-unread={!row.read || undefined}>
              <button
                className="work-inbox-open"
                type="button"
                aria-disabled={disabled}
                aria-label={
                  "打开任务 " +
                  row.title +
                  "，" +
                  reason +
                  "，" +
                  (row.read ? "已读" : "未读")
                }
                title={row.title + " · " + reason}
                onClick={() => void act(row, "read", undefined, true)}
              >
                <strong>{row.title}</strong>
                <time
                  dateTime={new Date(stamp).toISOString()}
                  title={
                    (row.snoozedUntilMs === null ? "" : "提醒 ") +
                    absoluteTime.format(stamp)
                  }
                >
                  {timeLabel(stamp, now)}
                </time>
                <span className="work-inbox-reason">{reason}</span>
              </button>
              <MenuButton
                label={row.title + "的更多操作"}
                disabled={disabled}
                items={items}
              />
            </li>
          );
        })}
      </ul>
      {rows.length > initialCount && (
        <button
          type="button"
          className="work-inbox-expand"
          aria-expanded={expanded}
          aria-controls={listId}
          onClick={() => setExpanded(!expanded)}
        >
          <DeliveryIcon name={expanded ? "previous" : "next"} />
          {expanded
            ? "收起通知"
            : "展开其余 " + (rows.length - initialCount) + " 条"}
        </button>
      )}
    </section>
  );
}

export default function WorkInbox({
  scope,
  visible = true,
  sourceError,
  onRetrySource,
  onOpenTask,
}: WorkInboxProps) {
  if (!visible) return null;
  if (!scope)
    return (
      <section className="work-inbox" aria-label="工作通知收件箱">
        <div role="alert" className="work-inbox-error">
          {sourceError || "无法确定工作通知来源"}
          {onRetrySource && (
            <button type="button" onClick={onRetrySource}>
              重新读取来源
            </button>
          )}
        </div>
      </section>
    );
  return (
    <ScopedInbox
      key={scope}
      scope={scope}
      sourceError={sourceError}
      onRetrySource={onRetrySource}
      onOpenTask={onOpenTask}
    />
  );
}
