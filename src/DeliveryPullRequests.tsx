import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";

type Tab = "checks" | "reviews" | "comments";
interface Selection {
  id: string;
  head: string;
  tab: Tab;
}
interface Props {
  scope: string;
  taskId: string;
  issue: number;
}
interface Pull {
  id: string;
  number: number;
  title: string;
  state: string;
  headRefOid: string;
  repository: { nameWithOwner: string };
}
interface Row {
  id: string;
  label: string;
  state: string | null;
  commit: string | null;
  at: string | null;
}
interface Snapshot extends Props {
  checkedAt: string;
  pulls: Pull[];
  section: (Selection & { rows: Row[] }) | null;
}
const tabs = { checks: "检查", reviews: "评审", comments: "评论" } as const;
const states: Record<string, string> = {
  OPEN: "开放",
  MERGED: "已合并",
  CLOSED: "已关闭",
  SUCCESS: "成功",
  FAILURE: "失败",
  ERROR: "错误",
  PENDING: "待定",
  QUEUED: "排队",
  IN_PROGRESS: "运行中",
  NEUTRAL: "中性",
  SKIPPED: "已跳过",
  CANCELLED: "已取消",
  TIMED_OUT: "超时",
  ACTION_REQUIRED: "需处理",
  APPROVED: "已同意",
  CHANGES_REQUESTED: "要求修改",
  COMMENTED: "已评论",
  DISMISSED: "已撤回",
};
const shortTime = new Intl.DateTimeFormat("zh-CN", {
  timeZone: "Asia/Shanghai",
  month: "numeric",
  day: "numeric",
  hour: "2-digit",
  minute: "2-digit",
});
const sha = /^[a-f0-9]{40}$/;

class StaleReceipt extends Error {
  readonly kind = "stale";
}

function checked(value: Snapshot, source: Props, selection: Selection | null) {
  if (
    value?.scope !== source.scope ||
    value.taskId !== source.taskId ||
    value.issue !== source.issue
  ) {
    throw new StaleReceipt("GitHub 回执与当前任务不符。");
  }
  if (
    !Number.isFinite(Date.parse(value.checkedAt)) ||
    !Array.isArray(value.pulls) ||
    !value.pulls.every(
      (p) =>
        p &&
        typeof p.id === "string" &&
        p.id.length > 0 &&
        Number.isSafeInteger(p.number) &&
        p.number > 0 &&
        typeof p.title === "string" &&
        ["OPEN", "MERGED", "CLOSED"].includes(p.state) &&
        typeof p.repository?.nameWithOwner === "string" &&
        sha.test(p.headRefOid),
    )
  ) {
    throw Error("GitHub 返回的 PR 列表不完整，请重试。");
  }
  const s = value.section;
  if (!selection && s === null) return value;
  if (
    !selection ||
    !s ||
    s.id !== selection.id ||
    s.head !== selection.head ||
    s.tab !== selection.tab ||
    !value.pulls.some((p) => p.id === s.id && p.headRefOid === s.head)
  ) {
    throw new StaleReceipt("PR 回执与所选提交不符。");
  }
  if (
    !Array.isArray(s.rows) ||
    !s.rows.every(
      (r) =>
        r &&
        typeof r.id === "string" &&
        typeof r.label === "string" &&
        (r.state === null || typeof r.state === "string") &&
        (r.at === null || Number.isFinite(Date.parse(r.at))) &&
        (r.commit === null || sha.test(r.commit)),
    )
  ) {
    throw Error("GitHub 返回的 PR 记录不完整，请重试。");
  }
  if (s.tab === "checks" && s.rows.some((r) => r.commit !== s.head)) {
    throw new StaleReceipt("PR 检查回执与所选提交不符。");
  }
  return value;
}

export default function DeliveryPullRequests(props: Props) {
  return (
    <BoundPullRequests
      key={JSON.stringify([props.scope, props.taskId, props.issue])}
      {...props}
    />
  );
}

function BoundPullRequests(source: Props) {
  const [open, setOpen] = useState(false);
  const [data, setData] = useState<Snapshot>();
  const [pending, setPending] = useState(false);
  const [readError, setReadError] = useState("");
  const [openError, setOpenError] = useState("");
  const [desired, setDesired] = useState<Selection | null>(null);
  const ticket = useRef(0);
  useEffect(
    () => () => {
      ticket.current++;
    },
    [],
  );

  function showFailure(reason: unknown, report: (message: string) => void) {
    if (typeof reason === "object" && reason !== null) {
      if ("kind" in reason && reason.kind === "stale") {
        setData(undefined);
        setDesired(null);
        setReadError("");
      }
      if ("message" in reason && typeof reason.message === "string") {
        report(reason.message);
        return;
      }
    }
    report(String(reason));
  }

  async function read(selection: Selection | null) {
    const current = ++ticket.current;
    setDesired(selection);
    setPending(true);
    setReadError("");
    setOpenError("");
    setData((prior) => (prior?.section ? { ...prior, section: null } : prior));
    try {
      const result = await invoke<Snapshot>("delivery_pull_requests", {
        ...source,
        selection,
      });
      if (ticket.current === current)
        setData(checked(result, source, selection));
    } catch (err) {
      if (ticket.current === current) showFailure(err, setReadError);
    } finally {
      if (ticket.current === current) setPending(false);
    }
  }
  async function openPull(pull: Pull) {
    const current = ++ticket.current;
    setPending(true);
    setOpenError("");
    try {
      await invoke("open_delivery_pull_request", {
        ...source,
        id: pull.id,
        head: pull.headRefOid,
      });
    } catch (err) {
      if (ticket.current === current) showFailure(err, setOpenError);
    } finally {
      if (ticket.current === current) setPending(false);
    }
  }
  const section = data?.section;
  const showing =
    section &&
    section.id === desired?.id &&
    section.head === desired.head &&
    section.tab === desired.tab
      ? section
      : null;

  return (
    <section className="delivery-property-section" aria-label="关联 PR">
      <button
        type="button"
        className="delivery-text-button"
        aria-expanded={open}
        onClick={() => {
          if (open) {
            ticket.current++;
            setPending(false);
          } else {
            void read(null);
          }
          setOpen(!open);
        }}
      >
        关联 PR{data && `（${data.pulls.length}）`}
      </button>
      {open && (
        <>
          {pending && <p role="status">正在核对 GitHub…</p>}
          {(openError || readError) && (
            <p role="alert">{openError || readError}</p>
          )}
          {data && (
            <p className="delivery-property-empty">
              上次核对{" "}
              <time dateTime={data.checkedAt} title="北京时间">
                {shortTime.format(Date.parse(data.checkedAt))}
              </time>
            </p>
          )}
          {data && !data.pulls.length && !readError && !pending && (
            <p>此 Issue 暂无关联 PR。</p>
          )}
          {data?.pulls.map((p) => (
            <div className="delivery-pr" key={p.id}>
              <button
                className="delivery-text-button"
                type="button"
                disabled={pending}
                title="在 GitHub 打开此 PR"
                onClick={() => void openPull(p)}
              >
                {p.repository.nameWithOwner} #{p.number}
              </button>
              <p>{p.title}</p>
              <small>
                {states[p.state] ?? p.state} ·{" "}
                <code title={p.headRefOid}>{p.headRefOid.slice(0, 10)}</code>
              </small>
              <div
                className="delivery-links"
                role="group"
                aria-label={`PR #${p.number} 记录`}
              >
                {(Object.keys(tabs) as Tab[]).map((tab) => (
                  <button
                    className="delivery-text-button"
                    key={tab}
                    type="button"
                    aria-pressed={desired?.id === p.id && desired.tab === tab}
                    onClick={() =>
                      void read({ id: p.id, head: p.headRefOid, tab })
                    }
                  >
                    {tabs[tab]}
                  </button>
                ))}
              </div>
              {!pending && showing?.id === p.id && (
                <section aria-label={`PR #${p.number} ${tabs[showing.tab]}`}>
                  {showing.rows.length ? (
                    <ul>
                      {showing.rows.map((r) => (
                        <li key={r.id}>
                          {r.state && (
                            <strong>{states[r.state] ?? r.state}</strong>
                          )}
                          {r.label && <p>{r.label}</p>}
                          {r.at && (
                            <time dateTime={r.at}>
                              {shortTime.format(Date.parse(r.at))}
                            </time>
                          )}
                          {showing.tab === "reviews" && (
                            <small>
                              {r.commit === p.headRefOid
                                ? "当前提交"
                                : r.commit
                                  ? "历史提交"
                                  : "未提供提交"}{" "}
                              {r.commit && <code>{r.commit.slice(0, 10)}</code>}
                            </small>
                          )}
                        </li>
                      ))}
                    </ul>
                  ) : (
                    <p>暂无{tabs[showing.tab]}记录。</p>
                  )}
                </section>
              )}
            </div>
          ))}
          <button
            type="button"
            className="delivery-text-button"
            disabled={pending}
            onClick={() => void read(readError ? desired : null)}
          >
            {readError && desired ? `重试${tabs[desired.tab]}` : "刷新关联 PR"}
          </button>
        </>
      )}
    </section>
  );
}
