# monitorKids 部署流程（公开版）

按顺序执行即可从零部署。所有个人信息只填在 `config.sh` / `config.env`（均被 gitignore）。

## 0. 准备
- 一台公网 Linux 服务器（2C2G 足够；Debian/Ubuntu/Alibaba Cloud Linux 均可）
- 安全组放行：SSH(22) + 业务端口（默认 8443）
- 本机：adb、JDK 17+（Android Studio 自带即可）、Gradle 8.10+
- 被监控 Android 设备开启 USB 调试

## 1. 本地配置
```bash
cp config.example.sh config.sh
vim config.sh   # 填 SSH 密钥路径、服务器地址、公网主机/端口、初始管理员密码
```

## 2. 服务器初始化（仅首次）
```bash
ssh -i <密钥> root@<服务器>
# Rust（国内可用 rsproxy 镜像）
export RUSTUP_DIST_SERVER=https://rsproxy.cn RUSTUP_UPDATE_ROOT=https://rsproxy.cn/rustup
curl -sSf https://rsproxy.cn/rustup-init.sh | sh -s -- -y --profile minimal
# Caddy 二进制放到 /usr/local/bin/caddy（官网下载对应架构）
mkdir -p /opt/monitorkids/{bin,data,src}
# 服务器侧配置（systemd EnvironmentFile 格式）：
cat > /opt/monitorkids/config.env <<EOF
MK_PUBLIC_HOST=<你的IP或域名>
MK_PUBLIC_PORT=8443
MK_PUBLIC_BASE_URL=https://<你的IP或域名>:8443
MK_ADMIN_USER=admin
MK_ADMIN_PASSWORD=<config.sh 里同一个密码>
EOF
```
安装 systemd 单元与 Caddyfile（仓库 deploy/ 目录）：
```bash
# 本机执行：
scp -i <密钥> deploy/monitorkids.service deploy/caddy.service root@<服务器>:/etc/systemd/system/
scp -i <密钥> deploy/Caddyfile root@<服务器>:/opt/monitorkids/Caddyfile
ssh -i <密钥> root@<服务器> 'systemctl daemon-reload && systemctl enable --now caddy monitorkids'
```
> 首次启动 monitorkids 会因二进制未部署而失败，属正常；下一步部署后即恢复。

## 3. 部署服务端
```bash
scripts/deploy.sh
```
浏览器打开 `https://<MK_PUBLIC_HOST>:<MK_PUBLIC_PORT>`（自签证书警告点继续），用 config 里的管理员密码登录，**立即在「改密」页修改**。

## 4. Agent 构建与证书
```bash
scripts/fetch-ca.sh                 # 拉取你服务器的 Caddy 根证书（TLS 固定信任）
cd agent && gradle :app:assembleDebug
```

## 5. 设备接入
按 [device-provisioning.md](device-provisioning.md) 执行：安装 APK → 控制台创建设备拿 ID/Token → adb 一键绑定 → 权限与厂商白名单 → 验收清单。

## 6. 控制通道（可选）
按 [rustdesk-c1.md](rustdesk-c1.md) 自建 hbbs/hbbr 并配置平板与家长端。

## 7. 备份与运维
```bash
scp -i <密钥> scripts/backup.sh root@<服务器>:/opt/monitorkids/backup.sh
ssh -i <密钥> root@<服务器> 'chmod +x /opt/monitorkids/backup.sh && (crontab -l 2>/dev/null; echo "10 3 * * * /opt/monitorkids/backup.sh >> /opt/monitorkids/data/backup.log 2>&1") | crontab -'
```
- 升级可信证书：Caddyfile 改域名站点块 + 临时放行 80 端口走 Let's Encrypt，然后重跑 `scripts/fetch-ca.sh`（改用系统信任时可跳过）并重装 Agent
- 回滚：`/opt/monitorkids/bin/monitorkids-server.prev` 覆盖回去重启

## 常见问题
| 现象 | 原因与对策 |
|------|-----------|
| 设备一直离线 | 厂商自启动白名单未开（见 provisioning 手册）；或安全组/证书问题 |
| 截图失败 accessibility_not_enabled | 重装 App 后无障碍被重置，重执行 provisioning 第三节命令 |
| 拍照失败 camera_fgs_not_allowed | 机型 while-in-use 限制，记录并改用亮屏场景 |
| curl/浏览器 TLS 报错 | 自签证书需手动信任；Agent 用 fetch-ca.sh 内置信任 |