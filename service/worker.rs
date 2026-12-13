use super::{
    Result, acquire,
    storage::Store,
    wire::{Command, Lane, Reply, Status},
};
use std::{
    path::Path,
    time::{Duration, SystemTime},
};
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinHandle,
    time::Instant,
};

pub(crate) type Request = (Command, oneshot::Sender<Result<Reply>>);
type Outcome = std::result::Result<Vec<String>, acquire::Failure>;
type Event = (usize, u64, Outcome);
const PACE: Duration = Duration::from_secs(2);

struct Slot {
    task: Option<(i64, u8)>,
    handle: Option<JoinHandle<()>>,
    job_id: Option<u64>,
    due: Instant,
    failures: usize,
    view: Lane,
}
impl Slot {
    fn new() -> Self {
        Self {
            task: None,
            handle: None,
            job_id: None,
            due: Instant::now(),
            failures: 0,
            view: Lane {
                state: "等待中".into(),
                ..Lane::default()
            },
        }
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        if let Some(job) = self.handle.take() {
            job.abort();
        }
    }
}

struct Worker {
    store: Store,
    client: reqwest::Client,
    slots: Vec<Slot>,
    running: bool,
    threads: u8,
    wait: [u64; 5],
    serial: u64,
}

pub fn validate_settings(threads: u8, wait: [u64; 5]) -> Result<()> {
    if !(1..=10).contains(&threads) {
        return Err("线程数必须为 1 到 10".into());
    }
    if wait.iter().any(|&n| n == 0 || n > 31_536_000) || wait.windows(2).any(|w| w[0] > w[1]) {
        return Err("等待时间须为 1 到 31536000 秒，且五级须依次不减".into());
    }
    Ok(())
}

pub async fn run(root: &Path, mut commands: mpsc::Receiver<Request>) -> Result<()> {
    let store = Store::open(root)?;
    let (threads, wait) = store.options()?;
    validate_settings(threads, wait)?;
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(25))
        .user_agent("BilibiliMetadataCollector/0.1")
        .build()?;
    let mut w = Worker {
        store,
        client,
        slots: Vec::new(),
        running: false,
        threads,
        wait,
        serial: 0,
    };
    let (events, mut outcomes) = mpsc::channel(16);
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! { biased;
            command=commands.recv()=> match command {Some((command,reply))=>{let _=reply.send(w.handle(command));},None=>break},
            event=outcomes.recv()=> if let Some((i,serial,outcome))=event { w.finish(i,serial,outcome)?; },
            _=tick.tick(), if w.running => w.pump(&events)?,
        }
    }
    Ok(())
}

impl Worker {
    fn stop(&mut self) {
        self.running = false;
        self.slots.clear();
    }
    fn handle(&mut self, command: Command) -> Result<Reply> {
        let message = match command {
            Command::Status => String::new(),
            Command::Start => {
                if !self.running {
                    self.slots = (0..self.threads).map(|_| Slot::new()).collect();
                    self.running = true;
                }
                "已启动采集".into()
            }
            Command::Stop => {
                self.stop();
                "已停止采集，未提交结果已放弃".into()
            }
            Command::Import(path) => self.store.import(&path)?,
            Command::Output(path) => self.store.output(&path)?,
            Command::Reset => {
                self.stop();
                self.store.reset()?;
                (self.threads, self.wait) = self.store.options()?;
                "数据库已恢复出厂状态".into()
            }
            Command::Cover(path) => {
                self.stop();
                let msg = self.store.cover(&path)?;
                (self.threads, self.wait) = self.store.options()?;
                msg
            }
            Command::Backup(path) => self.store.backup(&path)?,
            Command::Threads(n) => {
                validate_settings(n, self.wait)?;
                self.store.set_options(n, self.wait)?;
                self.threads = n;
                if self.running {
                    self.slots.resize_with(usize::from(n), Slot::new);
                }
                format!("已设置 {n} 个采集线程")
            }
            Command::Wait(wait) => {
                validate_settings(self.threads, wait)?;
                self.store.set_options(self.threads, wait)?;
                self.wait = wait;
                "已更新五级等待时间".into()
            }
            Command::WaitLevel { index, seconds } => {
                let mut wait = self.wait;
                *wait.get_mut(usize::from(index)).ok_or("无效的等待档位")? = seconds;
                validate_settings(self.threads, wait)?;
                self.store.set_options(self.threads, wait)?;
                self.wait = wait;
                format!("已更新第 {} 级等待时间", index + 1)
            }
        };
        let (done, total) = self.store.counts()?;
        Ok(Reply {
            message,
            status: Status {
                running: self.running,
                done,
                total,
                threads: self.threads,
                wait: self.wait,
                lanes: self.slots.iter().map(|s| s.view.clone()).collect(),
            },
        })
    }
    fn pump(&mut self, output: &mpsc::Sender<Event>) -> Result<()> {
        let mut active: Vec<_> = self
            .slots
            .iter()
            .filter_map(|s| s.task.map(|(av, _)| av))
            .collect();
        for (i, slot) in self.slots.iter_mut().enumerate() {
            if slot.handle.is_some() || slot.due > Instant::now() {
                continue;
            }
            if slot.task.is_none() {
                slot.task = self.store.next(&active)?;
                if let Some((av, _)) = slot.task {
                    active.push(av);
                }
            }
            let Some((av, stage)) = slot.task else {
                slot.view.state = "已完成".into();
                continue;
            };
            let client = self.client.clone();
            let output = output.clone();
            self.serial += 1;
            let serial = self.serial;
            slot.job_id = Some(serial);
            slot.view.state = "运行中".into();
            slot.handle = Some(tokio::spawn(async move {
                let result = acquire::fetch(&client, av, stage).await;
                let _ = output.send((i, serial, result)).await;
            }));
        }
        if active.is_empty() && self.slots.iter().all(|s| s.view.state == "已完成") {
            self.running = false;
        }
        Ok(())
    }
    fn finish(&mut self, i: usize, serial: u64, outcome: Outcome) -> Result<()> {
        let Some(slot) = self.slots.get_mut(i) else {
            return Ok(());
        };
        if slot.job_id != Some(serial) {
            return Ok(());
        }
        slot.job_id = None;
        slot.handle = None;
        let (aid, stage) = slot.task.expect("reply belongs to an assigned slot");
        let outcome = outcome.and_then(|values| {
            self.store
                .complete(aid, stage, &values)
                .map_err(acquire::Failure::new)
        });
        slot.view.state = "等待中".into();
        match outcome {
            Ok(()) => {
                slot.task = None;
                slot.failures = 0;
                slot.due = Instant::now() + PACE;
            }
            Err(error) => {
                let delay = if let Some(code) = error.unavailable_code {
                    self.store.mark_unavailable(aid, code)?;
                    slot.task = None;
                    slot.failures = 0;
                    PACE.max(error.retry_after)
                } else {
                    // Do not hand a task to a different lane during a server-requested cooldown.
                    if !error.throttled && error.retry_after.is_zero() {
                        self.store.defer(aid, stage)?;
                        slot.task = None;
                    }
                    let delay =
                        Duration::from_secs(self.wait[slot.failures]).max(error.retry_after);
                    slot.failures = (slot.failures + 1).min(self.wait.len() - 1);
                    delay
                };
                slot.due = Instant::now()
                    .checked_add(delay)
                    .unwrap_or_else(|| Instant::now() + Duration::from_secs(31_536_000));
                slot.view.error = error.reason;
                slot.view.at = SystemTime::now()
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[tokio::test]
    async fn stop_discards_queued_results_and_restart_retains_pending_work() -> Result<()> {
        let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("tmp");
        let directory = tempfile::tempdir_in(tmp)?;
        let source = directory.path().join("task.csv");
        let sample = include_str!("../架构/表1.csv").lines().next().unwrap();
        fs::write(
            &source,
            format!("{sample}\n1,确认有效,1,t,2026/01/01/00/00/00,,a,0,0,0,0,0,0,0,0,0\n"),
        )?;
        let mut store = Store::open(directory.path())?;
        store.import(&source)?;
        let mut slot = Slot::new();
        slot.task = Some((1, 1));
        slot.job_id = Some(1);
        let mut worker = Worker {
            store,
            client: reqwest::Client::new(),
            slots: vec![slot],
            running: true,
            threads: 1,
            wait: [1; 5],
            serial: 1,
        };
        worker.handle(Command::Stop)?;
        worker.handle(Command::Start)?;
        worker.finish(0, 1, Ok(vec!["0".into()]))?;
        assert_eq!(worker.store.next(&[])?, Some((1, 1)));
        assert_eq!(worker.store.counts()?, (0, 1));
        worker.slots[0].due = Instant::now() + Duration::from_secs(1);
        let (tx, _rx) = mpsc::channel(1);
        worker.pump(&tx)?;
        assert!(worker.running);
        worker.slots[0].task = Some((1, 1));
        worker.slots[0].job_id = Some(2);
        worker.finish(0, 2, Ok(vec!["0".into()]))?;
        assert_eq!(worker.store.counts()?, (1, 1));
        Ok(())
    }

    #[tokio::test]
    async fn delay_and_error_state_are_independent_per_lane() -> Result<()> {
        let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("tmp");
        let directory = tempfile::tempdir_in(tmp)?;
        let store = Store::open(directory.path())?;
        let mut first = Slot::new();
        first.task = Some((1, 2));
        first.job_id = Some(1);
        let second = Slot::new();
        let second_due = second.due;
        let mut worker = Worker {
            store,
            client: reqwest::Client::new(),
            slots: vec![first, second],
            running: true,
            threads: 2,
            wait: [1, 2, 3, 4, 5],
            serial: 1,
        };
        let before = Instant::now();
        worker.finish(
            0,
            1,
            Err(acquire::Failure::http(
                reqwest::StatusCode::TOO_MANY_REQUESTS,
                Duration::from_secs(30),
            )),
        )?;
        assert!(worker.slots[0].due >= before + Duration::from_secs(30));
        assert_eq!(worker.slots[0].view.error, "HTTP 429");
        assert_eq!(worker.slots[1].due, second_due);
        assert!(worker.slots[1].view.error.is_empty());
        worker.handle(Command::Threads(1))?;
        assert_eq!(worker.slots.len(), 1);
        assert_eq!(worker.slots[0].task, Some((1, 2)));
        Ok(())
    }

    #[tokio::test]
    async fn ordinary_failures_move_to_persistent_tail_without_clearing_pending_stages()
    -> Result<()> {
        let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("tmp");
        let directory = tempfile::tempdir_in(tmp)?;
        let source = directory.path().join("tasks.csv");
        let header = include_str!("../架构/表1.csv").lines().next().unwrap();
        let row = |aid, title| {
            format!("{aid},确认有效,1,{title},2026/01/01/00/00/00,,a,0,0,0,0,0,0,0,0,0\n")
        };
        fs::write(
            &source,
            format!("{header}\n{}{}{}", row(1, "t"), row(2, "t"), row(3, "t")),
        )?;
        let mut store = Store::open(directory.path())?;
        store.import(&source)?;
        let mut worker = Worker {
            store,
            client: reqwest::Client::new(),
            slots: vec![Slot::new()],
            running: true,
            threads: 1,
            wait: [5, 10, 30, 120, 300],
            serial: 4,
        };
        for (id, aid, code) in [(1, 3, 12061), (2, 2, 62012), (3, 3, -404)] {
            worker.slots[0].task = Some((aid, 1));
            worker.slots[0].job_id = Some(id);
            worker.finish(0, id, Err(acquire::Failure::business(code, Duration::ZERO)))?;
            assert!(worker.slots[0].task.is_none());
        }
        assert_eq!(worker.store.next(&[])?, Some((1, 1)));
        assert_eq!(worker.store.next(&[1])?, Some((2, 1)));
        assert_eq!(worker.store.next(&[1, 2])?, Some((3, 1)));

        worker.slots[0].task = Some((2, 1));
        worker.slots[0].job_id = Some(4);
        worker.finish(0, 4, Err(acquire::Failure::business(-352, Duration::ZERO)))?;
        assert_eq!(worker.slots[0].task, Some((2, 1)));
        assert_eq!(worker.store.next(&[1])?, Some((2, 1)));
        drop(worker);

        let mut reopened = Store::open(directory.path())?;
        fs::write(&source, format!("{header}\n{}", row(2, "longer title")))?;
        reopened.import(&source)?;
        assert_eq!(reopened.counts()?, (0, 3));
        assert_eq!(reopened.next(&[1])?, Some((2, 1)));
        assert_eq!(reopened.next(&[1, 2])?, Some((3, 1)));
        Ok(())
    }
}
