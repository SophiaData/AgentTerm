use super::*;

impl BoardService {
    pub fn open(
        database_path: &Path,
        legacy_path: &Path,
        daemon_instance_id: &str,
    ) -> Result<Self, RepositoryError> {
        Self::open_with_runtime(database_path, legacy_path, daemon_instance_id, true)
    }

    pub(crate) fn with_main_ledger_path(mut self, path: std::path::PathBuf) -> Self {
        Arc::get_mut(&mut self.inner)
            .expect("board is uniquely owned during initialization")
            .main_ledger_path = path;
        self
    }

    #[cfg(test)]
    pub(crate) fn open_for_test(
        database_path: &Path,
        legacy_path: &Path,
        daemon_instance_id: &str,
    ) -> Result<Self, RepositoryError> {
        Self::open_with_runtime(database_path, legacy_path, daemon_instance_id, false)
    }

    #[cfg(test)]
    pub(crate) fn open_for_test_with_runtime(
        database_path: &Path,
        legacy_path: &Path,
        daemon_instance_id: &str,
        workflow_runtime_enabled: bool,
    ) -> Result<Self, RepositoryError> {
        Self::open_with_runtime(
            database_path,
            legacy_path,
            daemon_instance_id,
            workflow_runtime_enabled,
        )
    }

    #[cfg(test)]
    pub(super) fn set_max_concurrent_workers(&mut self, limit: usize) {
        Arc::get_mut(&mut self.inner)
            .expect("a test board must be uniquely owned to change its limits")
            .max_concurrent_workers = limit;
    }

    pub(super) fn open_with_runtime(
        database_path: &Path,
        legacy_path: &Path,
        daemon_instance_id: &str,
        workflow_runtime_enabled: bool,
    ) -> Result<Self, RepositoryError> {
        let repository = SqliteBoardRepository::open(database_path)?;
        repository.migrate_legacy_json(legacy_path)?;
        let revision = repository.board_revision()?;
        repository.recover_orphan_leases(
            daemon_instance_id,
            now_millis(),
            crate::process::stop_orphan,
        )?;
        let repository = Arc::new(Mutex::new(repository));
        let (writer, receiver) = sync_channel::<BoardWriteJob>(BOARD_WRITE_QUEUE);
        let writer_thread = thread::Builder::new()
            .name("agentterm-board-writer".to_string())
            .spawn(move || {
                for job in receiver {
                    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).is_err() {
                        eprintln!("AgentTerm board writer job panicked");
                    }
                }
            })
            .map_err(RepositoryError::Io)?;
        let heartbeat_stop = Arc::new(AtomicBool::new(false));
        let max_concurrent_workers = MAX_ACTIVE_WORKERS_DEFAULT;
        let heartbeat_thread = start_lease_heartbeat(
            Arc::clone(&repository),
            writer.clone(),
            daemon_instance_id.to_owned(),
            Arc::clone(&heartbeat_stop),
        )
        .map_err(RepositoryError::Io)?;
        Ok(Self {
            inner: Arc::new(BoardState {
                repository,
                daemon_instance_id: daemon_instance_id.to_owned(),
                legacy_path: legacy_path.to_path_buf(),
                main_ledger_path: database_path.with_file_name("agentterm-main-task-ledger.log"),
                writer: Mutex::new(Some(writer)),
                writer_thread: Mutex::new(Some(writer_thread)),
                revision: Arc::new(AtomicU64::new(revision)),
                sequence: Arc::new(AtomicU64::new(revision)),
                bot_comm_sequence: Arc::new(AtomicU64::new(0)),
                subscribers: Arc::new(Mutex::new(Vec::new())),
                heartbeat_stop,
                heartbeat_thread: Mutex::new(Some(heartbeat_thread)),
                max_concurrent_workers,
                workflow_runtime_enabled,
                workers: Mutex::new(HashMap::new()),
                dispatch_locks: Mutex::new(HashMap::new()),
                worker_stop: Arc::new(AtomicBool::new(false)),
            }),
        })
    }

    pub fn subscribe(&self) -> std::sync::mpsc::Receiver<RpcEvent> {
        let (sender, receiver) = sync_channel(BOARD_EVENT_QUEUE);
        self.subscribers
            .lock()
            .expect("board subscriber lock poisoned")
            .push(sender);
        receiver
    }

    pub fn snapshot(&self) -> Result<BoardSnapshot, RpcError> {
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            |repository| repository.snapshot(),
        )
    }

    pub(super) fn execute<T: Send + 'static>(
        &self,
        expected_revision: Option<u64>,
        change: ChangeKind,
        appended_comms: fn(&T) -> Vec<BotComm>,
        operation: impl FnOnce(&SqliteBoardRepository) -> Result<T, RepositoryError> + Send + 'static,
    ) -> Result<T, RpcError> {
        let repository = Arc::clone(&self.repository);
        let revision = Arc::clone(&self.revision);
        let sequence = Arc::clone(&self.sequence);
        let bot_comm_sequence = Arc::clone(&self.bot_comm_sequence);
        let subscribers = Arc::clone(&self.subscribers);
        let (response, receiver) = sync_channel::<Result<T, RpcError>>(1);
        let writer = self
            .writer
            .lock()
            .map_err(|_| protocol::error("INTERNAL", "看板写队列不可用", true))?
            .clone()
            .ok_or_else(|| protocol::error("INTERNAL", "看板写队列已关闭", true))?;
        writer
            .send(Box::new(move || {
                let current = revision.load(Ordering::SeqCst);
                if expected_revision.is_some_and(|expected| expected != current) {
                    let _ = response.send(Err(repository_error(RepositoryError::StaleRevision)));
                    return;
                }
                let repository = repository
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let result = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    operation(&repository)
                })) {
                    Ok(result) => result,
                    Err(_) => {
                        let _ = response.send(Err(protocol::error(
                            "INTERNAL",
                            "看板写操作异常中止",
                            true,
                        )));
                        return;
                    }
                };
                if let Err(error) = result {
                    let _ = response.send(Err(repository_error(error)));
                    return;
                }
                let value = result.expect("checked above");
                let next_revision = repository.board_revision().unwrap_or(current);
                let comms = appended_comms(&value);
                drop(repository);
                if next_revision > current {
                    revision.store(next_revision, Ordering::SeqCst);
                    broadcast_change(&subscribers, &sequence, change, next_revision);
                }
                for comm in comms {
                    let seq = bot_comm_sequence
                        .fetch_add(1, Ordering::SeqCst)
                        .saturating_add(1);
                    broadcast(
                        &subscribers,
                        protocol::bot_comm_appended(comm, next_revision, seq),
                    );
                }
                let _ = response.send(Ok(value));
            }))
            .map_err(|_| protocol::error("INTERNAL", "看板写队列不可用", true))?;
        receiver
            .recv()
            .map_err(|_| protocol::error("INTERNAL", "看板写线程已退出", true))?
    }

    pub(super) fn mutate<T: Send + 'static>(
        &self,
        expected_revision: Option<u64>,
        operation: impl FnOnce(&SqliteBoardRepository) -> Result<T, RepositoryError> + Send + 'static,
    ) -> Result<T, RpcError> {
        self.execute(
            expected_revision,
            ChangeKind::Board,
            |_| Vec::new(),
            operation,
        )
    }

    pub(super) fn migrate_legacy(
        &self,
        expected_revision: Option<u64>,
    ) -> Result<BoardSnapshot, RpcError> {
        let legacy_path = self.legacy_path.clone();
        self.execute(
            expected_revision,
            ChangeKind::Board,
            |_| Vec::new(),
            move |repository| repository.migrate_legacy_json(&legacy_path),
        )?;
        self.snapshot()
    }

    pub(super) fn export_json(&self) -> Result<String, RpcError> {
        let path = crate::storage::data_dir()
            .map_err(|error| protocol::error("INTERNAL", error.to_string(), true))?
            .join(format!("agentterm-board-export-{}.json", now_millis()));
        let display_path = path.to_string_lossy().into_owned();
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            move |repository| repository.export_json(&path),
        )?;
        Ok(display_path)
    }
}

impl BoardService {
    pub fn shutdown(&self) {
        self.heartbeat_stop.store(true, Ordering::SeqCst);
        self.worker_stop.store(true, Ordering::SeqCst);
        if let Ok(workers) = self.workers.lock() {
            for worker in workers.values() {
                if let Ok(mut worker) = worker.lock()
                    && let Err(error) = worker.terminate()
                {
                    eprintln!("AgentTerm shutdown worker termination failed: {error}");
                }
            }
        }
        if let Some(handle) = self
            .heartbeat_thread
            .lock()
            .ok()
            .and_then(|mut handle| handle.take())
            && handle.join().is_err()
        {
            eprintln!("AgentTerm heartbeat thread panicked during shutdown");
        }
        if let Ok(mut writer) = self.writer.lock() {
            writer.take();
        }
        if let Some(handle) = self
            .writer_thread
            .lock()
            .ok()
            .and_then(|mut handle| handle.take())
            && handle.join().is_err()
        {
            eprintln!("AgentTerm board writer thread panicked during shutdown");
        }
    }

    pub(super) fn dispatch_lock(&self, key: &str) -> Arc<Mutex<()>> {
        let mut locks = self
            .dispatch_locks
            .lock()
            .expect("dispatch lock registry poisoned");
        Arc::clone(
            locks
                .entry(key.to_owned())
                .or_insert_with(|| Arc::new(Mutex::new(()))),
        )
    }
}

impl Drop for BoardService {
    fn drop(&mut self) {
        if Arc::strong_count(&self.inner) == 1 {
            self.shutdown();
        }
    }
}

fn start_lease_heartbeat(
    repository: Arc<Mutex<SqliteBoardRepository>>,
    writer: SyncSender<BoardWriteJob>,
    daemon_instance_id: String,
    stop: Arc<AtomicBool>,
) -> std::io::Result<thread::JoinHandle<()>> {
    thread::Builder::new()
        .name("agentterm-lease-heartbeat".to_string())
        .spawn(move || {
            let interval = Duration::from_secs(LEASE_HEARTBEAT_SECS);
            loop {
                let started = std::time::Instant::now();
                while started.elapsed() < interval {
                    if stop.load(Ordering::SeqCst) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(200));
                }
                let repository = Arc::clone(&repository);
                let daemon_instance_id = daemon_instance_id.clone();
                let (response, receiver) = sync_channel(1);
                let job = Box::new(move || {
                    let result = repository
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        result.renew_daemon_leases_checked(
                            &daemon_instance_id,
                            now_millis(),
                            LEASE_TTL_SECS,
                            crate::process::pid_alive,
                        )
                    }))
                    .unwrap_or_else(|_| {
                        Err(RepositoryError::Invalid("租约心跳写入异常中止".into()))
                    });
                    let _ = response.send(result);
                });
                if writer.send(job).is_err() || receiver.recv().is_err() {
                    return;
                }
            }
        })
}

fn broadcast_change(
    subscribers: &Mutex<Vec<SyncSender<RpcEvent>>>,
    sequence: &AtomicU64,
    change: ChangeKind,
    revision: u64,
) {
    match change {
        ChangeKind::None => {}
        ChangeKind::Board => {
            let seq = sequence.fetch_add(1, Ordering::SeqCst).saturating_add(1);
            broadcast(subscribers, protocol::board_changed_seq(revision, seq));
        }
        ChangeKind::Workflow => {
            let seq = sequence.fetch_add(1, Ordering::SeqCst).saturating_add(1);
            broadcast(subscribers, protocol::workflow_changed_seq(revision, seq));
            let seq = sequence.fetch_add(1, Ordering::SeqCst).saturating_add(1);
            broadcast(subscribers, protocol::board_changed_seq(revision, seq));
            let seq = sequence.fetch_add(1, Ordering::SeqCst).saturating_add(1);
            broadcast(subscribers, protocol::inbox_changed_seq(revision, seq));
            let seq = sequence.fetch_add(1, Ordering::SeqCst).saturating_add(1);
            broadcast(subscribers, protocol::runtime_changed_seq(revision, seq));
        }
        ChangeKind::Runtime => {
            let seq = sequence.fetch_add(1, Ordering::SeqCst).saturating_add(1);
            broadcast(subscribers, protocol::runtime_changed_seq(revision, seq));
        }
    }
}

pub(super) fn broadcast(subscribers: &Mutex<Vec<SyncSender<RpcEvent>>>, event: RpcEvent) {
    subscribers
        .lock()
        .expect("board subscriber lock poisoned")
        .retain(|subscriber| match subscriber.try_send(event.clone()) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => false,
        });
}
