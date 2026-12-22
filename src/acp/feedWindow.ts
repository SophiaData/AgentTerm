/** Row height assumed until a row has actually been measured. */
export const FEED_ENTRY_ESTIMATE_HEIGHT = 56;

export type FeedWindow = {
  start: number;
  end: number;
  /** Height of the spacer that stands in for the rows above the window. */
  lead: number;
  /** Height of the spacer that stands in for the rows below the window. */
  tail: number;
};

/**
 * Computes the slice of a variable-height feed that intersects the viewport.
 * Every row has its own measured height (unknown rows fall back to the estimate);
 * offsets add the flex row gap so the spacer heights reproduce the real scroll
 * height without using scrollHeight / rowCount as a fake average.
 */
export function computeFeedWindow(
  keys: readonly string[],
  heights: ReadonlyMap<string, number>,
  scrollTop: number,
  viewportHeight: number,
  gap: number,
  overscan: number,
): FeedWindow {
  const total = keys.length;
  if (total === 0) return { start: 0, end: 0, lead: 0, tail: 0 };
  const offsets = new Array<number>(total + 1);
  offsets[0] = 0;
  for (let index = 0; index < total; index += 1) {
    const measured = heights.get(keys[index]);
    const height =
      measured !== undefined && measured > 0
        ? measured
        : FEED_ENTRY_ESTIMATE_HEIGHT;
    offsets[index + 1] = offsets[index] + height + gap;
  }
  const contentHeight = offsets[total] - gap;
  const viewTop = Math.min(Math.max(0, scrollTop), contentHeight);
  const viewBottom = Math.min(
    contentHeight,
    viewTop + Math.max(1, viewportHeight),
  );
  let first = 0;
  while (first < total && offsets[first + 1] - gap <= viewTop) first += 1;
  let last = first;
  while (last < total && offsets[last] < viewBottom) last += 1;
  const anchor = Math.min(first, total - 1);
  const start = Math.max(0, anchor - overscan);
  const end = Math.min(total, Math.max(last, anchor + 1) + overscan);
  return {
    start,
    end,
    lead: start > 0 ? offsets[start] - gap : 0,
    tail: end < total ? contentHeight - offsets[end] : 0,
  };
}
