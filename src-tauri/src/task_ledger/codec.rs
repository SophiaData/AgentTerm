//! Record encoding, queue encoding and state (re)loading for the task ledger.
//!
//! Extracted verbatim from `task_ledger.rs`; the parent keeps the `Ledger`
//! operations, the lock guards and the process-identity check.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use super::{
    ActiveTask, HEADER, LEGACY_HEADER, LedgerError, LedgerState, MAX_BYTES, MAX_FIELD_BYTES,
    MAX_QUEUE_ITEMS, Phase, QueuedTask,
};

pub(super) fn validate_file_path(path: &Path) -> Result<(), LedgerError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && !meta.file_type().is_symlink() => Ok(()),
        Ok(_) => Err(LedgerError::InvalidPath),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Err(LedgerError::NotInitialized)
        }
        Err(error) => Err(error.into()),
    }
}

pub(super) fn lock(file: &File) -> Result<(), LedgerError> {
    file.try_lock().map_err(|_| LedgerError::LockUnavailable)
}

pub(super) fn validate_field(value: &str) -> Result<(), LedgerError> {
    if value.trim().is_empty()
        || value.len() > MAX_FIELD_BYTES
        || value.chars().any(char::is_control)
    {
        Err(LedgerError::InvalidInput)
    } else {
        Ok(())
    }
}

pub(super) fn next(value: u64) -> Result<u64, LedgerError> {
    value.checked_add(1).ok_or(LedgerError::Capacity)
}

pub(super) fn require_owner(
    state: &LedgerState,
    owner_id: &str,
    task_id: &str,
    generation: u64,
    revision: u64,
) -> Result<(), LedgerError> {
    let task = state.active.as_ref().ok_or(LedgerError::Stale)?;
    if state.generation != generation || state.revision != revision || task.task_id != task_id {
        return Err(LedgerError::Stale);
    }
    if task.owner_id != owner_id {
        return Err(LedgerError::RecoveryRequired);
    }
    Ok(())
}

fn encode(value: &str) -> String {
    let mut result = String::with_capacity(value.len() * 2);
    for byte in value.as_bytes() {
        use std::fmt::Write;
        write!(&mut result, "{byte:02x}").expect("writing to String");
    }
    result
}

fn decode(value: &str) -> Result<String, LedgerError> {
    if value.is_empty()
        || value.len() > MAX_FIELD_BYTES * 2
        || !value.len().is_multiple_of(2)
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(LedgerError::InvalidData);
    }
    let bytes: Result<Vec<_>, _> = (0..value.len())
        .step_by(2)
        .map(|offset| u8::from_str_radix(&value[offset..offset + 2], 16))
        .collect();
    let text = String::from_utf8(bytes.map_err(|_| LedgerError::InvalidData)?)
        .map_err(|_| LedgerError::InvalidData)?;
    validate_field(&text).map_err(|_| LedgerError::InvalidData)?;
    Ok(text)
}

// FNV-1a is a damage detector only. The local OS account remains the trust boundary.
pub(super) fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    })
}

fn encode_queue(queue: &[QueuedTask]) -> String {
    queue
        .iter()
        .map(|item| {
            format!(
                "{}.{}.{}.{}.{}",
                encode(&item.task_id),
                encode(&item.project_id),
                encode(&item.request_id),
                encode(&item.summary),
                item.request_source_session_id
                    .as_deref()
                    .map(encode)
                    .unwrap_or_else(|| "-".into())
            )
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn encode_queue_v1(queue: &[QueuedTask]) -> String {
    queue
        .iter()
        .map(|item| {
            format!(
                "{}.{}.{}.{}",
                encode(&item.task_id),
                encode(&item.project_id),
                encode(&item.request_id),
                encode(&item.summary)
            )
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn decode_queue(value: &str) -> Result<(Vec<QueuedTask>, bool), LedgerError> {
    if value.is_empty() {
        return Ok((Vec::new(), false));
    }
    let mut queue = Vec::new();
    let mut legacy = false;
    for entry in value.split(',') {
        let fields: Vec<_> = entry.split('.').collect();
        let source = match fields.len() {
            4 => {
                legacy = true;
                None
            }
            5 => {
                if fields[4] == "-" {
                    None
                } else {
                    Some(decode(fields[4])?)
                }
            }
            _ => return Err(LedgerError::InvalidData),
        };
        queue.push(QueuedTask {
            task_id: decode(fields[0])?,
            project_id: decode(fields[1])?,
            request_id: decode(fields[2])?,
            summary: decode(fields[3])?,
            request_source_session_id: source,
        });
    }
    validate_queue(&queue)?;
    Ok((queue, legacy))
}

pub(super) fn record(state: &LedgerState) -> String {
    let payload = match &state.active {
        Some(task) => format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}",
            state.revision,
            state.generation,
            task.phase.name(),
            encode(&task.task_id),
            encode(&task.project_id),
            encode(&task.owner_id),
            encode_queue(&state.queue)
        ),
        None => format!(
            "{}\t{}\tidle\t\t\t\t{}",
            state.revision,
            state.generation,
            encode_queue(&state.queue)
        ),
    };
    format!("{payload}\t{:016x}\n", checksum(payload.as_bytes()))
}

pub(super) fn record_v1(state: &LedgerState) -> String {
    let payload = match &state.active {
        Some(task) => format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}",
            state.revision,
            state.generation,
            task.phase.name(),
            encode(&task.task_id),
            encode(&task.project_id),
            encode(&task.owner_id),
            encode_queue_v1(&state.queue)
        ),
        None => format!(
            "{}\t{}\tidle\t\t\t\t{}",
            state.revision,
            state.generation,
            encode_queue_v1(&state.queue)
        ),
    };
    format!("{payload}\t{:016x}\n", checksum(payload.as_bytes()))
}

fn legacy_record(state: &LedgerState) -> String {
    let payload = match &state.active {
        Some(task) => format!(
            "{}\t{}\t{}\t{}\t{}\t{}",
            state.revision,
            state.generation,
            task.phase.name(),
            encode(&task.task_id),
            encode(&task.project_id),
            encode(&task.owner_id)
        ),
        None => format!("{}\t{}\tidle\t\t\t", state.revision, state.generation),
    };
    format!("{payload}\t{:016x}\n", checksum(payload.as_bytes()))
}

fn parse_record(line: &str) -> Result<LedgerState, LedgerError> {
    let (payload, hash) = line.rsplit_once('\t').ok_or(LedgerError::InvalidData)?;
    if hash != format!("{:016x}", checksum(payload.as_bytes())) {
        return Err(LedgerError::InvalidData);
    }
    let fields: Vec<_> = payload.split('\t').collect();
    if fields.len() != 6 && fields.len() != 7 {
        return Err(LedgerError::InvalidData);
    }
    let revision = fields[0].parse().map_err(|_| LedgerError::InvalidData)?;
    let generation = fields[1].parse().map_err(|_| LedgerError::InvalidData)?;
    let (queue, legacy_queue) = if fields.len() == 7 {
        decode_queue(fields[6])?
    } else {
        (Vec::new(), false)
    };
    let active = if fields[2] == "idle" {
        if fields[3..6].iter().any(|field| !field.is_empty()) {
            return Err(LedgerError::InvalidData);
        }
        None
    } else {
        Some(ActiveTask {
            task_id: decode(fields[3])?,
            project_id: decode(fields[4])?,
            owner_id: decode(fields[5])?,
            phase: Phase::parse(fields[2])?,
        })
    };
    let state = LedgerState {
        revision,
        generation,
        active,
        queue,
    };
    let canonical = if fields.len() == 6 {
        legacy_record(&state)
    } else if legacy_queue {
        record_v1(&state)
    } else {
        record(&state)
    };
    if canonical.trim_end_matches('\n') != line {
        return Err(LedgerError::InvalidData);
    }
    Ok(state)
}

fn validate_queue(queue: &[QueuedTask]) -> Result<(), LedgerError> {
    if queue.len() > MAX_QUEUE_ITEMS {
        return Err(LedgerError::Capacity);
    }
    for item in queue {
        validate_field(&item.task_id).map_err(|_| LedgerError::InvalidData)?;
        validate_field(&item.project_id).map_err(|_| LedgerError::InvalidData)?;
        validate_field(&item.request_id).map_err(|_| LedgerError::InvalidData)?;
        validate_field(&item.summary).map_err(|_| LedgerError::InvalidData)?;
        if let Some(session_id) = &item.request_source_session_id {
            validate_field(session_id).map_err(|_| LedgerError::InvalidData)?;
        }
    }
    for (index, item) in queue.iter().enumerate() {
        if queue[index + 1..]
            .iter()
            .any(|other| other.task_id == item.task_id || other.request_id == item.request_id)
        {
            return Err(LedgerError::InvalidData);
        }
    }
    Ok(())
}

fn validate_transition(before: &LedgerState, after: &LedgerState) -> Result<(), LedgerError> {
    if before.revision.checked_add(1) != Some(after.revision) {
        return Err(LedgerError::InvalidData);
    }
    validate_queue(&after.queue)?;
    let valid_active = match (&before.active, &after.active) {
        (None, Some(task)) => {
            before.generation.checked_add(1) == Some(after.generation)
                && task.phase == Phase::Reserved
        }
        (Some(task), None) => {
            before.generation == after.generation
                && matches!(
                    task.phase,
                    Phase::Reserved
                        | Phase::RecoveredReserved
                        | Phase::WaitingInput
                        | Phase::RecoveryRequired
                )
        }
        (Some(old), Some(new)) => {
            before.generation == after.generation
                && old.task_id == new.task_id
                && old.project_id == new.project_id
                && (((old.phase == Phase::RecoveryRequired || old.owner_id != new.owner_id)
                    && new.phase == Phase::RecoveredReserved)
                    || (old.owner_id == new.owner_id
                        && ((!new.phase.is_reserved() && old.phase != Phase::RecoveryRequired)
                            || (old.phase == new.phase && before.queue != after.queue))))
        }
        (None, None) => before.generation == after.generation,
    };
    if valid_active {
        Ok(())
    } else {
        Err(LedgerError::InvalidData)
    }
}

pub(super) fn read_state(file: &mut File) -> Result<LedgerState, LedgerError> {
    if file.metadata()?.len() > MAX_BYTES {
        return Err(LedgerError::Capacity);
    }
    file.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(LedgerError::Capacity);
    }
    let header_len = if bytes.starts_with(HEADER) {
        HEADER.len()
    } else if bytes.starts_with(LEGACY_HEADER) {
        LEGACY_HEADER.len()
    } else {
        return Err(LedgerError::InvalidData);
    };
    if !bytes.ends_with(b"\n") {
        return Err(LedgerError::InvalidData);
    }
    let body = std::str::from_utf8(&bytes[header_len..]).map_err(|_| LedgerError::InvalidData)?;
    let mut state: Option<LedgerState> = None;
    for line in body.split_terminator('\n') {
        let after = parse_record(line)?;
        if after.revision == 0 {
            return Err(LedgerError::InvalidData);
        }
        if let Some(before) = &state {
            validate_transition(before, &after)?;
        }
        state = Some(after);
    }
    Ok(state.unwrap_or_default())
}

pub(super) fn append(file: &mut File, state: &LedgerState) -> Result<(), LedgerError> {
    let encoded = record(state);
    let size = file.seek(SeekFrom::End(0))?;
    if size + encoded.len() as u64 > MAX_BYTES {
        return Err(LedgerError::Capacity);
    }
    file.write_all(encoded.as_bytes())?;
    file.sync_all()?;
    Ok(())
}
