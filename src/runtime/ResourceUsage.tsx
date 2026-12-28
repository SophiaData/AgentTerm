import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";

type ResourceGroup = {
  kind: "desktop" | "daemon" | "session" | "worker" | "agent";
  id: string;
  label: string;
  processCount: number;
  residentBytes: number | null;
  cpuPercent: number | null;
  partial: boolean;
};

type ResourceSnapshot = {
  sampledAt: number;
  groups: ResourceGroup[];
  agentScopeComplete: boolean;
};

function cpuLabel(value: number | null) {
  return value === null ? "待采样" : value.toFixed(1) + "%";
}

function memoryLabel(value: number | null, partial: boolean) {
  if (value === null) return "未取得";
  return (partial ? "≥ " : "") + (value / 1024 / 1024).toFixed(1) + " MiB";
}

export default function ResourceUsage() {
  const [snapshot, setSnapshot] = useState<ResourceSnapshot | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const active = useRef(false);
  const generation = useRef(0);
  const pending = useRef(false);
  const refresh = useCallback(async () => {
    if (pending.current || !active.current) return;
    const current = generation.current;
    pending.current = true;
    setBusy(true);
    try {
      const next = await invoke<ResourceSnapshot>("runtime_resource_status");
      if (!active.current || generation.current !== current) return;
      if (
        !next ||
        !Array.isArray(next.groups) ||
        !Number.isFinite(next.sampledAt)
      ) {
        throw new Error("资源快照无效");
      }
      setSnapshot(next);
      setError(null);
    } catch (cause) {
      if (!active.current || generation.current !== current) return;
      setSnapshot(null);
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      pending.current = false;
      if (active.current && generation.current === current) setBusy(false);
    }
  }, []);

  useEffect(() => {
    active.current = true;
    generation.current += 1;
    void refresh();
    const timer = window.setInterval(() => void refresh(), 3000);
    return () => {
      active.current = false;
      generation.current += 1;
      window.clearInterval(timer);
    };
  }, [refresh]);

  const groups = snapshot?.groups ?? [];
  const workbench = groups.filter(
    (group) => group.kind === "desktop" || group.kind === "daemon",
  );
  const agents = groups.filter(
    (group) => group.kind !== "desktop" && group.kind !== "daemon",
  );
  return (
    <>
      <div className="at-resource-heading">
        <h3>本机资源消耗</h3>
        <button
          type="button"
          className="at-subtle-button"
          disabled={busy}
          onClick={() => void refresh()}
        >
          更新资源
        </button>
      </div>
      {error ? (
        <p className="at-runtime-empty" role="alert">
          {error}
        </p>
      ) : null}
      {!snapshot ? (
        <p className="at-runtime-empty">
          {busy ? "正在采样资源…" : "暂无资源数据"}
        </p>
      ) : (
        <>
          <p className="at-runtime-empty">
            {new Date(snapshot.sampledAt).toLocaleTimeString("zh-CN", {
              hour12: false,
            })}{" "}
            · CPU 100% 为一个逻辑核心，内存为活跃进程驻留内存之和。
          </p>
          <ul className="at-runtime-workers" aria-label="工作台和 daemon 资源">
            {workbench.map((group) => (
              <ResourceRow key={group.id} group={group} />
            ))}
          </ul>
          <h3>Agent 子进程</h3>
          {!snapshot.agentScopeComplete ? (
            <p className="at-runtime-empty">
              部分 daemon 或 Agent 进程身份未核实，资源统计可能不完整。
            </p>
          ) : null}
          {agents.length === 0 ? (
            <p className="at-runtime-empty">当前没有已登记的 Agent 进程。</p>
          ) : (
            <ul className="at-runtime-workers" aria-label="Agent 资源">
              {agents.map((group) => (
                <ResourceRow key={group.id} group={group} />
              ))}
            </ul>
          )}
        </>
      )}
    </>
  );
}

function ResourceRow({ group }: { group: ResourceGroup }) {
  return (
    <li>
      <strong>{group.label}</strong>
      <span>
        CPU {cpuLabel(group.cpuPercent)} · 内存{" "}
        {memoryLabel(group.residentBytes, group.partial)}
      </span>
      <span>
        {group.processCount} 个进程{group.partial ? " · 采样不完整" : ""}
      </span>
    </li>
  );
}
