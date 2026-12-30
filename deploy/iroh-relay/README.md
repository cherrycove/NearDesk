# 本机与自建 iroh-relay 1.7.0

NearDesk 使用镜像 `neardesk-iroh-relay:1.7.0`，容器名为 `neardesk-iroh-relay-dev` 或 `neardesk-iroh-relay-prod`。升级时先确认旧服务已释放端口，在原部署目录保留 `data/`、`certs/` 与自定义 TOML 配置。

## HTTP 联调

在仓库根目录运行。以下命令二选一。脚本优先使用 PATH 中的 iroh-relay，未安装时调用 Docker Compose。Compose 从 Dockerfile 构建固定版本，首次构建需访问 Docker Hub 和 crates.io。

```bash
# 前台运行，Ctrl+C 停止
cargo install --locked --version '=1.7.0' --features server iroh-relay
./deploy/iroh-relay/start-local-relay.sh dev

# 或后台运行
docker compose -f deploy/iroh-relay/docker-compose.yml --profile dev up -d
```

另开终端验证健康状态及实际转发。基准模式指定 URL 时会关闭直接 IP 传输，结果应显示 Relay。普通桌面会话仍可升级为 P2P。

```bash
curl -f http://127.0.0.1:3340/healthz
cargo run -p neardesk-app -- --headless-loopback-bench --relay-url http://127.0.0.1:3340 --frames 20 --width 640 --height 360
docker compose -f deploy/iroh-relay/docker-compose.yml --profile dev down
```

dev 监听所有接口的 TCP 3340，默认允许任意节点使用。仅在可信局域网内运行，限制防火墙来源。两台设备都传入 `--relay-url http://192.168.1.50:3340`，将地址换成中继机的局域网 IP。HTTP 不验证中继身份，端到端会话仍由 iroh QUIC 加密。请通过可信渠道传递 Ticket。

## HTTPS 与地址发现

将域名解析到服务器，开放 TCP 80、443 和 UDP 7842。将证书链和私钥放到本目录下的 `certs/fullchain.pem` 与 `certs/privkey.pem`，确保容器可读。也可按 relay.prod.toml 注释切换到 LetsEncrypt，证书缓存挂载在 data 目录。公网部署前请根据使用范围设置防火墙或中继访问策略，默认配置没有访问限制。

```bash
cd deploy/iroh-relay
./start-local-relay.sh prod
curl -f https://relay.example.com/healthz
docker compose --profile prod down
```

将示例域名换成自己的域名，并在两端使用 `--relay-url https://relay.example.com`。prod 由 Compose 启动，配置中的路径均为容器内路径。
