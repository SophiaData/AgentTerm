// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import WorkPaneResize, { useWorkPaneResize } from "./WorkPaneResize";

const navKey = "agentterm.work.navigation-width.v1";
const propertiesKey = "agentterm.work.properties-width.v1";
const saved = new Map<string, string>();
const getItem = vi.fn((key: string) => saved.get(key) ?? null);
const setItem = vi.fn((key: string, value: string) => {
  saved.set(key, value);
});
const store = { getItem, setItem } as unknown as Storage;

let mainWidth = 1024;
let gridWidth = 1024;
const observers = new Set<() => void>();

function syncLayout() {
  act(() => {
    for (const measure of observers) measure();
  });
}

beforeEach(() => {
  mainWidth = gridWidth = 1024;
  saved.clear();
  getItem.mockClear();
  setItem.mockClear();
  vi.spyOn(window, "localStorage", "get").mockReturnValue(store);
  vi.stubGlobal("innerWidth", 1340);
  vi.spyOn(Element.prototype, "clientWidth", "get").mockImplementation(
    function (this: Element) {
      if (this.classList.contains("delivery-main")) return mainWidth;
      if (this.matches(".delivery-inspector, .task-submission-layout"))
        return gridWidth;
      return window.innerWidth;
    },
  );
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(private readonly measure: () => void) {}
      observe() {
        observers.add(this.measure);
      }
      disconnect() {
        observers.delete(this.measure);
      }
    },
  );
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function Workspace({
  nav = true,
  properties = true,
  submission = false,
  compact = false,
  onEscape,
}: {
  nav?: boolean;
  properties?: boolean;
  submission?: boolean;
  compact?: boolean;
  onEscape?: () => void;
}) {
  const panes = useWorkPaneResize();
  return (
    <section
      className="delivery-workspace"
      {...panes.rootProps}
      data-compact={compact || undefined}
      onKeyDown={(event) => {
        if (event.key === "Escape" && !event.defaultPrevented) onEscape?.();
      }}
    >
      <aside id="delivery-work-navigation" hidden={!nav} />
      {nav && !compact && (
        <WorkPaneResize
          {...panes.navigation}
          controls="delivery-work-navigation"
        />
      )}
      <div className="delivery-main">
        <section
          className="delivery-inspector"
          data-page
          data-properties={properties ? undefined : "hidden"}
        >
          <div
            className={
              submission ? "task-submission-layout" : "delivery-detail-page"
            }
          >
            <article />
            {properties && !compact && (
              <WorkPaneResize
                {...panes.properties}
                controls="task-properties"
              />
            )}
            <aside id="task-properties" hidden={!properties} />
          </div>
        </section>
      </div>
    </section>
  );
}

const navHandle = () => screen.getByRole("separator", { name: "工作导航宽度" });
const propHandle = () =>
  screen.getByRole("separator", { name: "任务属性宽度" });
const width = (handle: HTMLElement) =>
  Number(handle.getAttribute("aria-valuenow"));
const key = (handle: HTMLElement, value: string) =>
  fireEvent.keyDown(handle, { key: value });
const pointer = (clientX: number, pointerId = 5, pointerType = "mouse") => ({
  clientX,
  pointerId,
  pointerType,
  isPrimary: true,
  button: 0,
});

it("restores the two widths independently and clamps invalid or out-of-range stored values", () => {
  saved.set(navKey, "  ");
  saved.set(propertiesKey, "Infinity");
  const first = render(<Workspace />);
  expect(width(navHandle())).toBe(280);
  expect(width(propHandle())).toBe(400);
  expect(navHandle().getAttribute("aria-controls")).toBe(
    "delivery-work-navigation",
  );
  expect(propHandle().getAttribute("aria-orientation")).toBe("vertical");
  expect(propHandle().tabIndex).toBe(0);
  first.unmount();
  saved.set(navKey, "180");
  saved.set(propertiesKey, "500");
  render(<Workspace />);
  expect(width(navHandle())).toBe(200);
  expect(width(propHandle())).toBe(420);
  expect(setItem).not.toHaveBeenCalled();
});

it("moves the separator in the arrow direction, supports Home/End and ignores composing and modified keys", () => {
  const view = render(<Workspace />);
  const nav = navHandle();
  const props = propHandle();
  key(nav, "Home");
  expect(width(nav)).toBe(200);
  key(nav, "ArrowRight");
  expect(width(nav)).toBe(216);
  key(nav, "End");
  expect(width(nav)).toBe(320);
  key(nav, "ArrowLeft");
  expect(width(nav)).toBe(304);
  key(props, "End");
  expect(width(props)).toBe(420);
  key(props, "Home");
  expect(width(props)).toBe(260);
  key(props, "ArrowLeft");
  expect(width(props)).toBe(276);
  key(props, "ArrowRight");
  expect(width(props)).toBe(260);
  setItem.mockClear();
  fireEvent.keyDown(props, { key: "End", isComposing: true });
  fireEvent.keyDown(props, { key: "End", altKey: true });
  key(props, "Tab");
  expect(setItem).not.toHaveBeenCalled();
  view.unmount();
  render(<Workspace />);
  expect(width(navHandle())).toBe(304);
  expect(width(propHandle())).toBe(260);
});

it("keeps at least half the detail width for the content and preserves a wider preference across a narrow layout", () => {
  saved.set(propertiesKey, "420");
  render(<Workspace />);
  mainWidth = gridWidth = 750;
  syncLayout();
  expect(width(propHandle())).toBe(375);
  expect(propHandle().getAttribute("aria-valuemax")).toBe("375");
  key(propHandle(), "End");
  expect(setItem).not.toHaveBeenCalled();
  mainWidth = gridWidth = 720;
  syncLayout();
  expect(screen.queryByRole("separator", { name: "任务属性宽度" })).toBeNull();
  expect(navHandle()).toBeTruthy();
  mainWidth = gridWidth = 1000;
  syncLayout();
  expect(width(propHandle())).toBe(420);
  expect(setItem).not.toHaveBeenCalled();
});

it("starts keyboard resizing from the displayed integer track at both a wide and an odd-width detail", () => {
  const { container } = render(<Workspace />);
  const root = container.firstElementChild as HTMLElement;
  const track = () =>
    Math.min(
      parseInt(root.style.getPropertyValue("--work-properties-width")),
      Math.floor(gridWidth / 2),
    );
  expect([track(), width(propHandle())]).toEqual([400, 400]);
  key(propHandle(), "ArrowLeft");
  expect([track(), width(propHandle())]).toEqual([416, 416]);
  mainWidth = gridWidth = 751;
  // The key arrives before the resize observer reports the smaller layout.
  expect(track()).toBe(375);
  expect(saved.get(propertiesKey)).toBe("416");
  key(propHandle(), "ArrowRight");
  expect([track(), width(propHandle())]).toEqual([359, 359]);
  expect(saved.get(propertiesKey)).toBe("359");
});

it("tracks the primary touch outside the handle and commits only its final coordinate", () => {
  saved.set(propertiesKey, "320");
  const { container } = render(<Workspace />);
  const root = container.firstElementChild as HTMLElement;
  const handle = propHandle();
  fireEvent.pointerDown(handle, {
    ...pointer(750, 12, "touch"),
    isPrimary: false,
  });
  fireEvent.pointerDown(handle, { ...pointer(750), button: 2 });
  fireEvent.pointerMove(document, pointer(630));
  expect(width(handle)).toBe(320);
  fireEvent.pointerDown(handle, pointer(750, 12, "touch"));
  fireEvent.pointerMove(document, pointer(700, 12, "touch"));
  expect(width(handle)).toBe(370);
  expect(root.style.getPropertyValue("--work-properties-preview")).toBe(
    "370px",
  );
  expect(root.style.getPropertyValue("--work-properties-width")).toBe("320px");
  fireEvent.pointerMove(document, pointer(580, 13, "touch"));
  fireEvent.pointerUp(document, pointer(580, 13, "touch"));
  expect(width(handle)).toBe(370);
  expect(setItem).not.toHaveBeenCalled();
  fireEvent.pointerUp(document, pointer(615, 12, "touch"));
  expect(width(handle)).toBe(420);
  expect(root.style.getPropertyValue("--work-properties-preview")).toBe("");
  expect(root.style.getPropertyValue("--work-properties-width")).toBe("420px");
  expect(setItem.mock.calls).toEqual([[propertiesKey, "420"]]);
});

it.each(["pointercancel", "lostpointercapture", "Escape", "blur"])(
  "restores the last committed navigation width on %s and detaches late events",
  (cause) => {
    saved.set(navKey, "252");
    const onEscape = vi.fn();
    const { container } = render(<Workspace onEscape={onEscape} />);
    const nav = navHandle();
    const capture = vi.fn();
    const release = vi.fn();
    Object.assign(nav, {
      setPointerCapture: capture,
      releasePointerCapture: release,
      hasPointerCapture: () => true,
    });
    fireEvent.pointerDown(nav, pointer(400));
    fireEvent.pointerMove(document, pointer(460));
    expect(width(nav)).toBe(312);
    expect(capture).toHaveBeenCalledWith(5);
    switch (cause) {
      case "pointercancel":
        fireEvent.pointerCancel(document, pointer(460));
        break;
      case "lostpointercapture":
        fireEvent.lostPointerCapture(nav, pointer(460));
        break;
      case "Escape":
        key(nav, "Escape");
        break;
      default:
        fireEvent.blur(window);
    }
    fireEvent.pointerUp(document, pointer(460));
    expect(release).toHaveBeenCalledWith(5);
    expect(width(nav)).toBe(252);
    expect(
      (container.firstElementChild as HTMLElement).style.getPropertyValue(
        "--work-navigation-preview",
      ),
    ).toBe("");
    expect(setItem).not.toHaveBeenCalled();
    expect(onEscape).not.toHaveBeenCalled();
    key(nav, "Escape");
    expect(onEscape).toHaveBeenCalledOnce();
  },
);

it("hides both handles below the window breakpoint and drops a live drag when a sidebar or detail disappears", () => {
  const view = render(<Workspace />);
  const nav = navHandle();
  fireEvent.pointerDown(nav, pointer(200));
  fireEvent.pointerMove(document, pointer(236));
  vi.stubGlobal("innerWidth", 900);
  fireEvent(window, new Event("resize"));
  expect(screen.queryAllByRole("separator")).toHaveLength(0);
  fireEvent.pointerUp(document, pointer(236));
  vi.stubGlobal("innerWidth", 1150);
  fireEvent(window, new Event("resize"));
  expect(width(navHandle())).toBe(280);
  expect(width(propHandle())).toBe(400);
  fireEvent.pointerDown(propHandle(), pointer(800));
  fireEvent.pointerMove(document, pointer(755));
  view.rerender(<Workspace properties={false} />);
  fireEvent.pointerUp(document, pointer(755));
  view.rerender(<Workspace />);
  expect(width(propHandle())).toBe(400);
  expect(setItem).not.toHaveBeenCalled();
});

it("cancels a drag when its container stacks and uses the submission layout's 760px breakpoint", () => {
  const view = render(<Workspace submission />);
  fireEvent.pointerDown(propHandle(), pointer(800));
  fireEvent.pointerMove(document, pointer(780));
  mainWidth = gridWidth = 760;
  syncLayout();
  expect(screen.queryByRole("separator", { name: "任务属性宽度" })).toBeNull();
  fireEvent.pointerUp(document, pointer(780));
  mainWidth = gridWidth = 802;
  syncLayout();
  expect(width(propHandle())).toBe(400);
  key(propHandle(), "End");
  expect(saved.get(propertiesKey)).toBe("401");
  view.rerender(<Workspace compact />);
  expect(screen.queryAllByRole("separator")).toHaveLength(0);
});

it("discards a pointer-up delivered after layout narrows but before the resize observer fires", () => {
  render(<Workspace />);
  fireEvent.pointerDown(propHandle(), pointer(810));
  fireEvent.pointerMove(document, pointer(780));
  mainWidth = gridWidth = 700;
  fireEvent.pointerUp(document, pointer(780));
  expect(setItem).not.toHaveBeenCalled();
  syncLayout();
  expect(screen.queryByRole("separator", { name: "任务属性宽度" })).toBeNull();
  mainWidth = gridWidth = 960;
  syncLayout();
  expect(width(propHandle())).toBe(400);
});

it("can keep resizing and restore the session preference when browser storage is blocked", () => {
  const denied = vi
    .spyOn(window, "localStorage", "get")
    .mockImplementation(() => {
      throw new DOMException("Blocked", "SecurityError");
    });
  const first = render(<Workspace />);
  key(navHandle(), "ArrowRight");
  first.unmount();
  const next = render(<Workspace />);
  expect(width(navHandle())).toBe(296);
  denied.mockReturnValue(store);
  setItem.mockImplementationOnce(() => {
    throw new DOMException("Full", "QuotaExceededError");
  });
  key(propHandle(), "ArrowLeft");
  next.unmount();
  render(<Workspace />);
  expect(width(navHandle())).toBe(296);
  expect(width(propHandle())).toBe(416);
  key(navHandle(), "Home");
  key(propHandle(), "Home");
  expect([saved.get(navKey), saved.get(propertiesKey)]).toEqual(["200", "260"]);
});
