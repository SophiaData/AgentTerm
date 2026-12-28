//! Provider rate-limit telemetry and runtime status snapshots.

use super::{bump_revision, current_millis, validate_nonempty, write_transaction};
use crate::automation::{
    ProviderRateLimit, ProviderRateLimitReport, RUNTIME_RATE_LIMIT_BACKOFF_BASE_MS,
    RUNTIME_RATE_LIMIT_BACKOFF_MAX_MS, RuntimeStatus, RuntimeWorkerSlot, redact_sensitive_text,
};
use crate::repository::{RepositoryError, SqliteBoardRepository};
use rusqlite::{OptionalExtension, params};

impl SqliteBoardRepository {
    pub fn record_provider_rate_limit(
        &self,
        report: &ProviderRateLimitReport,
    ) -> Result<ProviderRateLimit, RepositoryError> {
        let provider = report.provider.trim();
        validate_nonempty(provider, "provider")?;
        let now = if report.now == 0 {
            current_millis()
        } else {
            report.now
        };
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let previous = tx
            .query_row(
                "SELECT attempts, retry_at FROM runtime_provider_limits WHERE provider = ?1",
                params![provider],
                |row| Ok((row.get::<_, i64>(0)? as u32, row.get::<_, i64>(1)? as u64)),
            )
            .optional()?;
        let reason: String = redact_sensitive_text(report.reason.trim())
            .chars()
            .take(280)
            .collect();
        let lower_reason = reason.to_ascii_lowercase();
        let quota = lower_reason.contains("quota") || lower_reason.contains("usage limit");
        let state = if quota {
            "QUOTA_EXHAUSTED"
        } else {
            "RATE_LIMITED"
        };
        let attempts = match previous {
            // The retry fires once the previous window has elapsed, so keep
            // counting retries inside one consecutive backoff chain; only a
            // success (clear_provider_rate_limit) or a long idle gap resets it.
            Some((attempts, retry_at))
                if now <= retry_at.saturating_add(RUNTIME_RATE_LIMIT_BACKOFF_MAX_MS) =>
            {
                attempts.saturating_add(1)
            }
            _ => 1,
        }
        .max(1);
        let exponent = attempts.saturating_sub(1).min(8);
        let fallback = RUNTIME_RATE_LIMIT_BACKOFF_BASE_MS
            .saturating_mul(1_u64 << exponent)
            .min(RUNTIME_RATE_LIMIT_BACKOFF_MAX_MS);
        let backoff_ms = report
            .retry_after_ms
            .filter(|value| *value >= 1_000)
            .unwrap_or(fallback)
            .min(RUNTIME_RATE_LIMIT_BACKOFF_MAX_MS);
        let retry_at = now.saturating_add(backoff_ms);
        tx.execute(
            "INSERT INTO runtime_provider_limits
                (provider, state, http_status, reason, attempts, backoff_ms, retry_at, recorded_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(provider) DO UPDATE SET
                state = excluded.state, http_status = excluded.http_status, reason = excluded.reason,
                attempts = excluded.attempts, backoff_ms = excluded.backoff_ms,
                retry_at = excluded.retry_at, recorded_at = excluded.recorded_at",
            params![
                provider,
                state,
                report.http_status.map(i64::from),
                reason,
                attempts as i64,
                backoff_ms as i64,
                retry_at as i64,
                now as i64,
            ],
        )?;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(ProviderRateLimit {
            provider: provider.to_owned(),
            state: state.to_owned(),
            http_status: report.http_status,
            reason,
            attempts,
            backoff_ms,
            retry_at,
            recorded_at: now,
        })
    }

    pub fn clear_provider_rate_limit(&self, provider: &str) -> Result<bool, RepositoryError> {
        let provider = provider.trim();
        validate_nonempty(provider, "provider")?;
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let removed = tx.execute(
            "DELETE FROM runtime_provider_limits WHERE provider = ?1",
            params![provider],
        )? > 0;
        if removed {
            bump_revision(&tx)?;
            tx.commit()?;
        }
        Ok(removed)
    }

    pub fn runtime_status_snapshot(
        &self,
        max_workers: u32,
        now: u64,
    ) -> Result<RuntimeStatus, RepositoryError> {
        let revision = self.board_revision()?;
        let connection = self.connection_guard()?;
        let mut limits = {
            let mut statement = connection.prepare(
                "SELECT provider, state, http_status, reason, attempts, backoff_ms, retry_at, recorded_at
                 FROM runtime_provider_limits ORDER BY retry_at ASC, provider ASC",
            )?;
            let mapped = statement.query_map([], |row| {
                Ok(ProviderRateLimit {
                    provider: row.get(0)?,
                    state: row.get(1)?,
                    http_status: row.get::<_, Option<i64>>(2)?.map(|value| value as u16),
                    reason: row.get(3)?,
                    attempts: row.get::<_, i64>(4)? as u32,
                    backoff_ms: row.get::<_, i64>(5)? as u64,
                    retry_at: row.get::<_, i64>(6)? as u64,
                    recorded_at: row.get::<_, i64>(7)? as u64,
                })
            })?;
            mapped.collect::<Result<Vec<_>, _>>()?
        };
        limits.retain(|limit| limit.retry_at > now);
        let mut status = RuntimeStatus {
            revision,
            generated_at: now,
            daemon_pid: None,
            daemon_started_at: None,
            max_workers,
            active_workers: 0,
            workers: Vec::new(),
            rate_limits: limits,
            running_runs: 0,
            paused_runs: 0,
            waiting_approval_runs: 0,
            queued_runs: 0,
        };
        let mut statement =
            connection.prepare("SELECT status, COUNT(*) FROM workflow_runs GROUP BY status")?;
        let counts = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as u32))
        })?;
        for count in counts {
            let (name, value) = count?;
            match name.as_str() {
                "RUNNING" => status.running_runs = value,
                "PAUSED" | "INTERRUPTED" => status.paused_runs += value,
                "WAITING_APPROVAL" => status.waiting_approval_runs = value,
                "QUEUED" => status.queued_runs = value,
                _ => {}
            }
        }
        Ok(status)
    }

    pub fn runtime_status_with_workers(
        &self,
        max_workers: u32,
        slots: Vec<RuntimeWorkerSlot>,
        now: u64,
    ) -> Result<RuntimeStatus, RepositoryError> {
        let mut status = self.runtime_status_snapshot(max_workers, now)?;
        status.active_workers = slots.len() as u32;
        status.workers = slots;
        Ok(status)
    }
}
