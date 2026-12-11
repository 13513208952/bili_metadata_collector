mod acquire;
#[cfg(feature = "gui")]
#[path = "../GUI/mod.rs"]
pub mod gui;
#[cfg(target_os = "linux")]
#[path = "../linux_specified/process.rs"]
mod platform;
#[cfg(windows)]
#[path = "../windows_specified/process.rs"]
mod platform;
#[path = "../storage/mod.rs"]
mod storage;
pub mod wire;
mod worker;

use interprocess::local_socket::{GenericNamespaced, ListenerOptions, Stream, prelude::*};
use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Command as Process, Stdio},
    time::{Duration, Instant},
};
use wire::{Command, Reply};
pub type Result<T, E = Box<dyn std::error::Error + Send + Sync>> = std::result::Result<T, E>;
pub(crate) use worker::validate_settings as service_settings;
const DAEMON: &str = "--collector-daemon";
const LIMIT: u64 = 1_048_576;

pub fn runtime() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let parent = exe.parent().ok_or("无法定位程序目录")?;
    let dir = parent
        .ancestors()
        .take(6)
        .find(|root| {
            (exe.starts_with(root.join("release")) || exe.starts_with(root.join("tmp/build")))
                && root.join("Cargo.toml").is_file()
                && root.join("架构/表1.csv").is_file()
        })
        .unwrap_or(parent);
    let root = dir.join("tmp");
    fs::create_dir_all(&root)?;
    if fs::symlink_metadata(&root)?.file_type().is_symlink() {
        return Err("运行目录 tmp 不得是符号链接".into());
    }
    Ok(root.canonicalize()?)
}

fn endpoint(root: &Path) -> String {
    let mut hash = DefaultHasher::new();
    root.hash(&mut hash);
    format!("bili-metadata-v1-{:016x}", hash.finish())
}
fn connect(root: &Path) -> std::io::Result<Stream> {
    Stream::connect(endpoint(root).to_ns_name::<GenericNamespaced>()?)
}
fn session_lock(root: &Path) -> std::io::Result<fs::File> {
    fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("collector.lock"))
}
fn spawn(root: &Path) -> Result<()> {
    let mut exe = std::env::current_exe()?;
    if cfg!(target_os = "linux") && exe.file_stem().is_some_and(|s| s == "collector-gui") {
        let cli = exe.with_file_name("collector");
        if cli.is_file() {
            exe = cli;
        }
    }
    let debug = fs::File::options()
        .create(true)
        .append(true)
        .open(root.join("service.log"))?;
    let mut command = Process::new(exe);
    command
        .arg(DAEMON)
        .current_dir(root)
        .env("TMPDIR", root)
        .env("TMP", root)
        .env("TEMP", root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(debug));
    platform::detach(&mut command);
    command.spawn()?;
    Ok(())
}

fn receive<T: serde::de::DeserializeOwned>(stream: &mut Stream) -> Result<T> {
    let mut data = Vec::new();
    BufReader::new(stream)
        .take(LIMIT + 1)
        .read_until(b'\n', &mut data)?;
    if data.last() != Some(&b'\n') || data.len() as u64 > LIMIT {
        return Err("后台通信消息不完整或超出限制".into());
    }
    Ok(serde_json::from_slice(&data)?)
}
fn send<T: serde::Serialize>(stream: &mut Stream, value: &T) -> Result<()> {
    serde_json::to_writer(&mut *stream, value)?;
    stream.write_all(b"\n")?;
    stream.flush()?;
    Ok(())
}

pub fn request(command: Command) -> Result<Reply> {
    let root = runtime()?;
    let mut stream = match connect(&root) {
        Ok(stream) => stream,
        Err(_) => {
            let can_start = session_lock(&root)?.try_lock().is_ok();
            if can_start {
                spawn(&root)?;
            }
            let start = Instant::now();
            loop {
                match connect(&root) {
                    Ok(stream) => break stream,
                    Err(_) if start.elapsed() < Duration::from_secs(8) => {
                        std::thread::sleep(Duration::from_millis(50))
                    }
                    Err(e) => {
                        return Err(format!(
                            "后台连接失败：{e}；日志：{}",
                            root.join("service.log").display()
                        )
                        .into());
                    }
                }
            }
        }
    };
    #[cfg(target_os = "linux")]
    platform::same_user(&stream)?;
    send(&mut stream, &command)?;
    let reply: std::result::Result<Reply, String> = receive(&mut stream)?;
    reply.map_err(Into::into)
}

pub fn daemon_arg() -> bool {
    std::env::args_os().nth(1).is_some_and(|a| a == DAEMON)
}

pub fn daemon() -> Result<()> {
    let root = runtime()?;
    let lock = session_lock(&root)?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    let listener = ListenerOptions::new()
        .name(endpoint(&root).to_ns_name::<GenericNamespaced>()?)
        .create_sync()?;
    let (tx, rx) = tokio::sync::mpsc::channel(32);
    std::thread::spawn(move || {
        for socket in listener.incoming() {
            let Ok(mut stream) = socket else { continue };
            #[cfg(target_os = "linux")]
            if platform::same_user(&stream).is_err() {
                continue;
            }
            let tx = tx.clone();
            std::thread::spawn(move || {
                let result = (|| -> Result<Reply> {
                    let command = receive(&mut stream)?;
                    let (reply, result) = tokio::sync::oneshot::channel();
                    tx.blocking_send((command, reply))?;
                    result.blocking_recv()?
                })()
                .map_err(|e| e.to_string());
                let _ = send(&mut stream, &result);
            });
        }
    });
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?
        .block_on(worker::run(&root, rx))
}

pub fn path(value: PathBuf) -> Result<PathBuf> {
    Ok(std::path::absolute(value)?)
}
#[cfg(feature = "gui")]
pub fn graphical() -> Result<()> {
    gui::run()
}
