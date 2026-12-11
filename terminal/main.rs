use clap::{Parser, Subcommand};
use metadata_collector::{
    Result, daemon, daemon_arg, path, request,
    wire::{Command, Status},
};
use std::{
    io::{self, Write},
    path::PathBuf,
};

#[derive(Parser)]
#[command(name = "collector", version, about = "Bilibili 元数据采集控制台")]
struct Args {
    #[command(subcommand)]
    command: Option<Operation>,
}

#[derive(Subcommand)]
enum Operation {
    /// 查看进度条与完成数量
    Schedule,
    /// 查看各线程状态和最近异常
    Threads,
    /// 导入任务 CSV
    Import { file: PathBuf },
    /// 导出完整成果 CSV
    Output { file: PathBuf },
    /// 设置和管理采集数据库
    Control {
        #[command(subcommand)]
        action: Control,
    },
    /// 启动后台采集
    Start,
    /// 立即取消采集，丢弃尚未提交的结果
    Stop,
}
#[derive(Subcommand)]
enum Control {
    #[command(name = "clearall_jobs")]
    Clear {
        #[arg(long)]
        yes: bool,
    },
    #[command(name = "cover_database")]
    Cover {
        file: PathBuf,
        #[arg(long)]
        yes: bool,
    },
    #[command(name = "backup_database")]
    Backup { file: PathBuf },
    #[command(name = "thread_number")]
    Number { number: u8 },
    #[command(name = "wait_time")]
    Wait {
        #[arg(num_args = 5)]
        seconds: Vec<u64>,
    },
}
fn ask(prompt: &str) -> Result<String> {
    print!("{prompt}");
    io::stdout().flush()?;
    let mut line = String::new();
    if io::stdin().read_line(&mut line)? == 0 {
        return Err("输入已关闭".into());
    }
    Ok(line.trim().into())
}
fn main() -> Result<()> {
    if daemon_arg() {
        return daemon();
    }
    let Some(operation) = Args::parse().command else {
        #[cfg(all(windows, feature = "gui"))]
        {
            return metadata_collector::graphical();
        }
        #[cfg(not(all(windows, feature = "gui")))]
        {
            use clap::CommandFactory;
            Args::command().print_help()?;
            println!();
            return Ok(());
        }
    };
    let command = match operation {
        Operation::Schedule => {
            show_progress(request(Command::Status)?.status);
            return Ok(());
        }
        Operation::Threads => {
            let s = request(Command::Status)?.status;
            println!(
                "设置 {} 线程，运行中 {} 线程",
                s.threads,
                s.lanes.iter().filter(|s| s.state == "运行中").count()
            );
            for (i, l) in s.lanes.iter().enumerate() {
                println!(
                    "线程 {}：{}；最近异常：{}；时间：{}",
                    i + 1,
                    l.state,
                    if l.error.is_empty() { "—" } else { &l.error },
                    if l.at == 0 {
                        "—".into()
                    } else {
                        chrono::DateTime::from_timestamp(l.at as i64, 0)
                            .map_or_else(|| l.at.to_string(), |t| t.to_rfc3339())
                    }
                );
            }
            return Ok(());
        }
        Operation::Import { file } => Command::Import(path(file)?),
        Operation::Output { file } => Command::Output(path(file)?),
        Operation::Start => Command::Start,
        Operation::Stop => Command::Stop,
        Operation::Control { action } => match action {
            Control::Clear { yes } => {
                if !yes && ask("将清除任务、成果及设置。输入 YES 确认：")? != "YES"
                {
                    return Ok(());
                }
                Command::Reset
            }
            Control::Cover { file, yes } => {
                if !yes && ask("将覆盖当前数据库。输入 YES 确认：")? != "YES" {
                    return Ok(());
                }
                Command::Cover(path(file)?)
            }
            Control::Backup { file } => Command::Backup(path(file)?),
            Control::Number { number } => Command::Threads(number),
            Control::Wait { seconds } => {
                let values = if seconds.is_empty() {
                    let mut vals = Vec::with_capacity(5);
                    for label in ["first", "second", "third", "fourth", "max"] {
                        vals.push(ask(&format!("{label}（秒）："))?.parse()?);
                    }
                    vals
                } else {
                    seconds
                };
                Command::Wait(values.try_into().map_err(|_| "请输入五级秒数")?)
            }
        },
    };
    println!("{}", request(command)?.message);
    Ok(())
}
fn show_progress(s: Status) {
    let ratio = if s.total > 0 {
        s.done as f64 / s.total as f64
    } else {
        0.0
    };
    let bars = (ratio * 30.0) as usize;
    println!(
        "[{}{}] {}/{} {:.1}% | {}",
        "=".repeat(bars),
        " ".repeat(30 - bars),
        s.done,
        s.total,
        ratio * 100.0,
        if s.running { "采集中" } else { "已停止" }
    );
}
