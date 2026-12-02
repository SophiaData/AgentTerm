import {
  useCallback,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent,
  type PointerEvent as ReactPointerEvent,
} from "react";
import "./WorkPaneResize.css";

const panes = {
  navigation: {
    initial: 280,
    min: 200,
    max: 320,
    direction: 1,
    label: "工作导航宽度",
  },
  properties: {
    initial: 400,
    min: 260,
    max: 420,
    direction: -1,
    label: "任务属性宽度",
  },
} as const;
type Pane = keyof typeof panes;
type Widths = Record<Pane, number>;
type Bounds = { available: boolean; max: number; gridWidth: number };
type HandleProps = {
  pane: Pane;
  width: number;
  onCommit: (pane: Pane, width: number) => void;
  controls?: string;
};

const unsavedWidths = new Map<Pane, number>();
const storageKey = (pane: Pane) => `agentterm.work.${pane}-width.v1`;

function clamp(value: number, min: number, max: number) {
  return Math.min(max, Math.max(min, Math.round(value)));
}

function readWidth(pane: Pane) {
  const pending = unsavedWidths.get(pane);
  if (pending !== undefined) return pending;
  const { min, max, initial } = panes[pane];
  try {
    const raw = window.localStorage.getItem(storageKey(pane));
    if (raw?.trim() && Number.isFinite(Number(raw)))
      return clamp(Number(raw), min, max);
  } catch {
    // The WebView can deny access even to the localStorage getter.
  }
  return initial;
}

/** Spread rootProps on .delivery-workspace; mount each handle at its pane edge. */
export function useWorkPaneResize() {
  const [widths, setWidths] = useState<Widths>(() => ({
    navigation: readWidth("navigation"),
    properties: readWidth("properties"),
  }));
  const commit = useCallback((pane: Pane, width: number) => {
    setWidths((previous) => ({ ...previous, [pane]: width }));
    try {
      window.localStorage.setItem(storageKey(pane), String(width));
      unsavedWidths.delete(pane);
    } catch {
      // Keep the user's last choice across remounts in the current session.
      unsavedWidths.set(pane, width);
    }
  }, []);
  const style: CSSProperties & Record<`--work-${Pane}-width`, string> = {
    "--work-navigation-width": `${widths.navigation}px`,
    "--work-properties-width": `${widths.properties}px`,
  };
  return {
    rootProps: { "data-work-pane-resize": "", style },
    navigation: {
      pane: "navigation" as const,
      width: widths.navigation,
      onCommit: commit,
    },
    properties: {
      pane: "properties" as const,
      width: widths.properties,
      onCommit: commit,
    },
  };
}

export default function WorkPaneResize({
  pane,
  width,
  onCommit,
  controls,
}: HandleProps) {
  const config = panes[pane];
  const element = useRef<HTMLDivElement>(null);
  const cancelDrag = useRef<(() => void) | null>(null);
  const measureNow = useRef<(() => Bounds) | null>(null);
  const [layout, setLayout] = useState<{ available: boolean; max: number }>({
    available: false,
    max: config.max,
  });
  const [preview, setPreview] = useState<number | null>(null);
  const effectiveWidth = clamp(width, config.min, layout.max);

  useLayoutEffect(() => {
    const handle = element.current;
    const root = handle?.closest<HTMLElement>("[data-work-pane-resize]");
    if (!handle || !root) return;
    const grid =
      pane === "properties"
        ? handle.closest<HTMLElement>(
            ".task-submission-layout, .delivery-inspector[data-page]",
          )
        : root;
    if (!grid) return;
    const main = grid.closest<HTMLElement>(".delivery-main") ?? grid;
    const breakpoint = grid.classList.contains("task-submission-layout")
      ? 760
      : 720;
    let previousWidth = grid.clientWidth;
    const measure = () => {
      const gridWidth = grid.clientWidth;
      const available =
        window.innerWidth > 900 &&
        !root.hasAttribute("data-compact") &&
        gridWidth > 0 &&
        (pane === "navigation" ||
          (main.clientWidth > breakpoint && gridWidth >= config.min * 2));
      const max =
        pane === "navigation"
          ? config.max
          : clamp(Math.floor(gridWidth / 2), config.min, config.max);
      if (!available || gridWidth !== previousWidth) cancelDrag.current?.();
      previousWidth = gridWidth;
      setLayout((previous) =>
        previous.available === available && previous.max === max
          ? previous
          : { available, max },
      );
      return { available, max, gridWidth };
    };
    measureNow.current = measure;
    measure();
    const observer =
      typeof ResizeObserver !== "undefined"
        ? new ResizeObserver(measure)
        : undefined;
    observer?.observe(grid);
    if (main !== grid) observer?.observe(main);
    const show = () => {
      if (!document.hidden) measure();
    };
    window.addEventListener("resize", measure);
    document.addEventListener("visibilitychange", show);
    return () => {
      observer?.disconnect();
      window.removeEventListener("resize", measure);
      document.removeEventListener("visibilitychange", show);
      cancelDrag.current?.();
      measureNow.current = null;
    };
  }, [pane, config]);

  function beginDrag(event: ReactPointerEvent<HTMLDivElement>) {
    if (cancelDrag.current || !event.isPrimary || event.button !== 0) return;
    const handle = event.currentTarget;
    const root = handle.closest<HTMLElement>("[data-work-pane-resize]");
    const bounds = measureNow.current?.();
    if (!root || !bounds?.available) return;
    event.preventDefault();
    handle.focus({ preventScroll: true });
    const { pointerId, clientX: startX } = event;
    const startWidth = clamp(width, config.min, bounds.max);
    const property = `--work-${pane}-preview`;
    let latest = startWidth;
    const widthAt = (x: number) =>
      clamp(
        startWidth + config.direction * (x - startX),
        config.min,
        bounds.max,
      );
    const move = (next: PointerEvent) => {
      if (next.pointerId !== pointerId) return;
      latest = widthAt(next.clientX);
      root.style.setProperty(property, `${latest}px`);
      setPreview(latest);
    };
    const up = (next: PointerEvent) => {
      if (next.pointerId !== pointerId) return;
      latest = widthAt(next.clientX);
      finish(true);
    };
    const interrupted = (next: PointerEvent) => {
      if (next.pointerId === pointerId) cancel();
    };
    const escape = (key: globalThis.KeyboardEvent) => {
      if (key.key !== "Escape" || key.isComposing) return;
      key.preventDefault();
      key.stopPropagation();
      cancel();
    };
    const visibility = () => {
      if (document.hidden) cancel();
    };
    const finish = (save: boolean) => {
      cancelDrag.current = null;
      document.removeEventListener("pointermove", move);
      document.removeEventListener("pointerup", up);
      document.removeEventListener("pointercancel", interrupted);
      document.removeEventListener("keydown", escape, true);
      document.removeEventListener("visibilitychange", visibility);
      window.removeEventListener("blur", cancel);
      handle.removeEventListener("lostpointercapture", interrupted);
      if (handle.hasPointerCapture?.(pointerId))
        handle.releasePointerCapture(pointerId);
      root.style.removeProperty(property);
      setPreview(null);
      if (save && latest !== startWidth) {
        const current = measureNow.current?.();
        if (current?.available && current.gridWidth === bounds.gridWidth)
          onCommit(pane, latest);
      }
    };
    const cancel = () => finish(false);
    cancelDrag.current = cancel;
    document.addEventListener("pointermove", move);
    document.addEventListener("pointerup", up);
    document.addEventListener("pointercancel", interrupted);
    document.addEventListener("keydown", escape, true);
    document.addEventListener("visibilitychange", visibility);
    window.addEventListener("blur", cancel);
    handle.addEventListener("lostpointercapture", interrupted);
    try {
      handle.setPointerCapture?.(pointerId);
    } catch {
      // Document listeners also track the gesture when capture is unavailable.
    }
  }

  function resizeWithKey(event: KeyboardEvent<HTMLDivElement>) {
    if (
      cancelDrag.current ||
      event.nativeEvent.isComposing ||
      event.altKey ||
      event.metaKey ||
      event.ctrlKey
    )
      return;
    const bounds = measureNow.current?.();
    if (!bounds?.available) return;
    const current = clamp(width, config.min, bounds.max);
    let next: number;
    switch (event.key) {
      case "Home":
        next = config.min;
        break;
      case "End":
        next = bounds.max;
        break;
      case "ArrowLeft":
        next = current - 16 * config.direction;
        break;
      case "ArrowRight":
        next = current + 16 * config.direction;
        break;
      default:
        return;
    }
    event.preventDefault();
    event.stopPropagation();
    next = clamp(next, config.min, bounds.max);
    if (next !== current) onCommit(pane, next);
  }

  const now = preview ?? effectiveWidth;
  return (
    <div
      ref={element}
      className="work-pane-resize"
      data-pane={pane}
      data-dragging={preview !== null || undefined}
      hidden={!layout.available}
      role="separator"
      tabIndex={0}
      aria-orientation="vertical"
      aria-label={config.label}
      aria-controls={controls}
      aria-valuemin={config.min}
      aria-valuemax={layout.max}
      aria-valuenow={now}
      aria-valuetext={`${now} 像素`}
      onFocus={() => measureNow.current?.()}
      onPointerDown={beginDrag}
      onKeyDown={resizeWithKey}
    />
  );
}
