import { useEffect, useRef, useState } from "react";
import AcpRichText from "./acp/AcpRichText";
import { AttemptTime } from "./DeliveryActivity";

export type ReplyTo =
  | { kind: "message"; id: string }
  | { kind: "run"; step: string; number: number };
export interface DiscussionMessage {
  id: string;
  body: string;
  at: string;
  replyTo: ReplyTo | null;
}
export interface DiscussionView {
  context: string;
  messages: DiscussionMessage[];
  inputs: { step: string; number: number; messageIds: string[] }[];
}
interface Draft {
  id: string;
  body: string;
  replyTo: ReplyTo | null;
  label: string;
}
interface Post {
  taskId: string;
  context: string;
  id: string;
  body: string;
  replyTo: ReplyTo | null;
}
interface Thread {
  view?: DiscussionView;
  draft: Draft;
  error: string;
  sendError: string;
  notice: string;
  pending: Post | null;
  sending: boolean;
  storageError: string;
}
const DRAFT_STORAGE = "agentterm.delivery-discussion-drafts.v1";
type SavedDraft = Pick<Thread, "draft" | "pending">;
function isReply(value: unknown): value is ReplyTo | null {
  if (value === null) return true;
  if (!value || typeof value !== "object") return false;
  const item = value as Record<string, unknown>;
  return item.kind === "message"
    ? typeof item.id === "string" && /^[a-f0-9]{32}$/.test(item.id)
    : item.kind === "run" &&
        typeof item.step === "string" &&
        /^[a-z0-9-]{1,80}$/.test(item.step) &&
        Number.isSafeInteger(item.number) &&
        Number(item.number) > 0;
}
function validDraft(value: unknown): value is SavedDraft {
  if (!value || typeof value !== "object") return false;
  const { draft, pending } = value as SavedDraft;
  if (
    !draft ||
    !/^[a-f0-9]{32}$/.test(draft.id) ||
    typeof draft.body !== "string" ||
    draft.body.length > 4000 ||
    typeof draft.label !== "string" ||
    draft.label.length > 1000 ||
    !isReply(draft.replyTo)
  )
    return false;
  return (
    pending === null ||
    (!!pending &&
      typeof pending.taskId === "string" &&
      typeof pending.context === "string" &&
      pending.context.length <= 256 &&
      pending.id === draft.id &&
      pending.body === draft.body &&
      isReply(pending.replyTo) &&
      JSON.stringify(pending.replyTo) === JSON.stringify(draft.replyTo))
  );
}
function readDrafts(): Record<string, SavedDraft> {
  const text = localStorage.getItem(DRAFT_STORAGE);
  if (!text) return {};
  if (text.length > 512 * 1024) throw new Error("讨论草稿超过容量，保留原记录");
  const store = JSON.parse(text);
  if (
    store?.schema !== 1 ||
    !store.drafts ||
    typeof store.drafts !== "object" ||
    Array.isArray(store.drafts) ||
    Object.keys(store.drafts).length > 128 ||
    !Object.entries(store.drafts).every(
      ([key, value]) => key.length < 2048 && validDraft(value),
    )
  )
    throw new Error("讨论草稿格式无效，保留原记录");
  return store.drafts;
}
function saveDraft(key: string, thread: Thread) {
  const stored = readDrafts();
  const next = Object.fromEntries(
    Object.entries(stored).filter(([id]) => id !== key),
  );
  if (thread.draft.body || thread.pending)
    next[key] = { draft: thread.draft, pending: thread.pending };
  const serialized = JSON.stringify({ schema: 1, drafts: next });
  if (Object.keys(next).length > 128 || serialized.length > 512 * 1024)
    throw new Error("讨论草稿容量已满，原记录保留");
  localStorage.setItem(DRAFT_STORAGE, serialized);
}
const newDraft = (): Draft => ({
  id: crypto.randomUUID().replaceAll("-", ""),
  body: "",
  replyTo: null,
  label: "",
});
const emptyThread = (): Thread => ({
  draft: newDraft(),
  error: "",
  sendError: "",
  notice: "",
  pending: null,
  sending: false,
  storageError: "",
});
function restoreThread(key: string): Thread {
  try {
    const saved = readDrafts()[key];
    return {
      ...emptyThread(),
      ...saved,
      sendError: saved?.pending ? "上次发送尚未确认" : "",
    };
  } catch (error) {
    return { ...emptyThread(), storageError: String(error) };
  }
}
async function invoke<T>(
  command: string,
  args: Record<string, unknown>,
): Promise<T> {
  const { invoke: call } = await import("@tauri-apps/api/core");
  return new Promise<T>((resolve, reject) => {
    const timeout = window.setTimeout(
      () => reject(new Error("等待回执超时，请重试核实")),
      10_000,
    );
    call<T>(command, args)
      .then(resolve, reject)
      .finally(() => window.clearTimeout(timeout));
  });
}

export function useDeliveryDiscussion(
  id: string | null,
  scope: string,
  enabled: boolean,
  revision?: number,
) {
  const key = `${scope}:${id ?? ""}`;
  const [threads, setThreads] = useState<Record<string, Thread>>({});
  const current = useRef<Record<string, Thread>>({});
  const sequence = useRef(new Map<string, number>());
  const inFlight = useRef(new Set<string>());
  const active = useRef(true);
  useEffect(() => {
    active.current = true;
    return () => {
      active.current = false;
    };
  }, []);
  const update = (target: string, change: (thread: Thread) => Thread) => {
    if (!active.current) return;
    const prior = current.current[target] ?? restoreThread(target);
    let next = change(prior);
    if (prior.draft !== next.draft || prior.pending !== next.pending) {
      try {
        saveDraft(target, next);
        next = { ...next, storageError: "" };
      } catch (error) {
        next = { ...next, storageError: String(error) };
      }
    }
    current.current = { ...current.current, [target]: next };
    setThreads(current.current);
  };
  const accept = (prior: Thread, view: DiscussionView): Thread => {
    const known = prior.view?.context === view.context ? prior.view : undefined;
    // Saved messages are append-only. A late read must not erase a newer receipt.
    if (known && known.messages.length > view.messages.length) return prior;
    const confirmed =
      prior.pending?.context === view.context &&
      view.messages.some(
        (message) =>
          message.id === prior.pending?.id &&
          message.body === prior.pending.body &&
          JSON.stringify(message.replyTo) ===
            JSON.stringify(prior.pending.replyTo),
      );
    return {
      ...prior,
      view: {
        ...view,
        inputs: [
          ...new Map(
            [...view.inputs, ...(known?.inputs ?? [])].map((input) => [
              `${input.step}:${input.number}`,
              input,
            ]),
          ).values(),
        ],
      },
      error: "",
      ...(confirmed
        ? {
            pending: null,
            sending: false,
            sendError: "",
            draft: newDraft(),
            notice: "已保存到本机任务",
          }
        : {}),
    };
  };
  const refresh = async () => {
    if (!id || !enabled) return;
    const ticket = (sequence.current.get(key) ?? 0) + 1;
    sequence.current.set(key, ticket);
    try {
      const view = await invoke<DiscussionView>("delivery_discussion", { id });
      if (
        !view ||
        !Array.isArray(view.messages) ||
        !Array.isArray(view.inputs) ||
        !view.context
      )
        throw new Error("讨论读取未返回有效记录");
      if (sequence.current.get(key) === ticket)
        update(key, (prior) => accept(prior, view));
    } catch (error) {
      if (sequence.current.get(key) === ticket)
        update(key, (prior) => ({ ...prior, error: String(error) }));
    }
  };
  useEffect(() => {
    if (!id || !enabled) return;
    void refresh();
    const unsub = import("@tauri-apps/api/event")
      .then(({ listen }) =>
        listen("teambition-discussion-changed", () => void refresh()),
      )
      .catch(() => undefined);
    window.addEventListener("focus", refresh);
    return () => {
      window.removeEventListener("focus", refresh);
      void unsub.then((stop) => stop?.());
      sequence.current.set(key, (sequence.current.get(key) ?? 0) + 1);
    };
    // Identity changes select another cache; drafts remain attached to their original task.
  }, [key, enabled, revision]);
  const thread = threads[key];
  const edit = (body: string) =>
    update(key, (prior) =>
      prior.pending
        ? prior
        : { ...prior, draft: { ...prior.draft, body }, notice: "" },
    );
  const reply = (replyTo: ReplyTo | null, label = "") =>
    update(key, (prior) =>
      prior.pending
        ? prior
        : { ...prior, draft: { ...prior.draft, replyTo, label }, notice: "" },
    );
  const send = async () => {
    if (
      !id ||
      !enabled ||
      !thread?.view ||
      thread.error ||
      inFlight.current.has(key)
    )
      return;
    const request: Post = thread.pending ?? {
      taskId: id,
      context: thread.view.context,
      id: thread.draft.id,
      body: thread.draft.body,
      replyTo: thread.draft.replyTo,
    };
    if (request.taskId !== id || request.context !== thread.view.context) {
      update(key, (prior) => ({
        ...prior,
        sendError: "原发送请求与当前任务来源不一致，保留原文待核实",
      }));
      return;
    }
    if (!request.body.trim()) return;
    // Persist the identity before IPC. A lost receipt or renderer restart must
    // retry this request, never create another message for the same send.
    try {
      saveDraft(key, { ...thread, pending: request });
    } catch (error) {
      update(key, (prior) => ({ ...prior, storageError: String(error) }));
      return;
    }
    inFlight.current.add(key);
    sequence.current.set(key, (sequence.current.get(key) ?? 0) + 1);
    update(key, (prior) => ({
      ...prior,
      pending: request,
      sending: true,
      sendError: "",
      storageError: "",
      notice: "",
    }));
    try {
      const view = await invoke<DiscussionView>("post_delivery_message", {
        request,
      });
      if (
        view?.context !== request.context ||
        !view?.messages?.some(
          (message) =>
            message.id === request.id &&
            message.body === request.body &&
            JSON.stringify(message.replyTo) === JSON.stringify(request.replyTo),
        )
      )
        throw new Error("未取得原留言的保存回执");
      update(key, (prior) => accept(prior, view));
    } catch (error) {
      update(key, (prior) =>
        prior.pending?.id === request.id
          ? { ...prior, sending: false, sendError: String(error) }
          : prior,
      );
    } finally {
      inFlight.current.delete(key);
    }
  };
  return { thread, refresh, edit, reply, send };
}

export function DiscussionMessageCard({
  message,
  onReply,
  children,
}: {
  message: DiscussionMessage;
  onReply?: () => void;
  children?: React.ReactNode;
}) {
  return (
    <article
      className="delivery-message delivery-human-message"
      aria-label="本机用户的留言"
    >
      <header className="delivery-message-header">
        <span className="delivery-avatar" aria-hidden="true">
          我
        </span>
        <strong>本机用户</strong>
        <AttemptTime timestamp={message.at} />
      </header>
      <div className="delivery-message-body">
        <AcpRichText text={message.body} />
      </div>
      {children}
      {onReply && (
        <button type="button" className="delivery-reply" onClick={onReply}>
          回复…
        </button>
      )}
    </article>
  );
}

export function DiscussionComposer({
  discussion,
  enabled,
}: {
  discussion: ReturnType<typeof useDeliveryDiscussion>;
  enabled: boolean;
}) {
  const { thread, edit, reply, send, refresh } = discussion;
  const textarea = useRef<HTMLTextAreaElement>(null);
  const target = JSON.stringify(thread?.draft.replyTo);
  useEffect(() => {
    if (target && target !== "null") textarea.current?.focus();
  }, [target]);
  if (!enabled)
    return <p className="delivery-property-empty">任务登记到本机后可讨论。</p>;
  const bytes = new TextEncoder().encode(thread?.draft.body ?? "").length;
  return (
    <div className="delivery-discussion">
      {thread?.error && (
        <div className="delivery-discussion-error" role="alert">
          讨论暂不可读：{thread.error}{" "}
          <button type="button" onClick={() => void refresh()}>
            重新读取讨论
          </button>
        </div>
      )}
      {thread?.storageError && (
        <p className="delivery-discussion-error" role="alert">
          草稿暂不能保存：{thread.storageError}
          。当前原文仍保留，重启恢复尚未确认。
        </p>
      )}
      <form
        className="delivery-composer"
        aria-label="任务留言"
        onSubmit={(event) => {
          event.preventDefault();
          void send();
        }}
      >
        {thread?.draft.replyTo && (
          <div className="delivery-reply-target">
            回复 {thread.draft.label}
            <button
              type="button"
              disabled={!!thread.pending}
              onClick={() => reply(null)}
            >
              取消回复
            </button>
          </div>
        )}
        <textarea
          ref={textarea}
          aria-label="留言内容"
          placeholder="留下评论…"
          maxLength={4000}
          value={thread?.draft.body ?? ""}
          disabled={!thread?.view || !!thread.error}
          readOnly={!!thread?.pending}
          onChange={(event) => edit(event.target.value)}
          onKeyDown={(event) => {
            event.stopPropagation();
            if (
              event.key === "Enter" &&
              (event.ctrlKey || event.metaKey) &&
              !event.nativeEvent.isComposing
            ) {
              event.preventDefault();
              if (bytes <= 16_000 && !thread?.pending) void send();
            }
          }}
        />
        <footer>
          <span>
            {thread?.sending
              ? "正在保存…"
              : !thread?.view
                ? "正在读取讨论…"
                : thread?.notice ||
                  "保存到本机；后续执行会读取。Ctrl / ⌘ + Enter 发送"}
          </span>
          <button
            type="submit"
            className="delivery-send"
            aria-label={thread?.sendError ? "重试发送留言" : "发送留言"}
            disabled={
              !thread?.view ||
              !!thread.error ||
              thread.sending ||
              !thread.draft.body.trim() ||
              bytes > 16_000
            }
          >
            {thread?.sendError ? "重试" : "↑"}
          </button>
        </footer>
      </form>
      {thread?.sendError && (
        <p className="delivery-discussion-error" role="alert">
          尚未确认保存：{thread.sendError}。原文已保留，重试将核实同一条留言。
        </p>
      )}
      {thread?.notice && (
        <span className="sr-only" role="status">
          {thread.notice}
        </span>
      )}
    </div>
  );
}
