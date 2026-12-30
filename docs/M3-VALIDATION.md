# M3 验证记录

> 更名前的历史记录。原始命令、日志和路径按当时环境保留。当前操作请参阅 [NearDesk 使用指南](USER-GUIDE.md)和[打包说明](PACKAGING.md)。

## 基准与环境

本地仓库无远端和上游。确认 main、M2 工作树干净，main 从 fe4f28b 快进两次提交到 56b96c9fafadf8fc0546d78598b7df6607cd0549。在独立分支 liurui/m3-assist-packaging 开发，未将 M3 合入 main。

- 工作树 `/home/liurui/orca/workspaces/remote-assist/m3-assist-packaging`。Ubuntu 24.04.2 LTS amd64。项目要求 Rust 1.92 以上，edition 2024。
- `/home/liurui/.rustup/toolchains/1.93.0-x86_64-unknown-linux-gnu/bin` 提供 rustc、cargo 1.93.0、clippy 0.1.93、rustfmt 1.8.0。通过 `/home/liurui/.cargo/bin` 中的 rustup 入口调用。
- `/usr/bin` 下使用 python3 3.12.3、dpkg-deb 1.22.6、desktop-file-validate 0.27、wl-clipboard 2.2.1、ffmpeg / ffprobe 6.1.1、xvfb-run。硬编测试使用 `/dev/dri/renderD129`。
- 初始磁盘仅余约 2.6 GiB，使用工作树 target/debug 指向独立的 /dev/shm 编译缓存，deb 保存在持久磁盘 target/dist。本机重启后若 target/debug 链接失效，可设置新的 CARGO_TARGET_DIR。常规环境可直接使用默认 target。Cargo 尝试自动清理其他只读缓存时曾提示权限不足，最终仅在当前命令禁用自动清理。

## 复现

在工作树根目录运行以下命令。首次编译需准备 README 中的构建依赖。

```bash
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=5
export CARGO_CACHE_AUTO_CLEAN_FREQUENCY=never
cargo fmt --all --check
cargo build --workspace
cargo test --workspace
cargo test --workspace --all-features
cargo check --workspace --all-features
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --workspace --all-targets --all-features -- -D warnings
/usr/bin/python3 -B crates/capture/tests/portal_closed.py
env -u WAYLAND_DISPLAY RA_ISOLATED_X11=1 xvfb-run -a cargo test -p remote-assist-app isolated_x11_text -- --ignored
RA_DRI=/dev/dri/renderD129 cargo test -p remote-assist-codec --all-features -- --ignored --test-threads=1
RA_HW=reference cargo test -p remote-assist-app --all-features negotiated_444_to_shader -- --ignored
```

默认测试 33 项通过、1 项按环境跳过。全特性 36 项通过、5 项按环境跳过。额外命令单独验证隔离 Xvfb UTF-8 读写、VAAPI 探测、持续 HEVC 编解码、H.264 与 OpenH264 互操作、参考编码器 4:4:4 着色器路径共 5 项。Portal 的两个 Python 测试模拟 Closed 和每次释放均抛 DBusException 的会话。没有访问用户剪贴板。

- 真实本机 QUIC 会话配合两份内存剪贴板，核对认证 NodeId、确认前零帧、仅查看、授权、双向文本和暂停。单元测试覆盖拒绝、超时、失效请求、旧授权输入、降权释放、映射切换、失焦、会前基线、去重和 1 MiB UTF-8 边界。命令行自动接受仅限进程内合成基准。
- 空闲测试先向仅查看会话直接发送鼠标消息，验证没有唤醒，再授权并检查正常唤醒。初测发现仅查看拦截了旧用例的唤醒操作，另一次发现调码强制请求关键帧造成静止期多发一帧。已分开验证两种权限，并利用编码器调码后自然产生的首帧 IDR，保持 3 秒采样、低于 100 kbit/s 的阈值。
- 早期 QUIC 总量存在波动。原首帧后 2–5 秒窗口在零新增帧时曾测得 135,914、129,613 bit/s，另一次为 42,288 bit/s。本机有 25 个网络接口，QUIC 统计包含路径探测与控制包，不能从该数值单独判断视频负载。分秒观察到第 4–6 秒累计发送从 104,154 增至 150,141 字节，随后 3 秒为 26,480 bit/s。最终测试单独报告 2–5 秒窗口，在 6–9 秒检查稳态带宽，零帧断言覆盖 2–9 秒，外层超时从 15 秒延至 30 秒。早期流量仍可能超过阈值。
- 回归模拟子进程先写 1 MiB 再读取 stdin，以及完全不读写时的 4 秒总超时。检查失败清空管道并终止子进程。视频接收端以 15 个未完成帧头占用读槽，第 16 个流仍可在 1 秒内完成。

## 打包与静态验证

```bash
cargo build --locked -p remote-assist-app --all-features
RA_BIN=target/debug/remote-assist ./packaging/linux/package-deb.sh
deb=target/dist/remote-assist_0.1.0_amd64.deb
dpkg-deb --info "$deb"
dpkg-deb --contents "$deb"
dpkg-deb --extract "$deb" target/deb-inspect
desktop-file-validate target/deb-inspect/usr/share/applications/remote-assist.desktop
target/deb-inspect/usr/bin/remote-assist --help
target/deb-inspect/usr/bin/remote-assist --headless-loopback-bench --auto-accept --frames 8 --width 320 --height 180
sha256sum "$deb"
bash -n packaging/macos/package-app.sh
python3 -m pip install --target target/psparser tree-sitter==0.27.0 tree-sitter-powershell==0.26.4
PYTHONPATH=target/psparser /usr/bin/python3 -B packaging/verify.py
```

本次 deb 大小 19,651,618 字节，SHA-256 为 `8a1ee33e7bab15d8ce290dfe10476ec52fb04cc76d3b267e338976d9556ce54d`。包内程序回环解码 8/8 帧，单独使用 `--mode host --auto-accept` 会被 CLI 拒绝。

最终源码重新构建后去除符号，与包内程序逐字节一致。格式、默认构建、全特性 check、两组严格 Clippy 和跨平台静态验证均通过。

本次 deb 使用去除符号的真实 Linux dev 二进制，启用应用的 hwcodec、wayland-pipewire 特性。未设置 RA_BIN 时打包脚本默认构建 release。验证核对包元数据、root 属主、可执行文件、桌面入口、图标、指南和解包运行。未安装系统包，未在 Ubuntu 26 做原生安装、Portal 真实授权或 Wayland 剪贴板互通测试。

macOS 脚本通过 bash 语法检查，使用临时占位文件验证目录结构、可执行位、图标及 plistlib 解析。Windows 脚本通过临时 tree-sitter PowerShell 语法解析和内容核对。本机没有 plutil、codesign 和 pwsh，未执行 macOS 原生构建、签名、TCC 授权或 Windows 原生构建、ZIP 解压启动及小管道实机测试。验证不涉及公网中继部署或三台实体机联调。手工复核步骤见 [USER-GUIDE.md](USER-GUIDE.md)。
