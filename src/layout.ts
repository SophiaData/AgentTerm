export const LAYOUT_STORAGE_KEY = "agentterm-layout";
export const DEFAULT_SIDEBAR_WIDTH = 236;
export const DEFAULT_SIDE_WIDTH = 420;
export const MIN_SIDEBAR_WIDTH = 120;
export const MAX_SIDEBAR_WIDTH = 600;
export const MIN_SIDE_WIDTH = 240;
export const MAX_SIDE_WIDTH = 900;
const RAIL_WIDTH = 56;
const MIN_DOCKED_MAIN_WIDTH = 480;
const OVERLAY_MAX_WIDTH = 1359;

export function resolvePanelLayout({
  viewportWidth,
  sidebarWidth,
  sideWidth,
  sidebarVisible,
  drawerVisible,
}: {
  viewportWidth: number;
  sidebarWidth: number;
  sideWidth: number;
  sidebarVisible: boolean;
  drawerVisible: boolean;
}) {
  const docked = drawerVisible && viewportWidth > OVERLAY_MAX_WIDTH;
  const available = viewportWidth - RAIL_WIDTH;
  const sidebarMax =
    docked && sidebarVisible
      ? Math.min(
          MAX_SIDEBAR_WIDTH,
          Math.floor(available - MIN_DOCKED_MAIN_WIDTH - MIN_SIDE_WIDTH),
        )
      : MAX_SIDEBAR_WIDTH;
  const sidebar = Math.min(sidebarWidth, sidebarMax);
  const sidebarSpace = sidebarVisible ? sidebar : 0;
  const drawerBudget = docked
    ? available - sidebarSpace - MIN_DOCKED_MAIN_WIDTH
    : available;
  const drawerMax = Math.max(
    0,
    Math.min(MAX_SIDE_WIDTH, Math.floor(drawerBudget)),
  );
  return {
    sidebar,
    sidebarMax,
    drawer: Math.min(sideWidth, drawerMax),
    drawerMax,
  };
}

export type StoredLayout = {
  sidebarWidth: number;
  sideWidth: number;
  filesOpen: boolean;
  projectId: string | null;
};

function boundedNumber(value: unknown, minimum: number, maximum: number) {
  return typeof value === "number" &&
    Number.isFinite(value) &&
    value >= minimum &&
    value <= maximum
    ? value
    : null;
}

export function parseStoredLayout(raw: string | null): StoredLayout | null {
  if (!raw) return null;
  try {
    const value = JSON.parse(raw) as Record<string, unknown>;
    if (!value || value.version !== 2) return null;
    const sidebarWidth = boundedNumber(
      value.sidebarWidth,
      MIN_SIDEBAR_WIDTH,
      MAX_SIDEBAR_WIDTH,
    );
    const sideWidth = boundedNumber(
      value.sideWidth,
      MIN_SIDE_WIDTH,
      MAX_SIDE_WIDTH,
    );
    if (
      sidebarWidth === null ||
      sideWidth === null ||
      typeof value.filesOpen !== "boolean" ||
      (value.projectId !== null && typeof value.projectId !== "string")
    ) {
      return null;
    }
    return {
      sidebarWidth,
      sideWidth,
      filesOpen: value.filesOpen,
      projectId: value.projectId as string | null,
    };
  } catch {
    return null;
  }
}

export function loadStoredLayout(): StoredLayout | null {
  try {
    const raw = localStorage.getItem(LAYOUT_STORAGE_KEY);
    const parsed = parseStoredLayout(raw);
    if (raw && !parsed) localStorage.removeItem(LAYOUT_STORAGE_KEY);
    return parsed;
  } catch {
    return null;
  }
}

export function saveStoredLayout(layout: StoredLayout): void {
  try {
    localStorage.setItem(
      LAYOUT_STORAGE_KEY,
      JSON.stringify({ version: 2, ...layout }),
    );
  } catch {
    // Layout persistence is optional; the current in-memory layout still works.
  }
}
