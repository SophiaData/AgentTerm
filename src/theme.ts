import type { ITheme } from "@xterm/xterm";

export type ThemeId = "dark" | "light" | "nord" | "warm" | "forest";

export type ThemeTokens = {
  app: string;
  rail: string;
  sidebar: string;
  canvas: string;
  surface: string;
  elevated: string;
  active: string;
  borderSubtle: string;
  borderDefault: string;
  borderStrong: string;
  textPrimary: string;
  textSecondary: string;
  textMuted: string;
  accent: string;
  onAccent: string;
  statusOk: string;
  statusInfo: string;
  statusWarn: string;
  statusErr: string;
  diffAddBg: string;
  diffAddFg: string;
  diffDelBg: string;
  diffDelFg: string;
  canvasDot: string;
};

export type ThemePreset = {
  id: ThemeId;
  name: string;
  description: string;
  swatch: string;
  tokens: ThemeTokens;
  terminal: ITheme;
};

export const THEME_STORAGE_KEY = "agentterm-theme";
export const DEFAULT_THEME_ID: ThemeId = "dark";

export const THEME_TOKEN_CSS_VARIABLES: Record<keyof ThemeTokens, string> = {
  app: "--at-surface-app",
  rail: "--at-surface-rail",
  sidebar: "--at-surface-sidebar",
  canvas: "--at-surface-canvas",
  surface: "--at-surface",
  elevated: "--at-surface-elevated",
  active: "--at-surface-active",
  borderSubtle: "--at-border-subtle",
  borderDefault: "--at-border-default",
  borderStrong: "--at-border-strong",
  textPrimary: "--at-text-primary",
  textSecondary: "--at-text-secondary",
  textMuted: "--at-text-tertiary",
  accent: "--at-accent",
  onAccent: "--at-on-accent",
  statusOk: "--at-status-ok",
  statusInfo: "--at-status-info",
  statusWarn: "--at-status-warn",
  statusErr: "--at-status-err",
  diffAddBg: "--at-diff-add-bg",
  diffAddFg: "--at-diff-add-fg",
  diffDelBg: "--at-diff-del-bg",
  diffDelFg: "--at-diff-del-fg",
  canvasDot: "--at-canvas-dot",
};

export const THEMES: readonly ThemePreset[] = [
  {
    id: "dark",
    name: "Obsidian",
    description: "石墨黑与单一雾白强调",
    swatch: "#0D0E11",
    tokens: {
      app: "#0D0E11",
      rail: "#0F1115",
      sidebar: "#121419",
      canvas: "#0B0C0F",
      surface: "#161920",
      elevated: "#1D212A",
      active: "#232833",
      borderSubtle: "#1F242E",
      borderDefault: "#2A303C",
      borderStrong: "#3C4454",
      textPrimary: "#ECEEF2",
      textSecondary: "#B4BAC6",
      textMuted: "#8B93A4",
      accent: "#ECEEF2",
      onAccent: "#0D0E11",
      statusOk: "#34D399",
      statusInfo: "#22D3EE",
      statusWarn: "#FBBF24",
      statusErr: "#F87171",
      diffAddBg: "#11281E",
      diffAddFg: "#6EE7B7",
      diffDelBg: "#2B1418",
      diffDelFg: "#FDA4AF",
      canvasDot: "#252A35",
    },
    terminal: {
      background: "#0B0C0F",
      foreground: "#ECEEF2",
      cursor: "#ECEEF2",
      cursorAccent: "#0B0C0F",
      selectionBackground: "#2A303C",
      black: "#1F242E",
      red: "#F87171",
      green: "#34D399",
      yellow: "#FBBF24",
      blue: "#7DD3FC",
      magenta: "#F0ABFC",
      cyan: "#22D3EE",
      white: "#B4BAC6",
      brightBlack: "#8B93A4",
      brightRed: "#FCA5A5",
      brightGreen: "#6EE7B7",
      brightYellow: "#FDE68A",
      brightBlue: "#BAE6FD",
      brightMagenta: "#F5D0FE",
      brightCyan: "#67E8F9",
      brightWhite: "#FFFFFF",
    },
  },
  {
    id: "light",
    name: "Paper Light",
    description: "纸白留白与高对比墨色",
    swatch: "#F4F5F7",
    tokens: {
      app: "#F4F5F7",
      rail: "#ECEEF2",
      sidebar: "#F8F9FB",
      canvas: "#F4F5F7",
      surface: "#FFFFFF",
      elevated: "#FFFFFF",
      active: "#E6E9EF",
      borderSubtle: "#E5E8EE",
      borderDefault: "#D4D8E0",
      borderStrong: "#B8BFCC",
      textPrimary: "#111318",
      textSecondary: "#3F4652",
      textMuted: "#5E6675",
      accent: "#111318",
      onAccent: "#FFFFFF",
      statusOk: "#047857",
      statusInfo: "#0E7490",
      statusWarn: "#B45309",
      statusErr: "#B91C1C",
      diffAddBg: "#E7F8EF",
      diffAddFg: "#065F46",
      diffDelBg: "#FDECEC",
      diffDelFg: "#9F1239",
      canvasDot: "#D7DCE4",
    },
    terminal: {
      background: "#FFFFFF",
      foreground: "#111318",
      cursor: "#111318",
      cursorAccent: "#FFFFFF",
      selectionBackground: "#D7DCE4",
      black: "#111318",
      red: "#B91C1C",
      green: "#047857",
      yellow: "#B45309",
      blue: "#0E7490",
      magenta: "#86198F",
      cyan: "#0E7490",
      white: "#5E6675",
      brightBlack: "#5E6675",
      brightRed: "#DC2626",
      brightGreen: "#059669",
      brightYellow: "#D97706",
      brightBlue: "#0284C7",
      brightMagenta: "#A21CAF",
      brightCyan: "#0891B2",
      brightWhite: "#111318",
    },
  },
  {
    id: "nord",
    name: "Nord",
    description: "低对比冷灰蓝与冰蓝点缀",
    swatch: "#242933",
    tokens: {
      app: "#242933",
      rail: "#20252E",
      sidebar: "#292E39",
      canvas: "#222730",
      surface: "#2E3440",
      elevated: "#3B4252",
      active: "#3B4252",
      borderSubtle: "#383F4E",
      borderDefault: "#434C5E",
      borderStrong: "#566177",
      textPrimary: "#ECEFF4",
      textSecondary: "#C8D0DE",
      textMuted: "#9AA5B8",
      accent: "#88C0D0",
      onAccent: "#111318",
      statusOk: "#A3BE8C",
      statusInfo: "#88C0D0",
      statusWarn: "#EBCB8B",
      statusErr: "#F08A93",
      diffAddBg: "#273832",
      diffAddFg: "#A3BE8C",
      diffDelBg: "#3D2930",
      diffDelFg: "#F0A4AC",
      canvasDot: "#394150",
    },
    terminal: {
      background: "#222730",
      foreground: "#ECEFF4",
      cursor: "#88c0d0",
      cursorAccent: "#222730",
      selectionBackground: "#434c5e",
      black: "#3b4252",
      red: "#F08A93",
      green: "#a3be8c",
      yellow: "#ebcb8b",
      blue: "#81a1c1",
      magenta: "#b48ead",
      cyan: "#88c0d0",
      white: "#C8D0DE",
      brightBlack: "#9AA5B8",
      brightRed: "#F0A4AC",
      brightGreen: "#b5cfa0",
      brightYellow: "#f0d59e",
      brightBlue: "#8fbcbb",
      brightMagenta: "#c8a3c1",
      brightCyan: "#9dd0df",
      brightWhite: "#eceff4",
    },
  },
  {
    id: "warm",
    name: "Warm Gray",
    description: "纸张暖灰与克制的炭黑强调",
    swatch: "#F3F1ED",
    tokens: {
      app: "#F3F1ED",
      rail: "#EBE7E0",
      sidebar: "#F7F5F1",
      canvas: "#F3F1ED",
      surface: "#FDFCFA",
      elevated: "#FFFFFF",
      active: "#E8E3DA",
      borderSubtle: "#E5E0D7",
      borderDefault: "#D5CEC2",
      borderStrong: "#B8AFA2",
      textPrimary: "#1C1917",
      textSecondary: "#44403C",
      textMuted: "#665F58",
      accent: "#292524",
      onAccent: "#FDFCFA",
      statusOk: "#15803D",
      statusInfo: "#0F766E",
      statusWarn: "#A16207",
      statusErr: "#B91C1C",
      diffAddBg: "#E8F4EC",
      diffAddFg: "#14532D",
      diffDelBg: "#FAECEA",
      diffDelFg: "#881337",
      canvasDot: "#D8D1C6",
    },
    terminal: {
      background: "#FDFCFA",
      foreground: "#1C1917",
      cursor: "#292524",
      cursorAccent: "#FDFCFA",
      selectionBackground: "#D8D1C6",
      black: "#1C1917",
      red: "#B91C1C",
      green: "#15803D",
      yellow: "#A16207",
      blue: "#0F766E",
      magenta: "#86198F",
      cyan: "#0F766E",
      white: "#665F58",
      brightBlack: "#665F58",
      brightRed: "#DC2626",
      brightGreen: "#16A34A",
      brightYellow: "#CA8A04",
      brightBlue: "#0D9488",
      brightMagenta: "#A21CAF",
      brightCyan: "#0891B2",
      brightWhite: "#1C1917",
    },
  },
  {
    id: "forest",
    name: "Forest",
    description: "深松墨与极克制的绿色点缀",
    swatch: "#0D1411",
    tokens: {
      app: "#0D1411",
      rail: "#0F1713",
      sidebar: "#121C17",
      canvas: "#0B110E",
      surface: "#16231D",
      elevated: "#1D2E26",
      active: "#22362C",
      borderSubtle: "#1F3128",
      borderDefault: "#2A4135",
      borderStrong: "#3B5A49",
      textPrimary: "#E7F0EB",
      textSecondary: "#B2C4BA",
      textMuted: "#879E92",
      accent: "#4ADE80",
      onAccent: "#0B110E",
      statusOk: "#4ADE80",
      statusInfo: "#2DD4BF",
      statusWarn: "#FACC15",
      statusErr: "#F87171",
      diffAddBg: "#142E22",
      diffAddFg: "#6EE7B7",
      diffDelBg: "#2F181C",
      diffDelFg: "#FCA5A5",
      canvasDot: "#22362C",
    },
    terminal: {
      background: "#0B110E",
      foreground: "#E7F0EB",
      cursor: "#4ADE80",
      cursorAccent: "#0B110E",
      selectionBackground: "#22362C",
      black: "#1F3128",
      red: "#F87171",
      green: "#4ADE80",
      yellow: "#FACC15",
      blue: "#60A5FA",
      magenta: "#C084FC",
      cyan: "#2DD4BF",
      white: "#B2C4BA",
      brightBlack: "#879E92",
      brightRed: "#FCA5A5",
      brightGreen: "#86EFAC",
      brightYellow: "#FDE047",
      brightBlue: "#93C5FD",
      brightMagenta: "#D8B4FE",
      brightCyan: "#5EEAD4",
      brightWhite: "#F8FAFC",
    },
  },
];

export function isThemeId(value: unknown): value is ThemeId {
  return THEMES.some((theme) => theme.id === value);
}

export function getThemePreset(id: ThemeId): ThemePreset {
  return THEMES.find((theme) => theme.id === id) ?? THEMES[0];
}

export function parseStoredTheme(raw: string | null): ThemeId {
  return isThemeId(raw) ? raw : DEFAULT_THEME_ID;
}

export function loadStoredTheme(): ThemeId {
  try {
    const raw = localStorage.getItem(THEME_STORAGE_KEY);
    if (raw === null) return DEFAULT_THEME_ID;
    if (isThemeId(raw)) return raw;
    localStorage.removeItem(THEME_STORAGE_KEY);
    return DEFAULT_THEME_ID;
  } catch {
    return DEFAULT_THEME_ID;
  }
}

export function saveStoredTheme(id: ThemeId): void {
  try {
    localStorage.setItem(THEME_STORAGE_KEY, id);
  } catch {
    // Theme persistence is optional; the in-memory theme still applies.
  }
}

export function applyDocumentTheme(id: ThemeId): void {
  if (typeof document === "undefined") return;
  const preset = getThemePreset(id);
  const root = document.documentElement;
  root.dataset.theme = id;
  root.style.colorScheme = id === "light" || id === "warm" ? "light" : "dark";
  const meta = document.querySelector<HTMLMetaElement>(
    'meta[name="theme-color"]',
  );
  if (meta) meta.content = preset.tokens.app;
  for (const [key, variable] of Object.entries(THEME_TOKEN_CSS_VARIABLES)) {
    root.style.setProperty(variable, preset.tokens[key as keyof ThemeTokens]);
  }
}
