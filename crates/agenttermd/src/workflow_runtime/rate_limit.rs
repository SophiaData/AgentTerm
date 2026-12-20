//! Provider rate-limit backoff and retry-after parsing.
//!
//! Backoff waits in short slices so stop requests, the wall-clock deadline
//! and lease takeovers are observed while a 429 retry window is pending.

use super::*;

/// Upper bound for one backoff sleep slice so shutdown, the wall-clock budget
/// and lease takeovers are observed while a 429 retry window is pending.
const RATE_LIMIT_BACKOFF_SLICE: Duration = Duration::from_millis(250);

pub(super) enum BackoffExit {
    Elapsed,
    Stopping,
    WallDeadline,
    LeaseLost,
}

/// Waits until `retry_at` while staying responsive to stop requests, the wall
/// deadline and lease takeovers. Never sleeps for a whole backoff window.
pub(super) fn wait_rate_limit_backoff(
    service: &BoardService,
    context: &RunContext,
    lease_epoch: u64,
    retry_at: u64,
    wall_deadline: u64,
) -> BackoffExit {
    loop {
        if service.workers_stopping() {
            return BackoffExit::Stopping;
        }
        let now = now_millis();
        if now >= wall_deadline {
            return BackoffExit::WallDeadline;
        }
        // A run paused while keeping its lease (WORKER_TERMINATION_FAILED)
        // must stop the retry loop just like a lost lease: a respawn after the
        // backoff would otherwise escape the paused state.
        if service
            .assert_running_worktree_lease(
                context.worktree_id.clone(),
                context.run_id.clone(),
                lease_epoch,
            )
            .is_err()
        {
            return BackoffExit::LeaseLost;
        }
        if now >= retry_at {
            return BackoffExit::Elapsed;
        }
        let remaining = retry_at.min(wall_deadline).saturating_sub(now).max(1);
        thread::sleep(Duration::from_millis(
            remaining.min(RATE_LIMIT_BACKOFF_SLICE.as_millis() as u64),
        ));
    }
}

pub(super) fn parse_retry_after_ms(stderr: &str) -> Option<u64> {
    let lower = stderr.to_ascii_lowercase();
    for marker in ["retry-after", "retry_after", "retry after", "try again in"] {
        let Some((_, tail)) = lower.split_once(marker) else {
            continue;
        };
        let digits: String = tail
            .chars()
            .skip_while(|ch| !ch.is_ascii_digit())
            .take_while(|ch| ch.is_ascii_digit())
            .collect();
        let seconds = digits.parse::<u64>().unwrap_or(0);
        if seconds > 0 {
            return Some(seconds.saturating_mul(1_000));
        }
    }
    None
}
