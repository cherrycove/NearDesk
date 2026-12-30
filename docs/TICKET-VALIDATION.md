# NearDesk 连接码验证

2026-12-30 在 Linux x86_64、Rust 1.93.0、iroh 1.7.0 上对比基准提交 `fa6189830943a13d9b9ffbcc13f9fc78b3d2a48c` 和本次修改。保留 `ra3:` 前缀、ConnectionTicket 字段与编码、协议版本、ALPN 和接收逻辑。

## 默认公共中继模式

在同一主机分别编译两个版本的传输层。每次调用 `TransportEndpoint::bind(TransportConfig::default())`，用等长的测试令牌调用 `create_ticket` 和 `encode_string`，统计整个 ASCII 字符串（含前缀）及编码前的列表长度。只记录计数，不保存实际票据。两版都保留原有最多 1.2 秒的上线等待。

| 取样时机 | 旧版字符数 | 新版字符数 | 旧版 → 新版直连数 | 两版各自的中继数 |
| --- | ---: | ---: | ---: | ---: |
| 绑定返回立即取码，独立运行三次结果一致 | 232 | 83 | 15 → 1 | 0 |
| 额外等待 3 秒 | 280 | 131 | 15 → 1 | 1 |
| 额外等待共 15 秒 | 280 | 131 | 15 → 1 | 1 |

延时对照另开一对端点，在绑定返回时、3 秒和 15 秒连续取样。起始值与立即取码一致。中继出现后缩短 149 个字符，约 53%，落在 120–160 字符目标内。立即取码时端点尚未提供主中继，故低于目标。没有修改应用等待时间，也没有截断或填充连接码。实际长度随 URL、地址族、端口和发现时机变化。

实机有 12 个 Docker 网桥、一个 Docker 默认接口、一个 Meta 接口及无线默认出口，另有 8 个无 IPv4 的 veth 接口。新版唯一的直连候选与无线网卡 IPv4 精确匹配。只过滤写入票据的初始候选，iroh 仍会独立探测、交换地址和切换路径。接口枚举为空时保守舍弃无法分类的候选，禁用中继时可从通配绑定端口生成同机回环地址。接口命名不标准或枚举不完整时，仍可能误判。

## 连接实测

同机运行两个独立进程，用匿名管道传递连接码。分别验证旧端出票新版连接、新端出票旧版连接和两端均使用新版。客户端解码并建立 QUIC 会话，双方通过控制流收发带序号的 Ping，根据客户端的选中路径记录结果。未采集桌面、注入输入或访问剪贴板。

| 场景 | 验证范围 | 结果 |
| --- | --- | --- |
| DefaultPublic | 完整票据，立即取码及额外等待 3 秒 | 三种组合均为 Direct |
| Disabled | 完整票据 | 三种组合均为 Direct |
| Disabled 指定回环 | 测试程序只保留监听端口对应的 IPv4 回环地址 | 三种组合均为 Direct |
| Disabled 指定物理网卡 | 测试程序只保留与无线网卡匹配的一个地址 | 三种组合均为 Direct |
| RelayOnly | 本机 iroh-relay 1.7.0，仅监听回环，关闭 IP 传输 | 三种组合均为 Relay，103 字符、1 个中继、0 个直连 |

另外用 Custom 模式指向相同的本机中继，只测量票据。两版均有 1 个中继，直连候选从 15 个降为 1 个，长度从 263 降为 114。

独立互通测试中，新版另一次在 3 秒时得到 1 个中继和 2 个 IPv4 候选，共 142 字符。未记录第二个地址的来源。回环和物理地址的单候选实验只验证指定路径，前表长度统计采用未经改写的完整票据。

本机访问自身无线地址不经过第二台设备。未验证真实跨机局域网、跨 NAT 打洞、公共中继转发、外网 IPv6 或 macOS、Windows 原生运行。公共中继出现在票据里不能证明数据实际经其转发。

## 自动化验证

在工作树根目录执行。为节省磁盘空间，关闭开发构建调试信息和增量编译。

```bash
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 RUST_TEST_THREADS=1
cargo fmt --all --check
cargo build --locked --workspace
cargo build --locked --workspace --all-features
cargo test --locked --workspace
cargo test --locked --workspace --all-features
cargo check --locked --workspace --all-targets
cargo check --locked --workspace --all-targets --all-features
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
```

[传输层用例](../crates/transport/src/ticket.rs)覆盖 35 个混合候选与绑定地址、逆序输入、重复项、虚拟接口和默认出口、地址上限、接口枚举失败、两种回环端口、中继选择、编码长度与旧式长票据解码。

格式、两种配置的构建、全目标检查及 Clippy 均通过。默认功能测试通过 40 项，跳过 1 项。两种配置下传输层的 10 项测试均通过。

全功能测试在自动选择硬件的环境下曾多次出现 `session::tests::host_client_handshake_video_ping_and_disconnect` 超过 15 秒的情况。追加 `--no-fail-fast` 跑完所有包时，42 项通过、1 项超时、5 项跳过。只指定本机一个 VAAPI 设备和强制使用软件编解码的两次对照均为 43 项通过、5 项跳过。跳过项需要隔离的剪贴板、渲染或专用编解码环境。没有修改超时、测试断言或编解码逻辑。

```bash
NEARDESK_DRI=/dev/dri/renderD129 cargo test --locked --workspace --all-features
NEARDESK_HW=off cargo test --locked --workspace --all-features
```

基准提交在自动选择硬件时单跑该会话测试，12.02 秒通过。恢复新版后，不指定设备或编解码方式，按原命令重跑完整全功能套件，最终 43 项通过、5 项跳过。早前超时的具体原因未确定。
