import { describe, expect, it } from "vitest";
import { computeFeedWindow, FEED_ENTRY_ESTIMATE_HEIGHT } from "./feedWindow";

/** Height produced by a window: lead spacer + rendered rows + gaps + tail. */
function windowHeight(
  keys: readonly string[],
  heights: ReadonlyMap<string, number>,
  window: ReturnType<typeof computeFeedWindow>,
  gap: number,
) {
  const rendered = keys.slice(window.start, window.end);
  let total = 0;
  const parts: number[] = [];
  if (window.start > 0) parts.push(window.lead);
  for (const key of rendered) {
    parts.push(heights.get(key) ?? FEED_ENTRY_ESTIMATE_HEIGHT);
  }
  if (window.end < keys.length) parts.push(window.tail);
  total = parts.reduce((sum, part) => sum + part, 0);
  total += Math.max(0, parts.length - 1) * gap;
  return total;
}

function contentHeight(
  keys: readonly string[],
  heights: ReadonlyMap<string, number>,
  gap: number,
) {
  return (
    keys.reduce(
      (sum, key) => sum + (heights.get(key) ?? FEED_ENTRY_ESTIMATE_HEIGHT),
      0,
    ) +
    Math.max(0, keys.length - 1) * gap
  );
}

describe("computeFeedWindow", () => {
  it("returns an empty window for an empty feed", () => {
    expect(computeFeedWindow([], new Map(), 0, 500, 14, 6)).toEqual({
      start: 0,
      end: 0,
      lead: 0,
      tail: 0,
    });
  });

  it("uses each measured row height instead of a scrollHeight / count average", () => {
    const keys = ["a", "b", "c", "d", "e"];
    const heights = new Map([
      ["a", 100],
      ["b", 50],
      ["c", 50],
      ["d", 50],
      ["e", 50],
    ]);
    const window = computeFeedWindow(keys, heights, 130, 60, 10, 1);
    expect(window).toEqual({ start: 0, end: 4, lead: 0, tail: 50 });
    expect(windowHeight(keys, heights, window, 10)).toBe(
      contentHeight(keys, heights, 10),
    );
  });

  it("falls back to the estimate for rows that have not been measured yet", () => {
    const keys = ["a", "b", "c"];
    const heights = new Map([["b", 100]]);
    const window = computeFeedWindow(keys, heights, 0, 100, 10, 0);
    expect(window.start).toBe(0);
    expect(window.end).toBe(2);
    expect(window.lead).toBe(0);
    expect(window.tail).toBe(FEED_ENTRY_ESTIMATE_HEIGHT);
    expect(windowHeight(keys, heights, window, 10)).toBe(
      contentHeight(keys, heights, 10),
    );
  });

  it("clamps at the bottom and keeps the total height when scrolled past the end", () => {
    const keys = ["a", "b", "c", "d", "e"];
    const heights = new Map([
      ["a", 100],
      ["b", 50],
      ["c", 50],
      ["d", 50],
      ["e", 50],
    ]);
    const window = computeFeedWindow(keys, heights, 1000, 60, 10, 1);
    expect(window.end).toBe(5);
    expect(window.start).toBe(3);
    expect(window.tail).toBe(0);
    expect(window.lead).toBe(220);
    expect(windowHeight(keys, heights, window, 10)).toBe(
      contentHeight(keys, heights, 10),
    );
  });

  it("applies the overscan on both sides of the viewport", () => {
    const keys = Array.from({ length: 20 }, (_, index) => `k${index}`);
    const heights = new Map(keys.map((key) => [key, 30]));
    const window = computeFeedWindow(keys, heights, 400, 100, 10, 2);
    expect(window.start).toBe(8);
    expect(window.end).toBe(15);
    expect(window.lead).toBe(310);
    expect(window.tail).toBe(190);
    expect(windowHeight(keys, heights, window, 10)).toBe(
      contentHeight(keys, heights, 10),
    );
  });
});
