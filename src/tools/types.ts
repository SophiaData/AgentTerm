export type ToolState =
  | { kind: "installed"; path: string; version: string | null }
  | { kind: "missing" }
  | { kind: "notExecutable"; reason: string };

export type ToolStatus = {
  id: string;
  name: string;
  state: ToolState;
};

export function badgeLabel(state: ToolState): string {
  switch (state.kind) {
    case "installed":
      return "已安装";
    case "missing":
      return "未安装";
    case "notExecutable":
      return "无法执行";
  }
}

export function detailText(state: ToolState): string {
  switch (state.kind) {
    case "installed":
      return state.version ? `版本 ${state.version}` : `已找到：${state.path}`;
    case "missing":
      return "未在 PATH 或常见安装目录中找到";
    case "notExecutable":
      return state.reason;
  }
}

export type AgyQuotaWindow = {
  window: string;
  name: string;
  remainingPercent: number;
  resetTime?: string | null;
  description?: string | null;
};

export type AgyQuotaGroup = {
  name: string;
  description?: string | null;
  fiveHour?: AgyQuotaWindow | null;
  weekly?: AgyQuotaWindow | null;
};

export type AgyQuotaSnapshot = {
  groups: AgyQuotaGroup[];
  fetchedAtMs: number;
};

function formatResetTime(raw?: string | null): string {
  if (!raw) return "";
  const parsed = new Date(raw);
  if (Number.isNaN(parsed.getTime())) return raw;
  return parsed.toLocaleString(undefined, {
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  });
}

export function primaryQuotaGroup(
  quota: AgyQuotaSnapshot,
): AgyQuotaGroup | null {
  return (
    quota.groups.find((group) => group.fiveHour || group.weekly) ??
    quota.groups[0] ??
    null
  );
}

export function lowestQuotaPercent(quota: AgyQuotaSnapshot): number | null {
  const group = primaryQuotaGroup(quota);
  if (!group) return null;
  const values = [
    group.fiveHour?.remainingPercent,
    group.weekly?.remainingPercent,
  ].filter((value): value is number => typeof value === "number");
  return values.length ? Math.min(...values) : null;
}

export function formatAgyQuotaSummary(quota: AgyQuotaSnapshot): string {
  const group = primaryQuotaGroup(quota);
  if (!group) return "Agy 限额";
  const parts: string[] = [];
  if (group.fiveHour) parts.push(`5h ${group.fiveHour.remainingPercent}%`);
  if (group.weekly) parts.push(`周 ${group.weekly.remainingPercent}%`);
  return parts.length ? `Agy 限额 · ${parts.join(" · ")}` : "Agy 限额";
}

export function formatAgyQuotaTooltip(quota: AgyQuotaSnapshot): string {
  const lines: string[] = [];
  for (const group of quota.groups) {
    const header = group.description
      ? `${group.name}（${group.description}）`
      : group.name;
    lines.push(header);
    if (group.fiveHour) {
      const reset = formatResetTime(group.fiveHour.resetTime);
      lines.push(
        `5 小时剩余：${group.fiveHour.remainingPercent}%${reset ? `（${reset} 重置）` : ""}`,
      );
    }
    if (group.weekly) {
      const reset = formatResetTime(group.weekly.resetTime);
      lines.push(
        `周限额剩余：${group.weekly.remainingPercent}%${reset ? `（${reset} 重置）` : ""}`,
      );
    }
  }
  lines.push("点击刷新限额");
  return lines.join("\n");
}
