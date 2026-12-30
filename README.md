# NearDesk

自用跨平台远程协助工具（Rust 全栈），目标是在 **Windows / macOS / Linux（Ubuntu 26 Wayland & X11）** 上实现**文字锐利清晰 + 低延迟不攒帧**的远程桌面控制体验。

> 架构设计与 M1–M3 里程碑详见 [DESIGN.md](./DESIGN.md)。M2 双机联调、系统后端依赖和性能数据见 [M2 验收记录](docs/M2-VALIDATION.md)。

## 从旧版 M3 升级

[NearDesk 仓库](https://github.com/lrwh/NearDesk)的主分支是 `main`。已有 HTTPS 工作副本可执行 `git remote set-url origin https://github.com/lrwh/NearDesk.git`，SSH 用户使用 `git@github.com:lrwh/NearDesk.git`。

- 产品名为 NearDesk，命令行用 `neardesk`，Rust 包用 `neardesk-*`。请更新启动脚本和快捷方式。macOS 的应用 ID 已改为 `org.neardesk.desktop`，可能需要重新授予录屏和辅助功能权限。
- 为兼容更名前的 M3 客户端，保留协议 3 的 ALPN `remote-assist/m3/3-stream` 和连接码前缀 `ra3:`。M1 和 M2 的连接码无法用于 M3。各里程碑验证记录保留当时的日志、路径和命令。
- 环境变量使用 `NEARDESK_` 前缀。未设置时仍读取旧的 `RA_` 前缀，适用于编码设置 `HW`、`DRI`、`OPENH264`、`THREADS`，测试开关 `PREPROBE`、`ISOLATED_X11` 和打包参数 `BIN`、`DIST`。日志建议用 `RUST_LOG=neardesk_codec=info`，旧模块前缀 `remote_assist` 仍可用。

## Workspace 结构

| Crate | 职责 |
|---|---|
| `crates/protocol` | 连接握手与能力协商（Codec / `YUV444` & `NV12` / 分辨率 / 帧率）、视频帧头、键鼠/释放修饰键/RTT Ping-Pong/PLI 消息、`postcard` + `base64` 紧凑 Ticket（`ra3:...`） |
| `crates/transport` | 基于 `iroh`（QUIC + TLS 1.3 + Ed25519 + NAT 打洞 + 自建中继）；视频按帧使用独立单向流（`open_uni`）并支持在途流上限/超时触发 QUIC `RESET_STREAM` 丢弃旧帧（杜绝 HoL 阻塞）；控制走独立可靠双向流 |
| `crates/capture` | 统一 `ScreenCapturer` Trait + `SyntheticCapturer`（无头压测/文字清晰度测试图）+ Linux X11（纯 Rust `x11rb`）+ Linux Wayland Portal + PipeWire（可选） + macOS ScreenCaptureKit + Windows WGC |
| `crates/codec` | 统一 `VideoEncoder` / `VideoDecoder` Trait；默认内建 OpenH264 软编解（零 B 帧、`CameraVideoRealTime`、BT.709 VUI、按需 IDR、动态码率，**无需预装 FFmpeg/nasm 即可开箱编译**）；可选 `hwcodec` FFmpeg 硬件编解码（VideoToolbox / NVENC / VAAPI） |
| `crates/input` | 统一 `InputInjector` Trait + 归一化坐标 `(0.0..1.0)` 安全多屏映射 + 修饰键状态机与断连/失焦防卡键（`release_all_modifiers`）+ `enigo` 跨平台注入与 `MockInjector` |
| `crates/app` | `eframe`（`winit` + `wgpu` + `egui`）一体化桌面端（主控/被控双模式）、自定义 **WGSL BT.709 Fragment Shader**（GPU 直接渲染 `NV12` 与 `YUV444` 平面）、长度=1 最新帧覆盖队列、顶部 HUD 状态栏，以及 `--headless-loopback-bench` 无头端到端基准压测 |
| `deploy/iroh-relay` | 本机 / 局域网与生产 VPS 的 `iroh-relay` 启动脚本、配置模板与 Docker Compose |

## 快速开始

### 1. 编译与运行测试

使用 Rust 1.93、C/C++ 编译器和 pkg-config。Ubuntu 还需 libxkbcommon-dev，详见联调手册。
```bash
cargo build --workspace
cargo test --workspace
```

### 2. 无头端到端编解码 + QUIC 传输基准测试
无需显示器即可验证 `SyntheticCapturer → OpenH264 → iroh QUIC (open_uni) → OpenH264 Decoder → LatestFrameSlot` 全链路吞吐与延迟：
```bash
cargo run --release -p neardesk-app -- --headless-loopback-bench --frames 60 --width 1280 --height 720
```

### 3. 启动本机中继（可选，用于跨网段/NAT 联调）
```bash
./deploy/iroh-relay/start-local-relay.sh dev
```
详见 [deploy/iroh-relay/README.md](./deploy/iroh-relay/README.md)。

### 4. 启动桌面客户端
- **GUI 模式（默认，内置「共享屏幕 / 远程协助」切换）**：
  ```bash
  cargo run --release -p neardesk-app
  ```
- **CLI 直接启动被控端（共享屏幕）**：
  ```bash
  cargo run --release -p neardesk-app -- --mode host --relay-url http://127.0.0.1:3340
  # 有窗口时可用 --synthetic 显示测试图并禁用输入，纯无头请用上方基准命令
  ```
- **CLI 直接启动主控端（远程协助）**：
  ```bash
  cargo run --release -p neardesk-app -- --mode client --relay-url http://127.0.0.1:3340 --ticket ra3:...
  ```

桌面默认使用官方中继，传入 `--no-relay` 可限制为直连。基准默认仅直连，指定 `--relay-url` 时强制经过中继。详见[中继健康检查与 TLS 配置](deploy/iroh-relay/README.md)。

**每次接入需被控端确认，30 秒超时拒绝。** 只向可信对象共享，通过被控端 Disconnect 撤销。请勿将 Ticket 写入日志或截图，主控端优先在 GUI 粘贴，命令行参数可能出现在历史记录中。

## M3 接入与打包

代打包请先看[三端 Release 打包说明](docs/PACKAGING.md)，其中包含 macOS 原生构建、临时签名、验证和回传步骤。

参阅[安装、权限和三端联调指南](docs/USER-GUIDE.md)与[M3 验证记录](docs/M3-VALIDATION.md)。两端使用协议 3。核对主控 NodeId，再选择允许控制、仅查看或拒绝。顶部可一键断开或切换权限。控制模式默认双向同步新复制的 UTF-8 文本（每条最多 1 MiB），处理敏感信息前取消勾选。仅查看或任一端关闭时双方暂停。主控工具栏可切换 Cmd ↔ Ctrl，跨 macOS 默认开启，CLI 用 `--swap-cmd-ctrl false` 关闭。`--auto-accept` 仅可配合进程内合成回环基准，桌面连接始终需要确认。

各平台在源码根目录执行对应脚本，产物在 `target/dist`，默认使用本机构建的 release 版本。

- Ubuntu 26 运行 `./packaging/linux/package-deb.sh`，用 apt 安装本地 deb。
- macOS 14+ 运行 `ADHOC_SIGN=1 ./packaging/macos/package-app.sh`，省略环境变量可跳过临时签名。
- Windows PowerShell 运行 `./packaging/windows/package-zip.ps1`，解压后启动 neardesk.exe。

## 画质和性能

- 两端使用相同版本。控制协议及 ALPN 已升级，M1 和旧 M2 构建无法与当前版本互通。顶部状态栏可切换显示器，查看接收帧率、渲染提交帧率、码率、丢帧及覆盖数。
- OpenH264 默认启用四线程流畅模式。可用 `NEARDESK_OPENH264=screen` 切换编码策略，用 `NEARDESK_THREADS=2` 调节线程数。无变化时停止发送视频，输入或变化会恢复发送。
- 硬件编解码与 Wayland 分别由 `hwcodec` 和 `wayland-pipewire` 启用。参阅 [M2 配置与验证](docs/M2-VALIDATION.md) 了解运行时依赖、硬件探测和持久 FFmpeg 的冷启动与稳态性能。
- [M1 验收记录](docs/M1-VALIDATION.md) 和 [M1 联调步骤](docs/M1-SETUP.md) 保留作历史参考。
