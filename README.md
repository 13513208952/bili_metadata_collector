# Bilibili 元数据采集器

将按 AV 分配的任务 CSV 导入设备自己的 SQLite，补采缺失或异常的元数据并导出完整成果。GUI 和命令行共用一个独立后台；关闭控制台不停止采集。任务分片由使用者分配，各设备不自动同步或合并数据库。

## 下载与运行

- **Linux x86-64**：在 Ubuntu 24.04（glibc 2.39）服务器验证过终端版本。解压后运行 `./collector help`；在支持的桌面环境中运行 `./collector-gui`。无桌面的服务器只需 `collector`。Linux GUI 使用桌面的文件选择服务和系统字体。
- **Windows x64：未进行 Windows 实机测试。** 解压后双击 `collector.exe` 打开 GUI；在 PowerShell 使用 `.\collector.exe help` 调用终端模式。不需要安装 .NET、WebView 或 SQLite。

程序在可执行文件旁边的 `tmp/` 保存数据库、设置和运行文件。解压目录必须可写；备份和成果导出到你指定的位置。

```sh
./collector import '/path/to/任务.csv'
./collector start
./collector schedule
./collector threads
./collector stop
./collector output '/path/to/成果.csv'
```

任务与成果共用 [表1.csv](架构/表1.csv) 的表头和列顺序。示例行不是默认任务；待采字段可留空。导出仅包含目标元数据完整的 AV。`stop` 取消未提交工作，已入库的数据保留。`control clearall_jobs` 会清除任务、成果和设置；清空和数据库覆盖都要求确认，操作前请备份。

## 构建

使用 Rust 1.97.1 和仓库中的 `Cargo.lock`：

- Linux：`bash linux_specified/build.sh`。在较新的 glibc 系统上可指定 `COLLECTOR_ZIG` 构建 Ubuntu 24.04 兼容版。`linux_specified/metadata-collector.service` 是可选的 systemd 部署示例，不是便携包的运行前提。
- Windows：在安装 Rust MSVC x64 和 Visual C++ 构建工具的开发电脑上执行 `windows_specified/build.ps1`。这些是构建依赖，不是用户运行依赖。

## 许可与使用责任

项目源码采用 [MIT License](LICENSE)，按现状提供，不提供担保。Slint 等第三方组件保留各自的许可证；GUI 的「关于」页包含 Slint 署名。本项目不是哔哩哔哩的官方软件。使用者应遵守平台规则、限流要求及适用法律，并自行确认有权处理、保存和分享采集的数据。
