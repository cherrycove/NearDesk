# M2 清晰度与流畅度验收

> 更名前的历史记录。原始命令、日志和路径按当时环境保留。当前操作请参阅 [NearDesk 使用指南](USER-GUIDE.md)和[打包说明](PACKAGING.md)。

本机验证日期为 2026-12-29 至 2026-12-30。基线为本地 main 的 `fe4f28b35b45e5eefe3d36060b977f7a29838987`。本分支为 `liurui/m2-quality-flow`。

## 2026-12-30 评审修复复验

本次基于 `9829502b444afe90c30e1f57013da4ddb65370be` 追加。旧 M2 的全帧内标记已从握手删除。为避免旧端按不同布局解码控制消息，ALPN 改为 `remote-assist/m2/2-stream`。两端必须一起更新，票据仍用 `ra2:`。

### B1 持久 FFmpeg

使用应用的 `hw::ffmpeg::Codec` 实现，逐帧调用 `VideoEncoder::encode` 和 `VideoDecoder::decode`，每帧等解码返回才提交下一帧。设备为 `/dev/dri/renderD129`，FFmpeg 6.1.1，VAAPI HEVC NV12，1280×720 合成 BGRA，4 Mbps，60 帧，GOP 120，禁用 B 帧。两个子进程分别负责持续编码和解码。计时包含 stdin/stdout、色转、上传与下载，不含网络和呈现。整段 FPS 还包含合成图生成，稳态 FPS 以第 2–60 帧实测串行编解码总耗时计算。单帧延迟直接计时，单位 ms。

| 启动条件 | 首帧编码 / 解码 | 含首帧 FPS | 稳态编码 p50 / p95 | 稳态解码 p50 / p95 | 串行 p50 / p95 | 稳态 FPS |
|---|---:|---:|---:|---:|---:|---:|
| 直接冷启 | 1091.80 / 158.57 | 27.46 | 10.48 / 12.14 | 4.98 / 5.38 | 15.54 / 17.73 | 63.76 |
| 能力探测后新建管道 | 157.07 / 160.65 | 47.18 | 10.80 / 12.11 | 5.18 / 6.10 | 16.00 / 17.43 | 62.21 |

两轮均解码 60/60，丢帧 0，ffprobe 逐帧验证 1 I、59 P。两次按需重启分别由 PLI 和调整至 2 Mbps 触发，均收到可解码关键帧。H.264 另测 VAAPI 编码配 OpenH264 解码和反向组合，两个方向均完成 4 帧，验证含 P 帧。终止测试编码子进程后，下一次编码调用返回错误。

**稳态达到目标，首次启动仍慢。** 直接冷启的整段速度低于 30 FPS，首帧超过 25 ms。单独对比可见开销集中在首次创建设备和进程，未进一步区分驱动唤醒与初始化。正常协商会先探测设备，第二轮单独耗时 1.22 秒，未计入 47.18 FPS。探测时去掉不适用的 NVIDIA 路径并读取 FFmpeg 错误，避免不支持的组合逐个等待超时，之前同机一次探测花了 17.43 秒。进程内按尺寸缓存 60 秒，最多 8 项。设备变化后缓存可能短时过期。调码、PLI 和切屏仍有重启开销。

编码器 tee 先输出 framecrc 包长度，再按长度读取对应 Annex-B 访问单元，解析 NAL 判断随机访问点。解码端在每个包后添加本地 AUD 和填充 NAL，跨过 FFmpeg 的 32 KiB 读取缓冲，最后一帧无需下一帧才能输出。填充不走网络。每次交换最多等待 4 秒。硬编报错会在同一会话改用 OpenH264，解码失败会请求对端切到软件路径。软件编码也失败则结束当前 peer，Host 继续接听。切屏前先试编码，失败时保持原屏。测试用不匹配的旧编码器尺寸触发失败，确认保留时间戳并重试同一帧，产出软件 IDR。会话测试覆盖无效屏号、横竖屏切换、主动降级和断开后恢复接听，未实测驱动在真实会话中掉线。NVENC、VideoToolbox 和其他 FFmpeg 版本仍需验证。

### B2 在途帧与 ACK

未知 RTT 使用 16 个槽、500 ms。取得采样后取当前 RTT 和指数平滑值中较大者，按 `ceil((RTT + 25 ms) / 帧周期) + 2` 设置 4–16 个槽，超时为 `max(150 ms, 3 × RTT)`。在 60 FPS 下分别模拟 50、100 ms RTT，均另加 25 ms ACK 延迟，各运行 1,200 帧，前 10 帧 RTT 未知。复用发送准入、接收序号检查、PLI 限频和 ABR 实现，结果分别为 7、10 个槽，零误淘汰、零 PLI、码率保持 4 Mbps。另测真实 QUIC 流超时重置、IDR 保护、乱序时新 IDR 越过旧 P 帧、持续拥塞降码和恢复。未做真实公网时延注入，超过窗口上限的高 RTT 链路仍可能丢帧。

ABR 重建移入阻塞任务。静止期停止重复发送 VideoStats，HUD 分项折行，视频负载与包含路径探测的 QUIC 字节分开统计。

### B3 Portal 撤销与输入

使用模拟 D-Bus 注册对象获取实际 Closed 处理函数，将非空 details 字典传给它，真实 GLib 主循环在 500 ms 看门狗触发前退出。滚轮改为离散轴，令牌包含进程号和单调时间。未在 Ubuntu 26 桌面验证真实撤销、滚轮或授权。

### 本次复现命令

沿用下方工具环境。NASM 仅位于工作树 target 目录，不改系统配置。默认构建不增加外部 C 开发头依赖。

```bash
export PATH="$PWD/target/tools/usr/bin:$PATH"
export CARGO_NET_OFFLINE=true CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
export RA_DRI=/dev/dri/renderD129
cargo fmt --all --check
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo check --workspace --all-features
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features -- --test-threads=1 --nocapture
cargo test --release -p remote-assist-codec --features hwcodec sustained_vaapi -- --ignored --nocapture
RA_PREPROBE=1 cargo test --release -p remote-assist-codec --features hwcodec sustained_vaapi -- --ignored --nocapture
cargo test --release -p remote-assist-codec --features hwcodec interoperate_with_openh264 -- --ignored --nocapture
cargo test --workspace --all-features hardware_round_trip -- --ignored --nocapture
RA_HW=reference cargo test --workspace --all-features negotiated_444_to_shader -- --ignored --nocapture
/usr/bin/python3 crates/capture/tests/portal_closed.py
```

### 本次检查与 720p 软件回归

格式检查、默认构建、全特性 check、两种配置的全目标严格 Clippy 均通过。默认测试通过 28 项，全特性通过 29 项，另有 4 项依赖环境的忽略测试逐项通过。参考软件编码的 HEVC 和 H.264 444 经 Intel UHD Graphics 620 的 shader mode 1 均读回 [255, 1, 0, 255]。Portal 帧与按键测试和 Python Closed 测试通过。全特性直连静止 3 秒新增 0 帧，QUIC 发送 96,968 bit/s，接近 100 Kbps 上限。

按下文回环命令，release OpenH264 SIMD 直连和本机中继交替各测三轮，每轮 60/60，零过期。表中为各指标三轮中位数，时间单位 ms。无节流吞吐受本机负载影响，中继三轮为 109.99–181.34 FPS。

| 路径 | FPS | 纯编码 p50 | 采集加编码 p50 / p95 | E2E p50 / p95 |
|---|---:|---:|---:|---:|
| 直连 | 139.27 | 2.92 | 6.10 / 9.18 | 8.61 / 11.38 |
| 中继 | 180.98 | 2.51 | 5.07 / 7.07 | 7.37 / 10.42 |

## 首次提交的 720p 无头回环（历史数据）

下表各时间单位均为 ms。基准循环没有桌面 60 FPS 节流，测的是处理吞吐。每一轮均使用合成桌面、OpenH264 软编解、QUIC 和容量为 1 的显示队列。

| 版本和路径 | FPS | 纯编码 p50 | 采集加编码 p50 | 采集加编码 p95 | E2E p50 | E2E p95 |
|---|---:|---:|---:|---:|---:|---:|
| M1 直连 | 16.90 | 42.09 | 54.17 | 97.28 | 58.47 | 103.06 |
| M1 中继 | 16.23 | 43.97 | 59.16 | 87.20 | 64.86 | 106.42 |
| M2 无汇编直连 | 57.28 | 11.28 | 16.46 | 26.79 | 20.45 | 32.62 |
| M2 无汇编中继 | 64.67 | 10.23 | 14.86 | 20.62 | 18.29 | 27.08 |
| M2 SIMD 直连 | 98.37 | 4.16 | 9.24 | 20.87 | 12.40 | 24.32 |
| M2 SIMD 中继 | 107.97 | 3.66 | 8.50 | 10.97 | 12.00 | 14.75 |

这 18 组均解码 60/60，发送端 stale 为 0。无汇编同环境下，M2 首轮吞吐分别为 M1 的 3.39 倍和 3.98 倍，直连中位数低于 60 FPS。这轮在接收端增加乱序缓冲之前测得。最终 SIMD 版本在两条路径都超过 60 FPS，纯编码低于 5 ms。SIMD 版本同时改变构建条件，整体提升包含汇编优化，不能全部归因于 Rust 代码。每轮耗时受机器负载影响，中继数值不代表比直连更快。

## 首次提交的自动化验收（历史数据）

下列命令均以 0 退出。默认构建测试通过 25/25 项，包括真实 QUIC 会话的横竖屏切换、静止唤醒、拥塞重置和 IDR 保护、码率收缩及恢复、色度中性与握手降级。最初快速回环偶发 OpenH264 Native 2，修复前单独执行三次失败两次。接收端增加最多 4 帧、16 ms 的乱序等待，按序时立即交付。修复后该测试额外连续通过 12 次。

静止测试用 1280×720 合成静止源，直连后等待首帧和 2 秒稳定期，再取间隔 3 秒的主机 QUIC 发送累计量快照。一次复验得到 71,533 bit/s，包含协议与控制流，视频队列新增 0 帧。模拟鼠标输入后收到新帧。采样来自半秒刷新一次的连接统计，不含链路层开销。额外四个并行会话各自为 69,069、76,965、84,778、90,552 bit/s，全特性单独复验为 93,042 bit/s，接近 100 Kbps，均为 0 帧。另有按模拟时钟执行 10 秒静止视频负载的单测。未在实际物理桌面或公网中继测静止带宽。

```bash
cargo fmt --all --check
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo check --workspace --all-features
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

### 可选后端专测

全特性串行测试通过 26 项，2 项需要额外设备或环境的测试由下列命令单独运行，均通过。选择 renderD129 时会话测试完成了握手、解码、切屏和断开。

```bash
RA_DRI=/dev/dri/renderD129 cargo test --workspace --all-features -- --test-threads=1 --nocapture
RA_HW=reference cargo test --workspace --all-features negotiated_444_to_shader -- --ignored --nocapture
cargo test --workspace --all-features hardware_round_trip -- --ignored --nocapture
cargo test --workspace --all-features portal_frame_and_keys -- --nocapture
```

- 4:4:4 用 FFmpeg 参考软件编解码器生成并解码真实 HEVC、H.264 码流，ffprobe 验证为 yuv444p。按协商结果上传完整 Y、U、V 平面，在 Intel UHD Graphics 620 (WHL GT2) 上执行应用的 WGSL mode 1 离屏绘制。输入纯红，两个结果都读回 RGBA `[255, 1, 0, 255]`。这项测试覆盖了握手函数、编解码、纹理和着色器。本机没有通过 4:4:4 硬件探测的设备。
- VAAPI 实际通过 `/dev/dri/renderD129` 的 HEVC NV12 和 H.264 NV12 1280×720 试编、ffprobe 和硬件解码回读，各输出 1,382,400 字节。renderD128 未通过当前编码设置。首次提交未测硬件持续吞吐，追加复验见上文。
- Portal 辅助程序在本机 GStreamer `videotestsrc` 输出 320×180 BGRA 共 230,412 字节（含 12 字节头）。Rust 解析和按键映射测试通过。未在 Ubuntu 26 真实用户会话中测试授权、撤销、实际屏幕和键鼠。
- Windows WGC、macOS ScreenCaptureKit、VideoToolbox、NVENC 仅做代码检查，未在目标系统编译或实机验证。未测实际双机、跨 NAT、不同 DPI 物理屏、显示器热插拔或长时间弱网。

## 复现条件

- Ubuntu 24.04.2 LTS，x86_64，8 个逻辑 CPU。工具为 `/home/liurui/.cargo/bin/{cargo,rustc}` 1.93.0，`/usr/bin/{gcc,g++}` 13.3.0，`/tmp/m1relay/bin/iroh-relay` 1.7.0，`/usr/bin/{ffmpeg,ffprobe}` 6.1.1，`/usr/bin/python3` 3.12.3，`/usr/bin/gst-launch-1.0` 1.24.2。
- 依赖来自本机 Cargo 缓存。验证时仅对当前 shell 设置 `CARGO_NET_OFFLINE=true CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0`，以控制磁盘占用。Release 沿用项目默认优化参数。默认构建沿用 M1 的 Rust、C/C++ 及桌面依赖，不引入 FFmpeg、VAAPI、PipeWire 开发头。
- M1 与 M2 首轮均未安装 nasm。额外的 SIMD 轮次从 Ubuntu 软件包解包 NASM 2.16.01，使用 apt 元数据的 SHA256 校验，仅在本工作树将 `$PWD/target/tools/usr/bin` 加到 PATH。重新构建 openh264-sys2 后，使用 nm 确认生成 `WelsBlockZero16x16_sse2` 等汇编符号。x86 上可先安装 `nasm`，检查 `nasm -v`，再用全新 `CARGO_TARGET_DIR` 运行 `cargo build --release -vv`，检查 openh264-sys2 生成的汇编目标文件及 `X86_ASM` 定义。缺少汇编器时构建脚本会跳过该优化。上表分别列出两种构建。

### 基准步骤

在独立工作树以 fe4f28b 为起点。M1 只在 OpenH264 的 `encode_at` 调用前后读 Instant，在基准中收集成功出帧的耗时并报告 p50。M2 使用同一计时点。采集加编码还包括任务调度、合成图、色转与码流复制。E2E 从采集开始到解码结束，不包含 GPU 呈现或输入。每组 60 帧，按直连、中继交替执行三轮，使用同机回环与 4000 kbps 配置。上表取各指标的三次中位数，不能据此推断真实广域网、物理屏幕或硬编性能。

```bash
cargo build --release
sed 's/0.0.0.0:3340/127.0.0.1:3340/' deploy/iroh-relay/relay.dev.toml >target/relay.toml
# 独立终端运行，结束后 Ctrl+C
iroh-relay --dev --config-path "$PWD/target/relay.toml"
# 在工作树根目录的另一终端运行
for i in 1 2 3; do
  target/release/remote-assist --headless-loopback-bench --width 1280 --height 720 --frames 60
  target/release/remote-assist --headless-loopback-bench --width 1280 --height 720 --frames 60 --relay-url http://127.0.0.1:3340
done
```

## 双机联调

两端均升级至协议 2，ALPN 为 `remote-assist/m2/2-stream`，使用新生成的 `ra2:` 票据，最长 16 KiB。旧版本只支持协议 1。被控端共享后，在可信通道传递票据，主控端通过 GUI 粘贴。连接后选择显示器，检查切屏首帧、分辨率、相对光标与负偏移，失焦后确认修饰键已释放。仅使用双方同意的测试桌面。

### 画质与流畅度

默认 OpenH264 流畅模式为 CameraVideoRealTime、4 线程。用 `NEARDESK_OPENH264=screen NEARDESK_THREADS=1` 选择屏幕模式和线程数，范围 1–16。桌面帧率上限由 `--fps` 设置，默认 60。可用 `--mode host --synthetic --static-pattern --no-relay` 验证静止和输入唤醒，合成源不注入真实输入。HUD 的编码耗时含色转，渲染 FPS 统计每秒提交的新帧，upload+submit 是 CPU 上传与绘制排队时间，未测 GPU 完成或扫描输出。

两端执行 `cargo build --release -p neardesk-app --features hwcodec`，准备 PATH 中的 ffmpeg 和 ffprobe，用 `RUST_LOG=neardesk_codec=info` 查看通过试编、码流色度检查和试解的组合。依次匹配 HEVC 444、H.264 444、HEVC NV12、H.264 NV12、OpenH264。硬件路径使用持久 FFmpeg 进程。探测失败或会话编解码报错自动回退，可用 `NEARDESK_HW=off` 强制内建软编解。`NEARDESK_HW=reference` 专供验证，使用 libx264/libx265，不代表硬件支持。

- macOS 14+ 在系统设置授权屏幕录制和辅助功能，检查 `ffmpeg -encoders` 中的 h264_videotoolbox、hevc_videotoolbox 和 `ffmpeg -hwaccels`。核对 Retina 点坐标和输出像素比例。实际色度由探测结果决定。
- Ubuntu 26 安装 FFmpeg、vainfo 和设备对应的 VA 驱动或 NVIDIA 驱动。检查 `vainfo`、`ffmpeg -hwaccels`、`ffmpeg -encoders`。VAAPI 默认依次探测 /dev/dri/renderD128 到 renderD131，可用 `NEARDESK_DRI=/dev/dri/renderD129` 选择节点，当前用户需有访问权限。NVENC 要求对应驱动和 CUDA 解码可用。
- Windows 使用含 NVENC/CUDA 的 FFmpeg。检查 WGC 第二屏负坐标、切换后的输入落点和 Win 键。X11 与 Windows 仅在控制窗口聚焦时读取 Super/Win 状态。系统保留快捷键可能被拦截，原生 Wayland 的 egui 输入不提供独立 Super 状态。

### Ubuntu 26 Wayland

安装与桌面匹配的 xdg-desktop-portal 后端（GNOME 或 KDE）、PipeWire、python3-dbus、python3-gi、gir1.2-gstreamer-1.0、gstreamer1.0-pipewire、gstreamer1.0-plugins-base。检查 `gst-inspect-1.0 pipewiresrc` 及 `systemctl --user status xdg-desktop-portal pipewire`。执行 `cargo run --release -p neardesk-app --features wayland-pipewire -- --mode host`，连接后在桌面授权窗选择一个显示器并允许键鼠。取消、拒绝和撤销后应终止采集。仅在授权会话内使用 PipeWire 文件描述符和 RemoteDesktop Notify 方法。合成器仅支持 EIS 时，需额外接入 libei。当前 Portal 只共享授权的单个显示器，切换需重新选择，IME 文本未注入。

X11 保留 RandR + GetImage。XShm 能降低本机大帧传输的复制开销，但需要共享内存生命周期管理及远程 X 回退。XDamage 可以减少静止时读取，仍需处理光标和合成器漏报，建议保留低频全屏校验。本次采用完整内容哈希，静止时仍采集，未测 XShm/XDamage 收益。
