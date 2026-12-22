use super::*;

#[derive(Clone)]
pub(crate) struct AcpWriter {
    tx: mpsc::SyncSender<String>,
    closed: Arc<AtomicBool>,
    /// Count of accepted frames not yet written+flushed by the worker, with a
    /// condition variable notified after every successful flush.
    /// `None` only for channel-only test writers.
    pending: Option<Arc<(Mutex<usize>, std::sync::Condvar)>>,
}

/// Sink wrapper that decrements the in-flight frame count when a flush
/// succeeds, so `block_and_flush` can wait until queued frames hit the pipe.
struct TrackedSink<W> {
    inner: W,
    pending: Arc<(Mutex<usize>, std::sync::Condvar)>,
}

impl<W: Write> Write for TrackedSink<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.inner.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        let result = self.inner.flush();
        if result.is_ok()
            && let Ok(mut count) = self.pending.0.lock()
        {
            *count = count.saturating_sub(1);
            self.pending.1.notify_all();
        }
        result
    }
}

impl AcpWriter {
    #[cfg(test)]
    pub(super) fn from_channel(tx: mpsc::SyncSender<String>) -> Self {
        Self {
            tx,
            closed: Arc::new(AtomicBool::new(false)),
            pending: None,
        }
    }

    pub(super) fn spawn(stdin: ChildStdin) -> Self {
        Self::spawn_writer(stdin)
    }

    /// Spawn the writer thread over any sink. `ChildStdin` is the production
    /// sink; tests use a shared buffer to observe flush ordering.
    pub(super) fn spawn_writer(stdin: impl Write + Send + 'static) -> Self {
        let (tx, rx) = mpsc::sync_channel::<String>(WRITER_QUEUE_CAP);
        let closed = Arc::new(AtomicBool::new(false));
        let closed_worker = Arc::clone(&closed);
        let pending = Arc::new((Mutex::new(0usize), std::sync::Condvar::new()));
        let mut sink = TrackedSink {
            inner: stdin,
            pending: Arc::clone(&pending),
        };
        std::thread::spawn(move || {
            write_queued_lines(&mut sink, &rx, &closed_worker);
        });
        Self {
            tx,
            closed,
            pending: Some(pending),
        }
    }

    pub(super) fn send_json(&self, value: &Value) -> Result<(), String> {
        if self.closed.load(Ordering::SeqCst) {
            return Err("ACP 会话已关闭，无法发送请求".to_string());
        }
        let serialized =
            serde_json::to_string(value).map_err(|_| "无法序列化 ACP 请求".to_string())?;
        match self.pending.as_ref() {
            Some(pending) => {
                let Ok(mut count) = pending.0.lock() else {
                    return Err("ACP 写入状态不可用".to_string());
                };
                match self.tx.try_send(serialized) {
                    Ok(()) => {
                        *count += 1;
                        Ok(())
                    }
                    Err(mpsc::TrySendError::Full(_)) => {
                        Err("ACP 请求队列已满，请稍后再试".to_string())
                    }
                    Err(mpsc::TrySendError::Disconnected(_)) => {
                        Err("ACP 会话写入通道已关闭".to_string())
                    }
                }
            }
            None => self.tx.try_send(serialized).map_err(|error| match error {
                mpsc::TrySendError::Full(_) => "ACP 请求队列已满，请稍后再试".to_string(),
                mpsc::TrySendError::Disconnected(_) => "ACP 会话写入通道已关闭".to_string(),
            }),
        }
    }

    pub(super) fn block(&self) {
        self.closed.store(true, Ordering::SeqCst);
    }

    /// Stop accepting new frames and wait up to `timeout` for every accepted
    /// frame (notably `session/close`) to be written and flushed. Returns
    /// `true` when all queued frames reached the pipe within the budget.
    pub(super) fn block_and_flush(&self, timeout: std::time::Duration) -> bool {
        self.closed.store(true, Ordering::SeqCst);
        let Some(pending) = self.pending.as_ref() else {
            return false;
        };
        let Ok(mut count) = pending.0.lock() else {
            return false;
        };
        let deadline = std::time::Instant::now() + timeout;
        loop {
            if *count == 0 {
                return true;
            }
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                return false;
            }
            let Ok((guard, _)) = pending.1.wait_timeout(count, remaining) else {
                return false;
            };
            count = guard;
        }
    }
}

/// Write queued JSON-RPC lines in order. `closed` only stops new `send_json`
/// calls: frames that are already queued (notably `session/close`) are still
/// written and flushed before the worker exits.
pub(crate) fn write_queued_lines(
    stdin: &mut impl Write,
    rx: &mpsc::Receiver<String>,
    closed: &AtomicBool,
) {
    fn write_line(stdin: &mut impl Write, line: &str) -> bool {
        stdin.write_all(line.as_bytes()).is_ok()
            && stdin.write_all(b"\n").is_ok()
            && stdin.flush().is_ok()
    }
    loop {
        let Ok(line) = rx.recv() else {
            break;
        };
        if !write_line(stdin, &line) {
            break;
        }
        if closed.load(Ordering::SeqCst) {
            while let Ok(extra) = rx.try_recv() {
                if !write_line(stdin, &extra) {
                    closed.store(true, Ordering::SeqCst);
                    return;
                }
            }
            break;
        }
    }
    closed.store(true, Ordering::SeqCst);
}
