import DeliveryIcon from "./DeliveryIcon";
import type { RefObject } from "react";

export type WorkspacePage =
  | "sessions"
  | "work"
  | "manual"
  | "managedPlans"
  | "projects"
  | "team"
  | "chat"
  | "automation"
  | "settings";

export const destinations = [
  { page: "work", label: "工作", icon: "local" },
  { page: "team", label: "团队", icon: "team" },
  { page: "chat", label: "聊天", icon: "chat" },
  { page: "automation", label: "自动化", icon: "bolt" },
  { page: "sessions", label: "会话", icon: "terminal" },
] as const;

export default function WorkspaceRail({
  page,
  onNavigate,
  onCreate,
  onSearch,
  notice,
  workButton,
  workExpanded,
}: {
  page: WorkspacePage;
  onNavigate: (page: WorkspacePage) => void;
  onCreate: () => void;
  onSearch: () => void;
  notice: string;
  workButton: RefObject<HTMLButtonElement | null>;
  workExpanded?: boolean;
}) {
  return (
    <nav className="app-rail" aria-label="应用导航">
      <span className="app-rail-brand" title="AgentTerm" aria-label="AgentTerm">
        A
      </span>
      <button
        type="button"
        title="新建任务"
        aria-label="新建任务"
        onClick={onCreate}
      >
        <DeliveryIcon name="compose" />
      </button>
      <button
        type="button"
        title="全局搜索 (Ctrl / ⌘ K)"
        aria-label="全局搜索"
        onClick={onSearch}
      >
        <DeliveryIcon name="search" />
      </button>
      <div className="app-rail-modules">
        {destinations.map((item) => (
          <button
            type="button"
            key={item.page}
            ref={item.page === "work" ? workButton : undefined}
            aria-expanded={
              item.page === "work" && (page === "work" || page === "projects")
                ? workExpanded
                : undefined
            }
            aria-controls={
              item.page === "work" &&
              (page === "work" || page === "projects") &&
              workExpanded !== undefined
                ? "delivery-work-navigation"
                : undefined
            }
            aria-label={
              item.page === "sessions" && page !== "sessions"
                ? "返回会话"
                : item.label
            }
            title={item.page === "work" && notice ? notice : item.label}
            aria-current={
              (page === "manual" ||
              page === "projects" ||
              page === "managedPlans"
                ? "work"
                : page) === item.page
                ? "page"
                : undefined
            }
            onClick={() => onNavigate(item.page)}
          >
            <DeliveryIcon name={item.icon} />
            <small>{item.label}</small>
            {item.page === "work" && notice ? (
              <i aria-label="有任务待处理" />
            ) : null}
          </button>
        ))}
      </div>
      <button
        className="app-rail-settings"
        type="button"
        title="设置"
        aria-label="设置"
        aria-current={page === "settings" ? "page" : undefined}
        onClick={() => onNavigate("settings")}
      >
        <DeliveryIcon name="sliders" />
      </button>
    </nav>
  );
}
