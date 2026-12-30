# M1 本机验收记录

> 更名前的历史记录。原始命令、日志和路径按当时环境保留。当前操作请参阅 [NearDesk 使用指南](USER-GUIDE.md)和[打包说明](PACKAGING.md)。

2026-12-29，代码提交 `d9b1702`。环境为 Ubuntu 24.04.2 LTS x86_64、Rust/Cargo 1.93.0、GCC/G++ 13.3、Docker Compose v2.38.2。没有安装 FFmpeg 和 PipeWire 开发头、clang、cmake、nasm 或 yasm。

## 构建与检查

下列命令均以 0 退出。17 个测试全部通过，另有 5 个空文档测试套件。Clippy 未发现代码警告。Cargo 自动清理其他 root 所有的全局缓存时报告权限警告，未影响构建。初次拉取依赖遇到网络超时，使用镜像并按 Cargo.lock 校验，重新解压了不可读的 fnv 和 pin-utils 缓存。

```bash
cargo fmt --all --check
cargo build --workspace
cargo test --workspace
cargo clippy --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo check --workspace --all-features
```

## 无头回环

使用默认 dev 构建，采集、色彩转换、OpenH264 的 opt-level 为 2。每次独立启动，耗时从采集前计到解码完成，覆盖合成图、软编码、QUIC、接收和软解码，不含屏幕显示、输入延迟。下列为同一轮先后执行的两次结果，机器负载会影响数值。

```bash
target/debug/remote-assist --headless-loopback-bench --width 1280 --height 720 --frames 60
# 另开终端运行 ./deploy/iroh-relay/start-local-relay.sh dev
target/debug/remote-assist --headless-loopback-bench --width 1280 --height 720 --frames 60 --relay-url http://127.0.0.1:3340
```

```text
P2P Direct RTT 0.88 ms | decoded 60/60 | 48387 bytes | stale 0 | 18.76 FPS
capture+encode p50/p95 48.55/74.82 ms | decode p50 2.73 ms | E2E p50/p95/max 52.86/80.03/102.50 ms
{"status":"ok","version":"1.7.0","git_hash":"unknown"}
Relay RTT 6.00 ms | decoded 60/60 | 48387 bytes | stale 0 | 17.47 FPS
capture+encode p50/p95 54.38/71.36 ms | decode p50 3.27 ms | E2E p50/p95/max 59.95/76.44/126.07 ms
```

## 中继与窗口验证

- 按锁定依赖从源码构建 iroh-relay 1.7.0，启用 server，在 PATH 加入临时安装目录后用脚本启动 dev。HTTP /healthz 返回 200。基准指定 URL 时禁用 IP 直连，确认实际经 Relay 传输。进程已停止。
- 在 prod 模板副本中替换为本机高端口与临时自签证书路径，使用 curl --cacert 校验 localhost 的 HTTPS /healthz，返回版本 1.7.0。未验证公网证书签发和跨 NAT 打洞。
- 在 deploy/iroh-relay 内执行 `bash -n start-local-relay.sh`、`docker compose --profile dev config -q`、`docker compose --profile prod config -q` 均通过。访问 Docker Hub 时连接返回 EOF，未实测镜像构建和容器启动。
- Xvfb 中启动两个桌面窗口，点击 Copy Ticket，将剪贴板 Ticket 传入主控 CLI。确认合成图和原生 X11 GetImage 的 1024×768 桌面经 H.264 和 NV12 着色器显示，HUD 显示 P2P 和 RTT。渲染器为 Vulkan llvmpipe。未用物理 GPU 验证 YUV444，未实测跨设备键鼠。
- Linux all-features 通过仅代表该目标可编译。原生 Wayland Portal + PipeWire 和硬编为预留接口。macOS ScreenCaptureKit、Windows WGC 已按锁定 crate 源码检查接口，未在目标系统构建。Ubuntu 26、真机权限、HiDPI、跨机输入和网络质量仍需联调。

## cargo test --workspace 测试输出

```text
     Running unittests src/main.rs (target/debug/deps/remote_assist-5b6c518662688766)

running 3 tests
test latest_frame::tests::latest_frame_slot_overwrites_stale_frames ... ok
test bench::synthetic_quic_decode_latency ... ok
test session::tests::host_client_handshake_video_ping_and_disconnect ... ok

test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.29s

     Running unittests src/lib.rs (target/debug/deps/remote_assist_capture-b0557d779ffa7364)

running 2 tests
test synthetic::tests::synthetic_capturer_static_mode_marks_unchanged ... ok
test synthetic::tests::synthetic_capturer_produces_valid_bgra_frames ... ok

test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

     Running unittests src/lib.rs (target/debug/deps/remote_assist_codec-1523ec823e531aa3)

running 2 tests
test color::tests::bt709_bgra_to_i420_to_nv12_to_rgba_roundtrip_accuracy ... ok
test openh264_backend::tests::openh264_encode_decode_loopback_and_keyframe_control ... ok

test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.08s

     Running unittests src/lib.rs (target/debug/deps/remote_assist_input-d5c6883941c0665b)

running 3 tests
test tests::cmd_ctrl_swap_and_mouse_events ... ok
test tests::modifier_tracker_prevents_stuck_keys_on_release_all ... ok
test tests::normalized_coordinate_mapping_clamps_and_handles_multimonitor ... ok

test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

     Running unittests src/lib.rs (target/debug/deps/remote_assist_protocol-c3cf1c110a8d59d4)

running 4 tests
test framing::tests::handshake_negotiation_prefers_yuv444_and_falls_back_to_nv12 ... ok
test framing::tests::control_message_roundtrip ... ok
test framing::tests::ticket_roundtrip_and_rejection ... ok
test framing::tests::video_frame_framing_roundtrip ... ok

test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

     Running unittests src/lib.rs (target/debug/deps/remote_assist_transport-bc3a2ee8f427c1b0)

running 3 tests
test tests::video_sender_resets_stale_streams_when_inflight_limit_exceeded ... ok
test tests::iroh_quic_loopback_control_and_large_video_uni_streams ... ok
test tests::stalled_stream_receives_reset_code ... ok

test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.76s

   Doc-tests remote_assist_capture

running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Doc-tests remote_assist_codec

running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Doc-tests remote_assist_input

running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Doc-tests remote_assist_protocol

running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Doc-tests remote_assist_transport

running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

```
