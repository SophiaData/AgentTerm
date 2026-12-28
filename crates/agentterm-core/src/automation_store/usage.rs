//! Append-only execution identities and bounded numeric CLI usage receipts.

use super::leases::validate_lease;
use super::{bump_revision, ensure_run_running, read_run, validate_nonempty, write_transaction};
use crate::automation::{
    CliTokenUsage, LeaseOwnerRole, RunUsageAttempt, RunUsageSummary, WorkflowRun,
};
use crate::repository::{RepositoryError, SqliteBoardRepository};
use rusqlite::{Connection, OptionalExtension, params};

// Far above a supported model's context window. Keeps corrupt counters and
// aggregate integers inside the exact range shared with JS.
const MAX_REPORTED_TOKENS: u64 = 1_000_000_000_000;

fn valid_usage(usage: CliTokenUsage) -> bool {
    usage.input_tokens <= MAX_REPORTED_TOKENS
        && usage.output_tokens <= MAX_REPORTED_TOKENS
        && usage
            .cached_input_tokens
            .is_none_or(|cached| cached <= usage.input_tokens)
}

impl SqliteBoardRepository {
    pub fn begin_run_usage(&self, attempt: &RunUsageAttempt) -> Result<(), RepositoryError> {
        validate_nonempty(&attempt.attempt_id, "attempt_id")?;
        if attempt.pid == 0
            || attempt.finished
            || attempt.usage.is_some()
            || !matches!(
                attempt.role,
                LeaseOwnerRole::Coder | LeaseOwnerRole::ReviewerSnapshot
            )
        {
            return Err(RepositoryError::Invalid("用量尝试身份无效".into()));
        }
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let run = read_run(&tx, &attempt.run_id)?
            .ok_or_else(|| RepositoryError::NotFound("运行不存在".into()))?;
        ensure_run_running(&run, "登记用量尝试")?;
        let worktree = run
            .worktree_id
            .as_deref()
            .ok_or_else(|| RepositoryError::Invalid("缺少 Worktree".into()))?;
        let lease = validate_lease(
            &tx,
            worktree,
            &attempt.run_id,
            attempt.lease_epoch,
            attempt.recorded_at,
            Some(attempt.role),
        )?;
        if run.current_loop != attempt.loop_index
            || lease.child_pid != Some(attempt.pid)
            || lease.child_start_ts != attempt.process_started_at
        {
            return Err(RepositoryError::StaleLease);
        }
        let column = if attempt.role == LeaseOwnerRole::Coder {
            "coder_cli"
        } else {
            "reviewer_cli"
        };
        let bound: Option<String> = tx
            .query_row(
                &format!("SELECT {column} FROM workflow_cli_bindings WHERE run_id = ?1"),
                [&attempt.run_id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten();
        if bound.as_deref() != attempt.cli.map(|cli| cli.as_str()) {
            return Err(RepositoryError::Conflict(
                "用量来源与运行绑定 CLI 不一致".into(),
            ));
        }
        tx.execute("INSERT INTO workflow_usage_attempts(attempt_id,run_id,loop_index,lease_epoch,role,cli,pid,process_started_at,recorded_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)", params![attempt.attempt_id,attempt.run_id,attempt.loop_index,attempt.lease_epoch,attempt.role.as_str(),attempt.cli.map(|cli| cli.as_str()),attempt.pid,attempt.process_started_at,attempt.recorded_at])?;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(())
    }

    /// Accounting is attached to the immutable launch record. The run may
    /// already have been paused or its lease rotated; a late receipt cannot
    /// advance it or change the original execution's ownership.
    pub fn finish_run_usage(
        &self,
        attempt_id: &str,
        usage: Option<CliTokenUsage>,
    ) -> Result<(), RepositoryError> {
        if usage.is_some_and(|value| !valid_usage(value)) {
            return Err(RepositoryError::Invalid("CLI 用量计数无效".into()));
        }
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let stored = tx.query_row("SELECT finished, cli, input_tokens, output_tokens, cached_input_tokens FROM workflow_usage_attempts WHERE attempt_id = ?1", [attempt_id], |row| Ok((row.get::<_, bool>(0)?, row.get::<_, Option<String>>(1)?, row.get::<_, Option<u64>>(2)?, row.get::<_, Option<u64>>(3)?, row.get::<_, Option<u64>>(4)?))).optional()?.ok_or_else(|| RepositoryError::NotFound("用量尝试不存在".into()))?;
        if usage.is_some() && stored.1.is_none() {
            return Err(RepositoryError::Invalid(
                "未绑定 CLI 的尝试不能登记用量".into(),
            ));
        }
        let counters = (
            usage.map(|u| u.input_tokens),
            usage.map(|u| u.output_tokens),
            usage.and_then(|u| u.cached_input_tokens),
        );
        if stored.0 {
            if (stored.2, stored.3, stored.4) != counters {
                return Err(RepositoryError::Conflict("用量回执已登记".into()));
            }
            return Ok(());
        }
        tx.execute("UPDATE workflow_usage_attempts SET finished=1,input_tokens=?2,output_tokens=?3,cached_input_tokens=?4 WHERE attempt_id=?1", params![attempt_id,counters.0,counters.1,counters.2])?;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(())
    }
}

pub(super) fn summaries(
    connection: &Connection,
    runs: &[WorkflowRun],
) -> Result<Vec<RunUsageSummary>, RepositoryError> {
    let mut statement = connection.prepare("SELECT COUNT(*), COUNT(input_tokens), COALESCE(SUM(input_tokens),0), COALESCE(SUM(output_tokens),0), COUNT(cached_input_tokens), COALESCE(SUM(cached_input_tokens),0), COALESCE(SUM(CASE WHEN role='CODER' THEN input_tokens ELSE 0 END),0), COALESCE(SUM(CASE WHEN role='CODER' THEN output_tokens ELSE 0 END),0), COALESCE(SUM(CASE WHEN role='REVIEWER_SNAPSHOT' THEN input_tokens ELSE 0 END),0), COALESCE(SUM(CASE WHEN role='REVIEWER_SNAPSHOT' THEN output_tokens ELSE 0 END),0) FROM workflow_usage_attempts WHERE run_id=?1")?;
    let mut results = Vec::new();
    for run in runs {
        let summary = statement.query_row([&run.id], |row| {
            let attempts: u64 = row.get(0)?;
            let reported: u64 = row.get(1)?;
            let cached: u64 = row.get(4)?;
            Ok(RunUsageSummary {
                run_id: run.id.clone(),
                attempts,
                reported_attempts: reported,
                missing_attempts: attempts.saturating_sub(reported),
                input_tokens: row.get(2)?,
                output_tokens: row.get(3)?,
                cached_input_tokens: if reported > 0 && cached == reported {
                    Some(row.get(5)?)
                } else {
                    None
                },
                coder_input_tokens: row.get(6)?,
                coder_output_tokens: row.get(7)?,
                reviewer_input_tokens: row.get(8)?,
                reviewer_output_tokens: row.get(9)?,
            })
        })?;
        if summary.attempts != 0 {
            results.push(summary);
        }
    }
    Ok(results)
}
