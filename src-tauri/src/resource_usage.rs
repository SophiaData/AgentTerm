//! On-demand resource sampling of processes owned by the workbench.
//! Resource counters are not persisted and do not inspect command lines or environments.

use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::sessions::{SessionInfo, SessionManager};

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod platform;
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
mod platform {
    use super::*;
    pub(super) fn process_table(
        _roots: &[ResourceRoot],
    ) -> Result<HashMap<u32, ProcessEntry>, String> {
        Err("当前操作系统暂不支持资源采样".into())
    }
    pub(super) fn process_sample(_pid: u32) -> Option<ProcessSample> {
        None
    }
    pub(super) fn process_birth(_pid: u32) -> Option<u64> {
        None
    }
}

type ProcessCounters = HashMap<(String, ProcessIdentity), u64>;

const MIN_SAMPLE_INTERVAL: Duration = Duration::from_millis(500);
const MAX_SAMPLE_INTERVAL: Duration = Duration::from_secs(30);
#[cfg(any(windows, target_os = "macos"))]
const MAX_PROCESSES: usize = 16_384;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ProcessIdentity {
    pid: u32,
    started_at: u64,
}

#[derive(Clone, Copy, Debug)]
struct ProcessSample {
    identity: ProcessIdentity,
    resident_bytes: u64,
    cpu_ns: u64,
}

#[derive(Clone, Copy, Debug)]
struct ProcessEntry {
    parent_pid: u32,
    sample: Option<ProcessSample>,
}

#[derive(Clone, Debug)]
pub(crate) struct ResourceRoot {
    kind: &'static str,
    id: String,
    label: String,
    pid: Option<u32>,
    started_at: Option<u64>,
}

impl ResourceRoot {
    pub(crate) fn session(info: &SessionInfo, pid: Option<u32>, started_at: Option<u64>) -> Self {
        Self {
            kind: "session",
            id: format!("session:{}", info.id),
            label: info.title.clone().unwrap_or_else(|| info.tool_name.clone()),
            pid,
            started_at,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ResourceGroup {
    kind: &'static str,
    id: String,
    label: String,
    process_count: usize,
    resident_bytes: Option<u64>,
    cpu_percent: Option<f64>,
    partial: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceSnapshot {
    sampled_at: u64,
    groups: Vec<ResourceGroup>,
    agent_scope_complete: bool,
}

#[derive(Default)]
pub struct ResourceSampler {
    previous: Mutex<Option<PreviousSample>>,
}

struct PreviousSample {
    at: Instant,
    counters: ProcessCounters,
}

pub(crate) fn process_birth(pid: u32) -> Option<u64> {
    platform::process_birth(pid)
}

#[cfg(target_os = "macos")]
pub(crate) fn macos_process_started_at_ms(start_tvsec: u64, start_tvusec: u64) -> Option<u64> {
    start_tvsec
        .checked_mul(1_000)
        .and_then(|millis| millis.checked_add(start_tvusec / 1_000))
}

impl ResourceSampler {
    fn sample(
        &self,
        roots: Vec<ResourceRoot>,
        agent_scope_complete: bool,
    ) -> Result<ResourceSnapshot, String> {
        let mut previous = self.previous.lock().map_err(|_| "资源采样暂不可用")?;
        let table = platform::process_table(&roots)?;
        let now = Instant::now();
        let prior = previous.as_ref().filter(|prior| {
            let elapsed = now.saturating_duration_since(prior.at);
            (MIN_SAMPLE_INTERVAL..=MAX_SAMPLE_INTERVAL).contains(&elapsed)
        });
        let (groups, counters) = summarize(
            &table,
            &roots,
            prior.map(|p| (&p.counters, now.saturating_duration_since(p.at))),
        );
        if previous
            .as_ref()
            .is_none_or(|p| now.saturating_duration_since(p.at) >= MIN_SAMPLE_INTERVAL)
        {
            *previous = Some(PreviousSample { at: now, counters });
        }
        let agent_scope_complete =
            agent_scope_complete && groups.iter().all(|group| !group.partial);
        Ok(ResourceSnapshot {
            sampled_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64,
            groups,
            agent_scope_complete,
        })
    }
}

// Explicit roots are independent ownership boundaries. Walk descendants without
// crossing another verified or unresolved root; a PID-reused root is excluded
// instead of becoming part of an unrelated group.
fn summarize(
    table: &HashMap<u32, ProcessEntry>,
    roots: &[ResourceRoot],
    previous: Option<(&ProcessCounters, Duration)>,
) -> (Vec<ResourceGroup>, ProcessCounters) {
    let mut boundaries = HashSet::new();
    for root in roots {
        if let Some(pid) = root.pid {
            boundaries.insert(pid);
        }
    }
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for (&pid, entry) in table {
        children.entry(entry.parent_pid).or_default().push(pid);
    }
    let mut used = HashSet::new();
    let mut counters = HashMap::new();
    let mut results = Vec::with_capacity(roots.len());
    for root in roots {
        let mut group = ResourceGroup {
            kind: root.kind,
            id: root.id.clone(),
            label: root.label.clone(),
            process_count: 0,
            resident_bytes: None,
            cpu_percent: None,
            partial: false,
        };
        let root_identity = root.pid.zip(root.started_at);
        let Some((pid, started_at)) = root_identity.filter(|(pid, started_at)| {
            table
                .get(pid)
                .and_then(|entry| entry.sample)
                .is_some_and(|sample| sample.identity.started_at == *started_at)
        }) else {
            group.partial = true;
            results.push(group);
            continue;
        };
        let mut stack = vec![(pid, started_at)];
        let mut memory = 0_u64;
        let mut cpu_delta = 0_u64;
        let mut complete_cpu = previous.is_some();
        while let Some((pid, parent_birth)) = stack.pop() {
            if !used.insert(pid) {
                group.partial = true;
                complete_cpu = false;
                continue;
            }
            let Some(sample) = table.get(&pid).and_then(|entry| entry.sample) else {
                group.partial = true;
                complete_cpu = false;
                continue;
            };
            if sample.identity.started_at < parent_birth {
                group.partial = true;
                complete_cpu = false;
                continue;
            }
            group.process_count += 1;
            memory = memory.saturating_add(sample.resident_bytes);
            let key = (root.id.clone(), sample.identity);
            if let Some(delta) = previous
                .and_then(|(prior, _)| prior.get(&key))
                .and_then(|value| sample.cpu_ns.checked_sub(*value))
            {
                cpu_delta = cpu_delta.saturating_add(delta);
            } else {
                complete_cpu = false;
            }
            counters.insert(key, sample.cpu_ns);
            if let Some(descendants) = children.get(&pid) {
                for child in descendants {
                    if !boundaries.contains(child) {
                        stack.push((*child, sample.identity.started_at));
                    }
                }
            }
        }
        if group.process_count > 0 {
            group.resident_bytes = Some(memory);
        }
        // A process that exited between samples contributes unknown CPU. Avoid
        // showing an exact percentage for a changing process set.
        if let Some((prior, elapsed)) = previous {
            let previous_count = prior.keys().filter(|(id, _)| id == &root.id).count();
            if complete_cpu
                && previous_count == group.process_count
                && group.process_count > 0
                && !group.partial
            {
                group.cpu_percent = Some(cpu_delta as f64 / elapsed.as_nanos() as f64 * 100.0);
            }
        }
        results.push(group);
    }
    (results, counters)
}

#[tauri::command(async)]
pub fn runtime_resource_status(
    sampler: tauri::State<'_, ResourceSampler>,
    sessions: tauri::State<'_, SessionManager>,
) -> Result<ResourceSnapshot, String> {
    let mut roots = sessions.resource_roots()?;
    roots.sort_by(|a, b| a.id.cmp(&b.id));
    roots.extend(transient_roots());
    // The daemon provides process identity through the authenticated local
    // runtime RPC. Compatible older daemons do not report identity fields.
    let runtime = crate::daemon_client::rpc(
        agentterm_core::protocol::RUNTIME_STATUS.into(),
        serde_json::Value::Null,
    )
    .ok()
    .and_then(|value| {
        if value.get("kind").and_then(serde_json::Value::as_str) != Some("RuntimeStatus") {
            return None;
        }
        serde_json::from_value::<agentterm_core::automation::RuntimeStatus>(
            value.get("value")?.clone(),
        )
        .ok()
    });
    let mut complete = false;
    if let Some(runtime) = runtime {
        complete = runtime.daemon_pid.is_some()
            && runtime.daemon_started_at.is_some()
            && runtime
                .workers
                .iter()
                .all(|worker| worker.pid != 0 && worker.process_started_at.is_some());
        for worker in runtime.workers {
            roots.push(ResourceRoot {
                kind: "worker",
                id: format!(
                    "worker:{}:{}:{}:{}",
                    worker.run_id, worker.role, worker.loop_index, worker.lease_epoch
                ),
                label: format!("{} · {}", worker.role, worker.run_id),
                pid: Some(worker.pid),
                started_at: worker.process_started_at,
            });
        }
        roots.push(ResourceRoot {
            kind: "daemon",
            id: "daemon".into(),
            label: "本地 daemon".into(),
            pid: runtime.daemon_pid,
            started_at: runtime.daemon_started_at,
        });
    }
    let pid = std::process::id();
    roots.push(ResourceRoot {
        kind: "desktop",
        id: "desktop".into(),
        label: "桌面工作台".into(),
        pid: Some(pid),
        started_at: process_birth(pid),
    });
    sampler.sample(roots, complete)
}

// Record non-interactive Agent children at spawn time as well as interactive
// sessions. Drop removes the registration only for that process identity.
static TRANSIENT: std::sync::OnceLock<Mutex<HashMap<ProcessIdentity, ResourceRoot>>> =
    std::sync::OnceLock::new();

fn transient_registry() -> &'static Mutex<HashMap<ProcessIdentity, ResourceRoot>> {
    TRANSIENT.get_or_init(Default::default)
}

fn transient_roots() -> Vec<ResourceRoot> {
    let mut roots = transient_registry()
        .lock()
        .map(|registry| registry.values().cloned().collect::<Vec<_>>())
        .unwrap_or_default();
    roots.sort_by(|a, b| a.id.cmp(&b.id));
    roots
}

pub(crate) struct TransientProcess(Option<ProcessIdentity>);

impl TransientProcess {
    pub(crate) fn register(pid: u32, label: &str) -> Self {
        let birth = process_birth(pid);
        let started_at = birth.unwrap_or_default();
        let identity = ProcessIdentity { pid, started_at };
        if let Ok(mut registry) = transient_registry().lock() {
            registry.insert(
                identity,
                ResourceRoot {
                    kind: "agent",
                    id: format!("agent:{pid}:{started_at}"),
                    label: label.into(),
                    pid: Some(pid),
                    started_at: birth,
                },
            );
        }
        Self(Some(identity))
    }
}

impl Drop for TransientProcess {
    fn drop(&mut self) {
        if let Some(identity) = self.0
            && let Ok(mut registry) = transient_registry().lock()
        {
            registry.remove(&identity);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(pid: u32, parent_pid: u32, birth: u64, memory: u64, cpu: u64) -> (u32, ProcessEntry) {
        (
            pid,
            ProcessEntry {
                parent_pid,
                sample: Some(ProcessSample {
                    identity: ProcessIdentity {
                        pid,
                        started_at: birth,
                    },
                    resident_bytes: memory,
                    cpu_ns: cpu,
                }),
            },
        )
    }

    fn root(kind: &'static str, pid: u32, birth: u64) -> ResourceRoot {
        ResourceRoot {
            kind,
            id: kind.into(),
            label: kind.into(),
            pid: Some(pid),
            started_at: Some(birth),
        }
    }

    #[test]
    fn groups_descendants_without_double_counting_and_uses_counter_deltas() {
        let roots = [
            root("session", 20, 200),
            root("worker", 40, 400),
            root("daemon", 30, 300),
            root("desktop", 10, 100),
        ];
        let mut table = HashMap::from([
            entry(10, 1, 100, 100, 100_000_000),
            entry(11, 10, 110, 110, 100_000_000),
            entry(20, 10, 200, 200, 100_000_000),
            entry(21, 20, 210, 210, 100_000_000),
            entry(30, 10, 300, 300, 100_000_000),
            entry(40, 30, 400, 400, 100_000_000),
            entry(41, 40, 410, 410, 100_000_000),
        ]);
        let (first, counters) = summarize(&table, &roots, None);
        assert_eq!(
            first
                .iter()
                .map(|row| row.process_count)
                .collect::<Vec<_>>(),
            vec![2, 2, 1, 2]
        );
        assert_eq!(
            first
                .iter()
                .map(|row| row.resident_bytes.unwrap())
                .sum::<u64>(),
            1730
        );
        assert!(first.iter().all(|row| row.cpu_percent.is_none()));
        for entry in table.values_mut() {
            entry.sample.as_mut().unwrap().cpu_ns += 250_000_000;
        }
        let (second, _) = summarize(&table, &roots, Some((&counters, Duration::from_secs(1))));
        assert_eq!(second[0].cpu_percent, Some(50.0));
        assert_eq!(second[2].cpu_percent, Some(25.0));
        table.insert(20, entry(20, 10, 999, 999, 1).1);
        let (reused, _) = summarize(&table, &roots, Some((&counters, Duration::from_secs(1))));
        assert!(reused[0].partial);
        assert_eq!(reused[0].resident_bytes, None);
        assert_eq!(reused[3].resident_bytes, Some(210));
        table.remove(&41);
        let (exited, _) = summarize(&table, &roots, Some((&counters, Duration::from_secs(1))));
        assert_eq!(exited[1].process_count, 1);
        assert_eq!(exited[1].cpu_percent, None);
    }

    #[test]
    fn partial_resource_groups_fail_closed_for_missing_roots_and_inconsistent_births() {
        let roots = [root("desktop", 10, 100), root("session", 20, 200)];
        let mut table = HashMap::from([
            entry(10, 1, 100, 100, 100_000_000),
            entry(11, 10, 90, 110, 100_000_000),
            entry(12, 10, 120, 120, 100_000_000),
        ]);
        table.get_mut(&12).unwrap().sample = None;

        let (snapshot, _) = summarize(&table, &roots, None);

        assert!(snapshot[0].partial);
        assert_eq!(snapshot[0].process_count, 1);
        assert_eq!(snapshot[0].resident_bytes, Some(100));
        assert_eq!(snapshot[0].cpu_percent, None);
        assert!(snapshot[1].partial);
        assert_eq!(snapshot[1].process_count, 0);
        assert_eq!(snapshot[1].resident_bytes, None);
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn samples_real_owned_process_and_child_without_reading_other_processes() {
        use std::process::{Command, Stdio};
        let mut command = if cfg!(windows) {
            let mut command = Command::new("ping.exe");
            command.args(["-n", "10", "127.0.0.1"]);
            command
        } else {
            let mut command = Command::new("/bin/sleep");
            command.arg("10");
            command
        };
        let mut child = command
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        let own_pid = std::process::id();
        let child_root = root("session", pid, process_birth(pid).unwrap());
        let desktop_root = root("desktop", own_pid, process_birth(own_pid).unwrap());
        let sampler = ResourceSampler::default();
        let snapshot = sampler
            .sample(vec![child_root.clone(), desktop_root.clone()], true)
            .unwrap();
        assert!(snapshot.groups[0].resident_bytes.unwrap() > 0);
        assert!(snapshot.groups[1].resident_bytes.unwrap() > 0);
        assert_eq!(snapshot.groups[0].process_count, 1);
        std::thread::sleep(Duration::from_millis(600));
        let second = sampler
            .sample(vec![child_root.clone(), desktop_root.clone()], true)
            .unwrap();
        assert!(second.groups[0].cpu_percent.is_some());
        child.kill().unwrap();
        child.wait().unwrap();
        let last = sampler
            .sample(vec![child_root, desktop_root], true)
            .unwrap();
        assert!(last.groups[0].partial);
        assert_eq!(last.groups[0].resident_bytes, None);
    }
}
