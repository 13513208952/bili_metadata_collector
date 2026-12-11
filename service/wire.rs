use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize)]
pub enum Command {
    Status,
    Start,
    Stop,
    Import(PathBuf),
    Output(PathBuf),
    Reset,
    Cover(PathBuf),
    Backup(PathBuf),
    Threads(u8),
    Wait([u64; 5]),
    WaitLevel { index: u8, seconds: u64 },
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Reply {
    pub message: String,
    pub status: Status,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Status {
    pub running: bool,
    pub done: u64,
    pub total: u64,
    pub threads: u8,
    pub wait: [u64; 5],
    pub lanes: Vec<Lane>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Lane {
    pub state: String,
    pub error: String,
    pub at: u64,
}
