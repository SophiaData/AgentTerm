// @vitest-environment jsdom
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ElapsedTimer, RateLimitCountdown } from "./liveIndicators";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("live indicators", () => {
  it("hides at zero and ticks elapsed seconds on its own timer", () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date(1_700_000_000_000));
    render(<ElapsedTimer active className="acp-turn-timer" />);
    expect(screen.queryByLabelText("本轮已耗时")).toBeNull();
    act(() => {
      vi.advanceTimersByTime(3000);
    });
    expect(screen.getByLabelText("本轮已耗时").textContent).toBe("3s");
  });

  it("resets to hidden when the turn is no longer active", () => {
    vi.useFakeTimers();
    const view = render(<ElapsedTimer active />);
    act(() => {
      vi.advanceTimersByTime(2000);
    });
    expect(screen.getByLabelText("本轮已耗时").textContent).toBe("2s");
    view.rerender(<ElapsedTimer active={false} />);
    expect(screen.queryByLabelText("本轮已耗时")).toBeNull();
  });

  it("counts a rate limit down and settles on 可重试", () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date(1_700_000_000_000));
    const retryAt = Date.now() + 2500;
    render(<RateLimitCountdown retryAt={retryAt} className="countdown" />);
    const text = () => document.querySelector(".countdown")?.textContent;
    expect(text()).toBe("00:03");
    act(() => {
      vi.advanceTimersByTime(2000);
    });
    expect(text()).toBe("00:01");
    act(() => {
      vi.advanceTimersByTime(1000);
    });
    expect(text()).toBe("可重试");
  });
});
