# remote-assist 技术设计与里程碑规划

## 1. 项目定位与边界
- **定位**：自用跨平台远程协助工具（类向日葵 / ToDesk）
- **目标平台**：Windows、Linux（重点验证 Ubuntu 26 / Wayland & X11）、macOS
- **核心场景**：有值守远程协助，**前期暂不考虑音频**
- **核心体验目标**：**画面清晰（文字锐利无彩边）+ 操作流畅（低延迟、不攒帧）**
- **中继策略**：初期使用本机部署中继（`iroh-relay`），后续可无缝切换自有公网 VPS

## 2. 核心架构与技术栈（全栈 Rust）
- **Workspace 布局**：
  - `crates/protocol`：握手能力协商、视频帧头、键鼠/剪贴板消息、连接 Ticket 编解码（`postcard`）
  - `crates/transport`：基于 `iroh`（QUIC + TLS 1.3 + Ed25519 节点身份 + 自动 NAT 打洞 + 自建 `iroh-relay`）；视频按帧/短 GOP 开单向流（`open_uni`）并支持拥塞时 `RESET_STREAM` 丢旧帧；控制走高优先级可靠双向流
  - `crates/capture`：统一 `ScreenCapturer` Trait + 平台原生采集后端
    - Windows：`windows-capture`（WGC / DXGI）
    - macOS：`screencapturekit`
    - Linux：X11（`x11rb` XShm/XDamage）+ Wayland（`xdg-desktop-portal` + PipeWire，通过可探测/条件编译或动态加载避免破坏基础构建）
  - `crates/codec`：统一 `VideoEncoder` / `VideoDecoder` Trait；硬编解优先 + 软编兜底，强制 `max_b_frames = 0`、低延迟参数、Intra Refresh；支持像素格式能力协商（`HEVC/H.264 YUV444` -> `NV12` -> 软编兜底）
  - `crates/input`：`enigo` 跨平台输入注入 + 归一化坐标 `(0.0..1.0)` 映射 + 物理扫描码/字符分离 + `Cmd <-> Ctrl` 映射 + 断连/失焦自动释放修饰键防卡键
  - `crates/app`：`eframe`（`winit` + `wgpu` + `egui`）单一桌面端，内置「发起协助（主控）」与「接受协助（被控）」双模式；自定义 WGSL Fragment Shader（BT.709）在 GPU 端直接完成 NV12 / YUV444 → RGB 转换与高质量缩放；解码→渲染有界队列长度=1（覆盖写，绝不攒延迟）；`PresentMode::Mailbox` / `Immediate`
  - `deploy/iroh-relay`：本机中继启动脚本 / Docker Compose 配置与联调说明

## 3. 里程碑与验收标准

### M1：核心闭环 MVP
1. Cargo Workspace 工程脚手架与完整模块边界
2. 本机 `iroh-relay` 启动脚本与配置（支持无公网证书的本地/局域网联调模式 + 生产 TLS 模板）
3. `iroh` 点对点连接与本机中继连接闭环（生成/粘贴连接码 Ticket，支持直连与 Relay）
4. `capture` 统一 Trait + Linux / macOS / Windows 平台实现（含 Mock/Synthetic 测试帧源以便无头 CI 与自动化端到端测试）
5. `codec` 低延迟 H.264 编解码闭环（零 B 帧，默认配置开箱可编译运行，硬编后端以清晰 feature/适配层接入）
6. `app` 主控/被控一体化桌面端 + `wgpu` WGSL YUV→RGB GPU 渲染管线（同时支持 NV12 和 YUV444 纹理平面）
7. `input` 键鼠远程控制（归一化坐标、组合键、断连自动释放修饰键）
- **验收标准**：
  - `cargo test --workspace` 全量通过（覆盖协议、流调度与旧帧丢弃、编解码回环、归一化坐标与防卡键、传输层端到端 loopback）
  - `cargo build --workspace` 在当前 Linux 环境零报错编过，且条件编译结构兼容 macOS 与 Windows
  - 提供清晰可执行的「本机中继启动 + macOS / Ubuntu 26 双机联调手册」

### M2：清晰度与流畅度深度调优
- `HEVC / H.264 YUV 4:4:4` 能力协商与自动降级链
- 画面变化检测与 VFR 静止降帧（静止 0–2fps，动态瞬间 60fps）
- 拥塞自适应码率与 `RESET_STREAM` 旧帧主动丢弃调优
- 多显示器枚举与热切换
- 实时性能 HUD（P2P/Relay 路径、RTT、FPS、码率、解码/渲染耗时、色彩格式）

### M3：协助顺手体验与跨平台打包
- 双向纯文本剪贴板同步
- 被控端接入确认弹窗、一键断开、仅查看（禁控）模式
- macOS ↔ Linux/Win 快捷键映射开关
- 跨平台打包脚本与权限引导（macOS `.app` Bundle 自签模板、Ubuntu 26 `.deb`/AppImage、Windows `.exe`）
