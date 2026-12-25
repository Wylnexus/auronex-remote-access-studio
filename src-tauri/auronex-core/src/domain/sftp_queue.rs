//! SFTP 任务调度（PRD §10.2 / 阶段 8 / RT-10-16~23 系）。
//! 纯逻辑、无网络 I/O、可单测。
//!
//! - 全局同时运行最多 4 个任务（RT-10-16 候选，PRD §10.2）；
//! - FIFO 排队，公平分配主机任务；终端交互优先（调度入口在命令层）；
//! - 明确状态机：queued → running → completed/failed/cancelled/interrupted
//!   /unknown/integrity_failed；转换由后端集中管理（RT-10-17）；
//! - 无自动重试/续传（RT-10-20）；结果不确定标记 unknown，不算成功
//!   （RT-10-19）。

use std::collections::HashMap;

/// 任务状态（PRD §10.2）。转换只能经 [`SftpTaskQueue`] 的方法完成。
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SftpTaskStatus {
    Queued,
    Running,
    Completed,
    Failed,
    Cancelled,
    /// 传输被中断（如断连），未完成且不可续传。
    Interrupted,
    /// 结果不确定：服务端响应缺失/超时，不算成功也不算失败。
    Unknown,
    /// 校验失败：传输完成但校验和不一致。
    IntegrityFailed,
}

impl SftpTaskStatus {
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            SftpTaskStatus::Completed
                | SftpTaskStatus::Failed
                | SftpTaskStatus::Cancelled
                | SftpTaskStatus::Interrupted
                | SftpTaskStatus::Unknown
                | SftpTaskStatus::IntegrityFailed
        )
    }
}

/// 任务动作类型（阶段 8 覆盖的操作）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SftpTaskKind {
    Upload,
    Download,
    Mkdir,
    Rename,
    Delete,
}

/// 全局并发上限（PRD §10.2：最多 4 个；候选常量便于调整）。
pub const CANDIDATE_MAX_CONCURRENT_TASKS: usize = 4;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SftpTask {
    pub id: String,
    pub host_id: String,
    /// 执行该任务的 SFTP 会话 id（由命令层入队后设置）。
    pub session_id: Option<String>,
    pub kind: SftpTaskKind,
    pub remote_path: String,
    pub local_path: Option<String>,
    pub new_remote_path: Option<String>,
    pub status: SftpTaskStatus,
    /// 已传输字节数（仅 upload/download 有意义）。
    pub transferred: u64,
    /// 总字节数（进入 Running 前由调用方填充；未知为 None）。
    pub total: Option<u64>,
}

impl SftpTask {
    fn new(
        id: String,
        host_id: String,
        kind: SftpTaskKind,
        remote_path: String,
        local_path: Option<String>,
        new_remote_path: Option<String>,
    ) -> Self {
        SftpTask {
            id,
            host_id,
            session_id: None,
            kind,
            remote_path,
            local_path,
            new_remote_path,
            status: SftpTaskStatus::Queued,
            transferred: 0,
            total: None,
        }
    }

    /// 绑定执行任务的 SFTP 会话（入队后由命令层设置）。
    pub fn set_session(&mut self, session_id: &str) {
        self.session_id = Some(session_id.to_string());
    }
}

/// 调度失败原因。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueError {
    /// 队列已满（含运行中任务）。
    QueueFull,
    /// 任务不存在或已结束。
    UnknownTask,
    /// 状态转换不合法。
    InvalidTransition,
    /// 任务属于其他会话/主机，调用方无权操作。
    NotOwner,
}

/// FIFO 队列 + 并发上限 + 集中状态机。
#[derive(Debug)]
pub struct SftpTaskQueue {
    tasks: HashMap<String, SftpTask>,
    order: Vec<String>,
    max_concurrent: usize,
    next_id: u64,
}

impl Default for SftpTaskQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl SftpTaskQueue {
    pub fn new() -> Self {
        Self::with_max_concurrent(CANDIDATE_MAX_CONCURRENT_TASKS)
    }

    pub fn with_max_concurrent(max: usize) -> Self {
        SftpTaskQueue {
            tasks: HashMap::new(),
            order: Vec::new(),
            max_concurrent: max.max(1),
            next_id: 1,
        }
    }

    pub fn max_concurrent(&self) -> usize {
        self.max_concurrent
    }

    fn running_count(&self) -> usize {
        self.tasks
            .values()
            .filter(|task| task.status == SftpTaskStatus::Running)
            .count()
    }

    /// 入队新任务；队列满（含运行中）返回 [`QueueError::QueueFull`]。
    pub fn enqueue(
        &mut self,
        host_id: &str,
        kind: SftpTaskKind,
        remote_path: &str,
        local_path: Option<String>,
        new_remote_path: Option<String>,
    ) -> Result<String, QueueError> {
        if self.tasks.len() >= self.max_concurrent * 8 {
            return Err(QueueError::QueueFull);
        }
        let id = format!("sftp-task-{}", self.next_id);
        self.next_id += 1;
        self.tasks.insert(
            id.clone(),
            SftpTask::new(
                id.clone(),
                host_id.to_string(),
                kind,
                remote_path.to_string(),
                local_path,
                new_remote_path,
            ),
        );
        self.order.push(id.clone());
        Ok(id)
    }

    /// 启动下一个排队任务（若并发未满）。返回启动的任务 id。
    /// FIFO：按入队顺序取第一个 queued。
    pub fn start_next(&mut self) -> Option<String> {
        if self.running_count() >= self.max_concurrent {
            return None;
        }
        let id = self
            .order
            .iter()
            .find(|id| {
                self.tasks
                    .get(*id)
                    .is_some_and(|task| task.status == SftpTaskStatus::Queued)
            })?
            .clone();
        if let Some(task) = self.tasks.get_mut(&id) {
            task.status = SftpTaskStatus::Running;
        }
        Some(id)
    }

    /// 启动指定任务（仅当其状态为 queued 且并发未满）。
    pub fn start(&mut self, id: &str) -> Result<(), QueueError> {
        let task = self.tasks.get(id).ok_or(QueueError::UnknownTask)?;
        match task.status {
            SftpTaskStatus::Queued => {}
            _ => return Err(QueueError::InvalidTransition),
        }
        if self.running_count() >= self.max_concurrent {
            return Err(QueueError::QueueFull);
        }
        let task = self.tasks.get_mut(id).expect("checked");
        task.status = SftpTaskStatus::Running;
        Ok(())
    }

    /// 报告传输进度（仅 Running 状态可更新）。
    pub fn progress(
        &mut self,
        id: &str,
        transferred: u64,
        total: Option<u64>,
    ) -> Result<(), QueueError> {
        let task = self.tasks.get_mut(id).ok_or(QueueError::UnknownTask)?;
        if task.status != SftpTaskStatus::Running {
            return Err(QueueError::InvalidTransition);
        }
        task.transferred = transferred;
        if total.is_some() {
            task.total = total;
        }
        Ok(())
    }

    /// 终态转换（completed/failed/cancelled/interrupted/unknown/integrity_failed）。
    pub fn finish(&mut self, id: &str, status: SftpTaskStatus) -> Result<(), QueueError> {
        let task = self.tasks.get_mut(id).ok_or(QueueError::UnknownTask)?;
        if task.status != SftpTaskStatus::Running && task.status != SftpTaskStatus::Queued {
            return Err(QueueError::InvalidTransition);
        }
        if !status.is_terminal() {
            return Err(QueueError::InvalidTransition);
        }
        task.status = status;
        Ok(())
    }

    /// 用户取消：queued 或 running 均可取消（RT-10-18）。
    pub fn cancel(&mut self, id: &str) -> Result<(), QueueError> {
        let task = self.tasks.get(id).ok_or(QueueError::UnknownTask)?;
        match task.status {
            SftpTaskStatus::Queued | SftpTaskStatus::Running => {
                let task = self.tasks.get_mut(id).expect("checked");
                task.status = SftpTaskStatus::Cancelled;
                Ok(())
            }
            _ => Err(QueueError::InvalidTransition),
        }
    }

    pub fn get(&self, id: &str) -> Option<&SftpTask> {
        self.tasks.get(id)
    }

    /// 绑定任务到 SFTP 会话（入队后由命令层调用）。
    pub fn bind_session(&mut self, id: &str, session_id: &str) -> Result<(), QueueError> {
        let task = self.tasks.get_mut(id).ok_or(QueueError::UnknownTask)?;
        task.set_session(session_id);
        Ok(())
    }

    /// 所有任务，按入队顺序。
    pub fn list(&self) -> Vec<&SftpTask> {
        self.order
            .iter()
            .filter_map(|id| self.tasks.get(id))
            .collect()
    }

    /// 清理终态任务（RT-10-23），返回移除数。
    pub fn clear_finished(&mut self) -> usize {
        let before = self.tasks.len();
        let finished: Vec<String> = self
            .order
            .iter()
            .filter(|id| {
                self.tasks
                    .get(*id)
                    .is_some_and(|task| task.status.is_terminal())
            })
            .cloned()
            .collect();
        for id in finished {
            self.tasks.remove(&id);
            self.order.retain(|other| other != &id);
        }
        before - self.tasks.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue() -> SftpTaskQueue {
        SftpTaskQueue::with_max_concurrent(2)
    }

    fn enqueue_many(q: &mut SftpTaskQueue, count: usize) -> Vec<String> {
        (0..count)
            .map(|i| {
                q.enqueue(
                    "h-1",
                    SftpTaskKind::Upload,
                    &format!("/remote/f{i}"),
                    Some(format!("/local/f{i}")),
                    None,
                )
                .expect("enqueue")
            })
            .collect()
    }

    #[test]
    fn enqueue_starts_queued_and_fifo_order_is_kept() {
        let mut q = queue();
        let ids = enqueue_many(&mut q, 3);
        assert_eq!(ids.len(), 3);
        for id in &ids {
            assert_eq!(q.get(id).expect("task").status, SftpTaskStatus::Queued);
        }
        let listed = q.list();
        assert_eq!(listed[0].id, ids[0], "FIFO");
        assert_eq!(listed[2].id, ids[2]);
    }

    #[test]
    fn start_next_respects_concurrency_limit() {
        let mut q = queue();
        let ids = enqueue_many(&mut q, 4);
        let a = q.start_next().expect("first");
        let b = q.start_next().expect("second");
        assert_eq!(q.start_next(), None, "limit 2 reached");
        assert_eq!(
            vec![a.as_str(), b.as_str()],
            vec![ids[0].as_str(), ids[1].as_str()]
        );
        // 完成一个后可以继续启动
        q.finish(&a, SftpTaskStatus::Completed).expect("finish");
        let c = q.start_next().expect("third");
        assert_eq!(c, ids[2]);
    }

    #[test]
    fn start_nonqueued_task_is_invalid_transition() {
        let mut q = queue();
        let id = enqueue_many(&mut q, 1).remove(0);
        q.start(&id).expect("first start");
        assert_eq!(q.start(&id), Err(QueueError::InvalidTransition));
    }

    #[test]
    fn progress_only_updates_running_tasks() {
        let mut q = queue();
        let id = enqueue_many(&mut q, 1).remove(0);
        assert_eq!(
            q.progress(&id, 10, Some(100)),
            Err(QueueError::InvalidTransition)
        );
        q.start(&id).expect("start");
        q.progress(&id, 50, Some(100)).expect("progress");
        let task = q.get(&id).expect("task");
        assert_eq!(task.transferred, 50);
        assert_eq!(task.total, Some(100));
    }

    #[test]
    fn terminal_states_are_enforced_by_the_queue() {
        let mut q = queue();
        let id = enqueue_many(&mut q, 1).remove(0);
        q.start(&id).expect("start");
        // Running -> Completed 合法
        q.finish(&id, SftpTaskStatus::Completed).expect("complete");
        // 终态不能再转换
        assert_eq!(
            q.finish(&id, SftpTaskStatus::Failed),
            Err(QueueError::InvalidTransition)
        );
        assert_eq!(q.progress(&id, 1, None), Err(QueueError::InvalidTransition));
        assert_eq!(q.cancel(&id), Err(QueueError::InvalidTransition));
    }

    #[test]
    fn cancel_works_for_queued_and_running() {
        let mut q = queue();
        let ids = enqueue_many(&mut q, 3);
        q.start(&ids[0]).expect("start");
        q.cancel(&ids[0]).expect("cancel running");
        q.cancel(&ids[1]).expect("cancel queued");
        assert_eq!(q.get(&ids[0]).expect("t").status, SftpTaskStatus::Cancelled);
        assert_eq!(q.get(&ids[1]).expect("t").status, SftpTaskStatus::Cancelled);
        // 取消释放并发槽位
        let next = q.start_next().expect("slot freed");
        assert_eq!(next, ids[2]);
    }

    #[test]
    fn unknown_and_integrity_failed_are_recorded_not_success() {
        let mut q = queue();
        let ids = enqueue_many(&mut q, 2);
        q.start(&ids[0]).expect("start");
        q.start(&ids[1]).expect("start");
        q.finish(&ids[0], SftpTaskStatus::Unknown).expect("unknown");
        q.finish(&ids[1], SftpTaskStatus::IntegrityFailed)
            .expect("integrity");
        assert_eq!(q.get(&ids[0]).expect("t").status, SftpTaskStatus::Unknown);
        assert_eq!(
            q.get(&ids[1]).expect("t").status,
            SftpTaskStatus::IntegrityFailed
        );
        // unknown 不是成功（终态但与 completed 区分）
        assert_ne!(q.get(&ids[0]).expect("t").status, SftpTaskStatus::Completed);
    }

    #[test]
    fn interrupted_records_transfer_progress() {
        let mut q = queue();
        let id = enqueue_many(&mut q, 1).remove(0);
        q.start(&id).expect("start");
        q.progress(&id, 4096, Some(8192)).expect("progress");
        q.finish(&id, SftpTaskStatus::Interrupted)
            .expect("interrupted");
        let task = q.get(&id).expect("task");
        assert_eq!(task.status, SftpTaskStatus::Interrupted);
        assert_eq!(task.transferred, 4096);
        assert_eq!(task.total, Some(8192));
    }

    #[test]
    fn clear_finished_removes_only_terminal_tasks() {
        let mut q = queue();
        let ids = enqueue_many(&mut q, 4);
        q.start(&ids[0]).expect("start");
        q.finish(&ids[0], SftpTaskStatus::Failed).expect("fail");
        q.cancel(&ids[1]).expect("cancel");
        let removed = q.clear_finished();
        assert_eq!(removed, 2);
        assert!(q.get(&ids[0]).is_none());
        assert!(q.get(&ids[1]).is_none());
        assert!(q.get(&ids[2]).is_some(), "queued kept");
        assert!(q.get(&ids[3]).is_some());
    }

    #[test]
    fn max_concurrent_is_configurable_and_never_zero() {
        let q = SftpTaskQueue::with_max_concurrent(0);
        assert_eq!(q.max_concurrent(), 1);
        let q = SftpTaskQueue::default();
        assert_eq!(q.max_concurrent(), CANDIDATE_MAX_CONCURRENT_TASKS);
    }
}
