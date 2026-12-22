import { useEffect, useState } from "react";
import { formatCountdown } from "../runtime/runtimeTypes";

type ElapsedTimerProps = {
  active: boolean;
  className?: string;
};

/**
 * Whole seconds elapsed while a turn is active. Owns its 1 Hz timer so the
 * surrounding conversation view never re-renders just to tick a clock.
 */
export function ElapsedTimer({ active, className }: ElapsedTimerProps) {
  const [seconds, setSeconds] = useState(0);
  useEffect(() => {
    if (!active) {
      setSeconds(0);
      return;
    }
    const startedAt = Date.now();
    setSeconds(0);
    const timer = window.setInterval(() => {
      setSeconds(Math.floor((Date.now() - startedAt) / 1000));
    }, 1000);
    return () => window.clearInterval(timer);
  }, [active]);
  if (!active || seconds <= 0) return null;
  return (
    <span className={className} aria-label="本轮已耗时">
      {seconds}s
    </span>
  );
}

type RateLimitCountdownProps = {
  retryAt: number;
  className?: string;
};

/**
 * Per-provider retry countdown. Ticks only while this provider is waiting,
 * so the shell does not re-render every second for unrelated providers.
 */
export function RateLimitCountdown({
  retryAt,
  className,
}: RateLimitCountdownProps) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (retryAt <= Date.now()) return;
    setNow(Date.now());
    const timer = window.setInterval(() => {
      const current = Date.now();
      setNow(current);
      if (current >= retryAt) window.clearInterval(timer);
    }, 1000);
    return () => window.clearInterval(timer);
  }, [retryAt]);
  return (
    <span className={className}>
      {retryAt > now ? formatCountdown(retryAt - now) : "可重试"}
    </span>
  );
}
