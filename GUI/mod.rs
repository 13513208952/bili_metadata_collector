use crate::{
    Result, request,
    wire::{Command, Reply},
};
use slint::{ComponentHandle, Weak};
use std::time::Duration;

slint::slint! {
    import { AboutSlint, Button, LineEdit, ScrollView, VerticalBox, HorizontalBox } from "std-widgets.slint";
    component WaitEntry inherits LineEdit {
        min-width: 36px;
        preferred-width: 75px;
        horizontal-stretch: 1;
    }
    export component Dashboard inherits Window {
        title: "Bilibili 元数据采集器";
        min-width: 675px;
        min-height: 510px;
        background: #eef3fa;
        in-out property <int> page: 0;
        in-out property <bool> running: false;
        in-out property <bool> busy: false;
        in-out property <bool> polling: false;
        in-out property <float> progress: 0;
        in-out property <string> summary: "正在连接后台…";
        in-out property <string> lanes;
        in-out property <string> message;
        in-out property <string> thread-value: "1";
        in-out property <string> wait-a: "60";
        in-out property <string> wait-b: "120";
        in-out property <string> wait-c: "240";
        in-out property <string> wait-d: "480";
        in-out property <string> wait-e: "600";
        in-out property <int> confirm: 0;
        callback dispatch(int);
        VerticalLayout {
            padding: 22px;
            spacing: 14px;
            Rectangle {
                height: 84px;
                border-radius: 12px;
                background: #132644;
                VerticalLayout {
                    padding: 12px;
                    spacing: 5px;
                    Text { text: "Bilibili 元数据采集器"; color: #ffffff; font-size: 24px; font-weight: 700; }
                    Text { text: root.running ? "后台正在独立运行 · 关闭控制台不停止采集" : "便携控制台 · GUI 与终端共享同一后台"; color: #a9c2ec; font-size: 13px; }
                }
            }
            HorizontalBox {
                padding: 0px;
                Button { text: "进度"; checked: root.page == 0; clicked => { root.page = 0; root.confirm = 0; } }
                Button { text: "导入 / 导出"; checked: root.page == 1; clicked => { root.page = 1; root.confirm = 0; } }
                Button { text: "数据库管理"; checked: root.page == 2; clicked => { root.page = 2; root.confirm = 0; } }
                Button { text: "采集管理"; checked: root.page == 3; clicked => { root.page = 3; root.confirm = 0; } }
                Button { text: "关于"; checked: root.page == 4; clicked => { root.page = 4; root.confirm = 0; } }
            }
            Rectangle {
                vertical-stretch: 1;
                border-radius: 12px;
                background: #ffffff;
                if root.page == 0: VerticalLayout {
                    padding: 16px;
                    spacing: 10px;
                    Text { text: root.summary; font-size: 17px; color: #173458; }
                    Rectangle {
                        height: 10px;
                        border-radius: 5px;
                        background: #e0eaf8;
                        Rectangle { x: 0; y: 0; height: parent.height; width: parent.width * root.progress; background: #286bc7; border-radius: 5px; }
                    }
                    ScrollView { viewport-height: max(self.height, detail.preferred-height); detail := Text { text: root.lanes; wrap: word-wrap; color: #173458; width: parent.width; } }
                }
                if root.page == 1: VerticalBox {
                    alignment: start;
                    Text { text: "任务和成果使用相同的 CSV 模板。仅导出已完整的 AV。"; color: #173458; }
                    Button { text: "导入任务 CSV"; enabled: !root.busy; clicked => { root.dispatch(1); } }
                    Button { text: "导出成果 CSV"; enabled: !root.busy; clicked => { root.dispatch(2); } }
                }
                if root.page == 2: VerticalBox {
                    alignment: start;
                    Button { text: "恢复出厂（清空数据库）"; enabled: !root.busy; clicked => { root.confirm = 3; } }
                    Button { text: "用 SQLite 文件覆盖当前库"; enabled: !root.busy; clicked => { root.confirm = 4; } }
                    Button { text: "备份完整 SQLite 数据库"; enabled: !root.busy; clicked => { root.dispatch(5); } }
                    if root.confirm != 0: Text { text: "此操作将停止采集并移除当前数据库的任务、成果和设置。确认继续？"; color: #8d2b21; wrap: word-wrap; }
                    if root.confirm != 0: HorizontalBox {
                        Button { text: "取消"; clicked => { root.confirm = 0; } }
                        Button { text: "确认操作"; enabled: !root.busy; clicked => { root.dispatch(root.confirm); root.confirm = 0; } }
                    }
                }
                if root.page == 3: VerticalBox {
                    alignment: start;
                    HorizontalBox {
                        Text { text: "采集线程数（1–10）"; color: #173458; vertical-alignment: center; }
                        LineEdit { text <=> root.thread-value; }
                        Button { text: "保存线程数"; enabled: !root.busy; clicked => { root.dispatch(6); } }
                    }
                    Text { text: "每线程的五级等待时间（秒，依次不减）"; color: #173458; }
                    HorizontalBox {
                        VerticalBox { Text { text: "一级"; } WaitEntry { text <=> root.wait-a; } Button { text: "确认"; enabled: !root.busy; clicked => { root.dispatch(10); } } }
                        VerticalBox { Text { text: "二级"; } WaitEntry { text <=> root.wait-b; } Button { text: "确认"; enabled: !root.busy; clicked => { root.dispatch(11); } } }
                        VerticalBox { Text { text: "三级"; } WaitEntry { text <=> root.wait-c; } Button { text: "确认"; enabled: !root.busy; clicked => { root.dispatch(12); } } }
                        VerticalBox { Text { text: "四级"; } WaitEntry { text <=> root.wait-d; } Button { text: "确认"; enabled: !root.busy; clicked => { root.dispatch(13); } } }
                        VerticalBox { Text { text: "五级（最大）"; } WaitEntry { text <=> root.wait-e; } Button { text: "确认"; enabled: !root.busy; clicked => { root.dispatch(14); } } }
                    }
                }
                if root.page == 4: AboutSlint {}
            }
            Text { text: root.message; color: #334e76; wrap: word-wrap; }
            HorizontalLayout {
                alignment: center;
                Button { text: root.running ? "停止所有采集" : "启动所有采集"; enabled: !root.busy; clicked => { root.dispatch(8); } }
            }
        }
    }
}

fn view(ui: &Dashboard, result: Result<Reply>, refresh_options: bool) {
    match result {
        Ok(reply) => {
            let s = reply.status;
            ui.set_running(s.running);
            let fraction = if s.total == 0 {
                0.0
            } else {
                s.done as f64 / s.total as f64
            };
            ui.set_progress(fraction as f32);
            let active = s.lanes.iter().filter(|l| l.state == "运行中").count();
            ui.set_summary(
                format!(
                    "完成 {} / {}  ·  {:.1}%  ·  运行中 {} 线程",
                    s.done,
                    s.total,
                    100.0 * fraction,
                    active
                )
                .into(),
            );
            ui.set_lanes(
                s.lanes
                    .iter()
                    .enumerate()
                    .map(|(i, l)| {
                        let at = if l.at == 0 {
                            "—".into()
                        } else {
                            chrono::DateTime::from_timestamp(l.at as i64, 0).map_or_else(
                                || l.at.to_string(),
                                |t| t.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
                            )
                        };
                        format!(
                            "线程 {} · {}\n  上次异常：{}\n  时间：{}\n",
                            i + 1,
                            l.state,
                            if l.error.is_empty() { "—" } else { &l.error },
                            at
                        )
                    })
                    .collect::<String>()
                    .into(),
            );
            if !reply.message.is_empty() {
                ui.set_message(reply.message.into());
            }
            if refresh_options {
                ui.set_thread_value(s.threads.to_string().into());
                ui.set_wait_a(s.wait[0].to_string().into());
                ui.set_wait_b(s.wait[1].to_string().into());
                ui.set_wait_c(s.wait[2].to_string().into());
                ui.set_wait_d(s.wait[3].to_string().into());
                ui.set_wait_e(s.wait[4].to_string().into());
            }
        }
        Err(e) => ui.set_message(e.to_string().into()),
    }
}

fn send(ui: Weak<Dashboard>, command: Command, refresh: bool) {
    std::thread::spawn(move || {
        let result = request(command);
        let _ = ui.upgrade_in_event_loop(move |ui| {
            ui.set_busy(false);
            view(&ui, result, refresh);
        });
    });
}

fn poll(ui: Weak<Dashboard>) {
    std::thread::spawn(move || {
        let result = request(Command::Status);
        let _ = ui.upgrade_in_event_loop(move |ui| {
            ui.set_polling(false);
            if !ui.get_busy() {
                view(&ui, result, false);
            }
        });
    });
}

pub fn run() -> Result<()> {
    let ui = Dashboard::new().map_err(|e| e.to_string())?;
    let weak = ui.as_weak();
    ui.on_dispatch(move |action| {
        let Some(ui) = weak.upgrade() else { return };
        let csv = || rfd::FileDialog::new().add_filter("CSV", &["csv"]);
        let db = || rfd::FileDialog::new().add_filter("SQLite", &["sqlite", "db", "sqlite3"]);
        let command = match action {
            1 => csv().pick_file().map(Command::Import),
            2 => csv()
                .set_file_name("成果.csv")
                .save_file()
                .map(Command::Output),
            3 => Some(Command::Reset),
            4 => db().pick_file().map(Command::Cover),
            5 => db()
                .set_file_name("collector.sqlite")
                .save_file()
                .map(Command::Backup),
            6 => match ui.get_thread_value().trim().parse() {
                Ok(n) => Some(Command::Threads(n)),
                Err(_) => {
                    ui.set_message("请输入 1–10 的整数".into());
                    None
                }
            },
            10..=14 => {
                let index = (action - 10) as usize;
                let fields = [
                    ui.get_wait_a(),
                    ui.get_wait_b(),
                    ui.get_wait_c(),
                    ui.get_wait_d(),
                    ui.get_wait_e(),
                ];
                match fields[index].trim().parse::<u64>() {
                    Ok(seconds) => Some(Command::WaitLevel {
                        index: index as u8,
                        seconds,
                    }),
                    Err(_) => {
                        ui.set_message("等待时间须为整数秒".into());
                        None
                    }
                }
            }
            8 => Some(if ui.get_running() {
                Command::Stop
            } else {
                Command::Start
            }),
            _ => None,
        };
        if let Some(command) = command {
            ui.set_busy(true);
            send(ui.as_weak(), command, true);
        }
    });
    let timer = slint::Timer::default();
    let weak = ui.as_weak();
    ui.set_busy(true);
    send(ui.as_weak(), Command::Status, true);
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_secs(1),
        move || {
            if let Some(ui) = weak.upgrade() {
                if !ui.get_busy() && !ui.get_polling() {
                    ui.set_polling(true);
                    poll(ui.as_weak());
                }
            }
        },
    );
    ui.run().map_err(|e| e.to_string().into())
}
