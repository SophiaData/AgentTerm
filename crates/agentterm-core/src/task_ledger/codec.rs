//! Record encoding, queue encoding and state (re)loading for the task ledger.
//!
//! Extracted verbatim from `task_ledger.rs`; the parent keeps the `Ledger`
//! operations, the lock guards and the process-identity check.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use super::{
    ActiveTask, ActiveTaskSlot, HEADER, LEGACY_HEADER, LedgerError, LedgerState,
    MAX_ACTIVE_MAIN_TASKS, MAX_BYTES, MAX_FIELD_BYTES, MAX_QUEUE_ITEMS, Phase, QueuedTask,
    V2_HEADER,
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
fn checksum(bytes: &[u8]) -> u64 {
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

fn encode_active_slots(active: &[ActiveTaskSlot]) -> String {
    active
        .iter()
        .map(|slot| {
            format!(
                "{}.{}.{}.{}.{}",
                slot.task.phase.name(),
                encode(&slot.task.task_id),
                encode(&slot.task.project_id),
                encode(&slot.task.owner_id),
                slot.generation
            )
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn decode_active_slots(value: &str) -> Result<Vec<ActiveTaskSlot>, LedgerError> {
    if value.is_empty() {
        return Ok(Vec::new());
    }
    let mut active = Vec::new();
    for entry in value.split(',') {
        let fields: Vec<_> = entry.split('.').collect();
        if fields.len() != 5 {
            return Err(LedgerError::InvalidData);
        }
        let generation = fields[4].parse().map_err(|_| LedgerError::InvalidData)?;
        if generation == 0 {
            return Err(LedgerError::InvalidData);
        }
        active.push(ActiveTaskSlot {
            task: ActiveTask {
                phase: Phase::parse(fields[0])?,
                task_id: decode(fields[1])?,
                project_id: decode(fields[2])?,
                owner_id: decode(fields[3])?,
            },
            generation,
        });
    }
    Ok(active)
}

pub(super) fn record(state: &LedgerState) -> String {
    let payload = format!(
        "v3\t{}\t{}\t{}\t{}\t{}",
        state.revision,
        state.generation,
        state.max_active_main_tasks,
        encode_active_slots(&state.active),
        encode_queue(&state.queue)
    );
    format!("{payload}\t{:016x}\n", checksum(payload.as_bytes()))
}

pub(super) fn record_v2(state: &LedgerState) -> String {
    debug_assert!(state.active.len() <= 1);
    let payload = match state.active.first().map(|slot| &slot.task) {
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
    debug_assert!(state.active.len() <= 1);
    let payload = match state.active.first().map(|slot| &slot.task) {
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
    debug_assert!(state.active.len() <= 1);
    let payload = match state.active.first().map(|slot| &slot.task) {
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

fn parse_record(line: &str, header_version: u8) -> Result<LedgerState, LedgerError> {
    let (payload, hash) = line.rsplit_once('\t').ok_or(LedgerError::InvalidData)?;
    if hash != format!("{:016x}", checksum(payload.as_bytes())) {
        return Err(LedgerError::InvalidData);
    }
    let fields: Vec<_> = payload.split('\t').collect();
    if fields.first() == Some(&"v3") {
        if header_version != 3 || fields.len() != 6 {
            return Err(LedgerError::InvalidData);
        }
        let revision = fields[1].parse().map_err(|_| LedgerError::InvalidData)?;
        let generation = fields[2].parse().map_err(|_| LedgerError::InvalidData)?;
        let max_active_main_tasks = fields[3]
            .parse::<u8>()
            .map_err(|_| LedgerError::InvalidData)?;
        if !(1..=MAX_ACTIVE_MAIN_TASKS).contains(&max_active_main_tasks) {
            return Err(LedgerError::InvalidData);
        }
        let active = decode_active_slots(fields[4])?;
        let (queue, _) = decode_queue(fields[5])?;
        let state = LedgerState {
            revision,
            generation,
            max_active_main_tasks,
            active,
            queue,
        };
        validate_state(&state)?;
        if record(&state).trim_end_matches('\n') != line {
            return Err(LedgerError::InvalidData);
        }
        return Ok(state);
    }
    if header_version == 3 || (fields.len() != 6 && fields.len() != 7) {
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
        Vec::new()
    } else {
        vec![ActiveTaskSlot {
            task: ActiveTask {
                task_id: decode(fields[3])?,
                project_id: decode(fields[4])?,
                owner_id: decode(fields[5])?,
                phase: Phase::parse(fields[2])?,
            },
            generation,
        }]
    };
    let state = LedgerState {
        revision,
        generation,
        max_active_main_tasks: 1,
        active,
        queue,
    };
    validate_state(&state)?;
    let canonical = if fields.len() == 6 {
        legacy_record(&state)
    } else if legacy_queue {
        record_v1(&state)
    } else {
        record_v2(&state)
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

fn validate_state(state: &LedgerState) -> Result<(), LedgerError> {
    if !(1..=MAX_ACTIVE_MAIN_TASKS).contains(&state.max_active_main_tasks)
        || state.active.len() > usize::from(state.max_active_main_tasks)
    {
        return Err(LedgerError::InvalidData);
    }
    for slot in &state.active {
        validate_field(&slot.task.task_id).map_err(|_| LedgerError::InvalidData)?;
        validate_field(&slot.task.project_id).map_err(|_| LedgerError::InvalidData)?;
        validate_field(&slot.task.owner_id).map_err(|_| LedgerError::InvalidData)?;
        if slot.generation == 0 || slot.generation > state.generation {
            return Err(LedgerError::InvalidData);
        }
    }
    for (index, slot) in state.active.iter().enumerate() {
        if state.active[index + 1..].iter().any(|other| {
            other.task.task_id == slot.task.task_id || other.generation == slot.generation
        }) {
            return Err(LedgerError::InvalidData);
        }
    }
    validate_queue(&state.queue)?;
    if state.queue.iter().any(|item| {
        state
            .active
            .iter()
            .any(|slot| slot.task.task_id == item.task_id)
    }) {
        return Err(LedgerError::InvalidData);
    }
    Ok(())
}

fn validate_transition(before: &LedgerState, after: &LedgerState) -> Result<(), LedgerError> {
    if before.revision.checked_add(1) != Some(after.revision) {
        return Err(LedgerError::InvalidData);
    }
    validate_state(after)?;
    if after.max_active_main_tasks != before.max_active_main_tasks {
        if after.active != before.active
            || after.queue != before.queue
            || after.generation != before.generation
        {
            return Err(LedgerError::InvalidData);
        }
        return Ok(());
    }
    if after.generation < before.generation
        || after.generation > before.generation.saturating_add(1)
    {
        return Err(LedgerError::InvalidData);
    }
    let before_len = before.active.len();
    let after_len = after.active.len();
    if after_len == before_len + 1 {
        if after.generation
            != before
                .generation
                .checked_add(1)
                .ok_or(LedgerError::InvalidData)?
            || after.active[..before_len] != before.active[..]
        {
            return Err(LedgerError::InvalidData);
        }
        let new = after.active.last().ok_or(LedgerError::InvalidData)?;
        if new.generation != after.generation || new.task.phase != Phase::Reserved {
            return Err(LedgerError::InvalidData);
        }
        let claimed_without_queue = before.queue.is_empty() && after.queue.is_empty();
        let promoted_front = before.queue.first().is_some_and(|item| {
            item.task_id == new.task.task_id && item.project_id == new.task.project_id
        }) && after.queue.as_slice() == &before.queue[1..];
        if claimed_without_queue || promoted_front {
            return Ok(());
        }
        return Err(LedgerError::InvalidData);
    }
    if after_len + 1 == before_len {
        if after.generation != before.generation || after.queue != before.queue {
            return Err(LedgerError::InvalidData);
        }
        for index in 0..before_len {
            if !matches!(
                before.active[index].task.phase,
                Phase::Reserved
                    | Phase::RecoveredReserved
                    | Phase::WaitingInput
                    | Phase::RecoveryRequired
            ) {
                continue;
            }
            let mut remaining = before.active.clone();
            remaining.remove(index);
            if remaining == after.active {
                return Ok(());
            }
        }
        return Err(LedgerError::InvalidData);
    }
    if after_len != before_len {
        return Err(LedgerError::InvalidData);
    }
    if after.generation != before.generation {
        return Err(LedgerError::InvalidData);
    }
    if after.active == before.active {
        let repeatable_phase_update = after.active.iter().any(|slot| {
            !slot.task.phase.is_reserved() && slot.task.phase != Phase::RecoveryRequired
        });
        return if after.queue != before.queue || repeatable_phase_update {
            Ok(())
        } else {
            Err(LedgerError::InvalidData)
        };
    }
    if after.queue != before.queue {
        return Err(LedgerError::InvalidData);
    }
    let mut changed = None;
    for index in 0..before_len {
        if before.active[index] != after.active[index] && changed.replace(index).is_some() {
            return Err(LedgerError::InvalidData);
        }
    }
    let index = changed.ok_or(LedgerError::InvalidData)?;
    let old = &before.active[index];
    let new = &after.active[index];
    if old.generation != new.generation
        || old.task.task_id != new.task.task_id
        || old.task.project_id != new.task.project_id
    {
        return Err(LedgerError::InvalidData);
    }
    let valid_update = ((old.task.phase == Phase::RecoveryRequired
        || old.task.owner_id != new.task.owner_id)
        && new.task.phase == Phase::RecoveredReserved)
        || (old.task.owner_id == new.task.owner_id
            && old.task.phase != Phase::RecoveryRequired
            && !new.task.phase.is_reserved());
    if valid_update {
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
    let (header_version, header_len) = if bytes.starts_with(HEADER) {
        (3, HEADER.len())
    } else if bytes.starts_with(V2_HEADER) {
        (2, V2_HEADER.len())
    } else if bytes.starts_with(LEGACY_HEADER) {
        (1, LEGACY_HEADER.len())
    } else {
        return Err(LedgerError::InvalidData);
    };
    if !bytes.ends_with(b"\n") {
        return Err(LedgerError::InvalidData);
    }
    let body = std::str::from_utf8(&bytes[header_len..]).map_err(|_| LedgerError::InvalidData)?;
    let mut state: Option<LedgerState> = None;
    for line in body.split_terminator('\n') {
        let after = parse_record(line, header_version)?;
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
