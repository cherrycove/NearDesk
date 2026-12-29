# remote-assist

自用跨平台远程协助工具（Rust 全栈），目标是在 **Windows / macOS / Linux（Ubuntu 26 Wayland & X11）** 上实现**文字锐利清晰 + 低延迟不攒帧**的远程桌面控制体验。

> 架构设计与 M1–M3 里程碑详见 [DESIGN.md](./DESIGN.md)。双机联调与权限配置手册详见 [docs/M1-SETUP.md](./docs/M1-SETUP.md)。

## Workspace 结构

| Crate | 职责 |
|---|---|
| `crates/protocol` | 连接握手与能力协商（Codec / `YUV444` & `NV12` / 分辨率 / 帧率）、视频帧头、键鼠/释放修饰键/RTT Ping-Pong/PLI 消息、`postcard` + `base64` 紧凑 Ticket（`ra1:...`） |
| `crates/transport` | 基于 `iroh`（QUIC + TLS 1.3 + Ed25519 + NAT 打洞 + 自建中继）；视频按帧使用独立单向流（`open_uni`）并支持在途流上限/超时触发 QUIC `RESET_STREAM` 丢弃旧帧（杜绝 HoL 阻塞）；控制走独立可靠双向流 |
| `crates/capture` | 统一 `ScreenCapturer` Trait + `SyntheticCapturer`（无头压测/文字清晰度测试图）+ Linux X11（纯 Rust `x11rb`）+ Linux Wayland feature-gated 预留 + macOS ScreenCaptureKit + Windows WGC |
| `crates/codec` | 统一 `VideoEncoder` / `VideoDecoder` Trait；默认内建 OpenH264 软编解（零 B 帧、`ScreenContentRealTime`、BT.709 VUI、按需 IDR、动态码率，**无需预装 FFmpeg/nasm 即可开箱编译**）；预留 `hwcodec` 硬件加速抽象（VideoToolbox / NVENC / VAAPI） |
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
cargo run --release -p remote-assist-app -- --headless-loopback-bench --frames 60 --width 1280 --height 720
```

### 3. 启动本机中继（可选，用于跨网段/NAT 联调）
```bash
./deploy/iroh-relay/start-local-relay.sh dev
```
详见 [deploy/iroh-relay/README.md](./deploy/iroh-relay/README.md)。

### 4. 启动桌面客户端
- **GUI 模式（默认，内置「共享屏幕 / 远程协助」切换）**：
  ```bash
  cargo run --release -p remote-assist-app
  ```
- **CLI 直接启动被控端（共享屏幕）**：
  ```bash
  cargo run --release -p remote-assist-app -- --mode host --relay-url http://127.0.0.1:3340
  # 有窗口时可用 --synthetic 显示测试图并禁用输入，纯无头请用上方基准命令
  ```
- **CLI 直接启动主控端（远程协助）**：
  ```bash
  cargo run --release -p remote-assist-app -- --mode client --relay-url http://127.0.0.1:3340 --ticket ra1:...
  ```

桌面默认使用官方中继，传入 `--no-relay` 可限制为直连。基准默认仅直连，指定 `--relay-url` 时强制经过中继。详见[中继健康检查与 TLS 配置](deploy/iroh-relay/README.md)。

**Ticket 持有者可直接控制该会话。** 只向可信对象共享，通过被控端 Disconnect 撤销。请勿将 Ticket 写入日志或截图，主控端优先在 GUI 粘贴，命令行参数可能出现在历史记录中。

## M1 已知边界（留待 M2/M3）
- 暂不包含音频传输与剪贴板同步（计划在 M3 加入双向纯文本剪贴板）。
- 默认编解码为 OpenH264（输出 NV12）；`YUV444` GPU WGSL 渲染管线与协议能力协商已就绪，硬编 `HEVC/H.264 YUV444`（VideoToolbox / NVENC / VAAPI）与 VFR 静止降帧将在 M2 接入。
- Linux Wayland 完整桌面采集（`xdg-desktop-portal` + PipeWire）通过 `--features remote-assist-capture/wayland-pipewire` 预留，需安装系统 `libpipewire-0.3-dev` 并在实机 Ubuntu 26 GNOME/KDE 会话中联调授权。

本机复验命令与实测数据见 [M1 验收记录](docs/M1-VALIDATION.md)。
