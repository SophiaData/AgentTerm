use super::*;

#[derive(Clone)]
pub(crate) struct AcpWriter {
    tx: mpsc::SyncSender<String>,
    closed: Arc<AtomicBool>,
}

impl AcpWriter {
    #[cfg(test)]
    pub(super) fn from_channel(tx: mpsc::SyncSender<String>) -> Self {
        Self {
            tx,
            closed: Arc::new(AtomicBool::new(false)),
        }
    }

    pub(super) fn spawn(mut stdin: ChildStdin) -> Self {
        let (tx, rx) = mpsc::sync_channel::<String>(WRITER_QUEUE_CAP);
        let closed = Arc::new(AtomicBool::new(false));
        let closed_worker = Arc::clone(&closed);
        std::thread::spawn(move || {
            while let Ok(line) = rx.recv() {
                if closed_worker.load(Ordering::SeqCst) {
                    break;
                }
                if stdin.write_all(line.as_bytes()).is_err()
                    || stdin.write_all(b"\n").is_err()
                    || stdin.flush().is_err()
                {
                    closed_worker.store(true, Ordering::SeqCst);
                    break;
                }
            }
            closed_worker.store(true, Ordering::SeqCst);
        });
        Self { tx, closed }
    }

    pub(super) fn send_json(&self, value: &Value) -> Result<(), String> {
        if self.closed.load(Ordering::SeqCst) {
            return Err("ACP 会话已关闭，无法发送请求".to_string());
        }
        let serialized =
            serde_json::to_string(value).map_err(|_| "无法序列化 ACP 请求".to_string())?;
        self.tx.try_send(serialized).map_err(|error| match error {
            mpsc::TrySendError::Full(_) => "ACP 请求队列已满，请稍后再试".to_string(),
            mpsc::TrySendError::Disconnected(_) => "ACP 会话写入通道已关闭".to_string(),
        })
    }

    pub(super) fn block(&self) {
        self.closed.store(true, Ordering::SeqCst);
    }
}
