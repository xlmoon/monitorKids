# monitorKids

家长监控孩子偷玩 Android 平板的远程监控系统：**采集 → 判断 → 告警 → 干预 → 回溯** 闭环。

自建轻量监控通道（Kotlin Agent + Rust 服务端 + Web 控制台）+ 复用 RustDesk 作控制通道（实时视频/远程触控），双通道架构。

## 功能一览

| 能力 | 说明 |
|------|------|
| 多设备管理 | 同一 APK，一机一 token 绑定；总览卡片实时状态 |
| 设备遥测 | 心跳判活（90s 超时离线）、电量、充电、屏幕亮灭、解锁事件、网络类型 |
| 使用行为监控 | 前台应用切换事件流（5s 内上 Web）、按应用/按天前台时长与启动次数 |
| 规则引擎 + 告警 | 时段规则 / 应用黑名单 / 连续使用上限 / 离线告警；10 分钟去抖；告警中心 + 未读徽标 |
| 远程截图 | 无障碍 `takeScreenshot`，指令后 ~2s 出图，媒体库留档 |
| 远程拍照 | Camera2 前置/后置；实测 Android 16 亮屏/灭屏后台均可拍 |
| 实时屏幕 | 浏览器 1fps 截图流直播，零安装；5 分钟自动停、灭屏暂停 |
| 保活 | specialUse 前台服务 + START_STICKY + JobScheduler 看门狗 + 开机自启 + 厂商白名单引导 |
| 安全 | 全链路 TLS（证书固定信任）、设备 token 哈希、会话持久化、登录限流、指令防重放、媒体鉴权 |
| 运维 | systemd 常驻、单二进制 mv 原子部署可回滚、SQLite 每日备份保留 7 份、媒体 30 天清理 |
| 历史数据管理 | 按设备 + 时间范围 + 数据类型删除（事件/统计/媒体/告警/指令），媒体连磁盘文件清除，二次确认 |
| 控制通道（C1） | RustDesk 官方客户端 + 自建 hbbs/hbbr：流畅实时画面 + 远程触控（手册见 docs/） |

## 架构

```
┌────────────── 设备端（每台 Android）──────────────┐
│ ① MonitorKids Agent（Kotlin，常驻前台服务）       │
│    遥测/应用监控/截图/拍照/1fps流/离线缓存/保活    │
│ ② RustDesk 官方客户端（控制通道，无人值守）       │
└─────────┬──────────────────────────┬─────────────┘
          │ WSS 事件/心跳             │ RustDesk 协议
          │ HTTPS 媒体/帧上传         │ 21115–21119
          ▼                          ▼
┌────────────── 云端（阿里云 ECS 2C2G）─────────────┐
│ ③ monitorkids-server（Rust 单二进制）             │
│    axum + tokio + rusqlite；规则引擎；REST+SSE轮询 │
│    askama + htmx 服务端渲染控制台（零手写 JS）     │
│    127.0.0.1:8080 ← Caddy TLS :8443               │
│ ④ hbbs / ⑤ hbbr（RustDesk Docker，已部署）        │
└─────────┬──────────────────────────┬─────────────┘
          │ HTTPS                    │ RustDesk 客户端
          ▼                          ▼
┌────────────── 控制端（家长）──────────────────────┐
│ ⑥ Web 控制台：总览/详情/规则/告警/媒体/直播/改密   │
│ ⑦ RustDesk 客户端：实时视频 + 远程触控            │
└──────────────────────────────────────────────────┘
```

## 技术栈

- **服务端**：Rust（axum 0.8 / tokio / rusqlite bundled / askama / bcrypt / sha2），单静态二进制，常驻内存 ~30MB
- **Web**：askama 服务端渲染 + htmx 局部刷新 + 轮询，无 Node/npm/前端构建链
- **TLS**：Caddy 反代，自签内部 CA（Agent 内置根证书固定信任）；可升级 sslip.io + Let's Encrypt
- **Agent**：Kotlin 原生（minSdk 26 / target 35），OkHttp WSS + Camera2 + AccessibilityService + UsageStatsManager
- **构建**：服务端在 ECS 原生构建（rsproxy 镜像）；Agent 用 Gradle 8.10 + AGP 8.6 + JDK 21
- **部署**：systemd + `scripts/deploy.sh`（tar-over-SSH 同步 → 增量构建 → mv 原子替换 → 重启 → 健康检查）

## 仓库结构

```
├── server/          Rust 服务端（src/ + templates/）
├── agent/           Kotlin Android 工程
├── scripts/         deploy.sh / backup.sh / fetch-ca.sh
├── deploy/          Caddyfile / systemd units（环境变量驱动）
├── docs/            setup.md 部署流程 / 设备手册 / RustDesk 手册
├── config.example.sh  配置模板（复制为 config.sh 填写，gitignore）
├── reference/       RustDesk 源码参考（gitignore，不入库）
└── PLAN.md          实施计划与里程碑验收记录
```

## 快速开始

**完整从零部署流程见 [docs/setup.md](docs/setup.md)**。所有个人信息（服务器地址、密钥、密码）只填在 gitignore 的 `config.sh` / `config.env`，仓库不含任何部署私有信息。

```bash
cp config.example.sh config.sh && vim config.sh   # 填你的服务器信息
scripts/deploy.sh                                 # 服务端同步+构建+部署
scripts/fetch-ca.sh                               # Agent TLS 信任你的服务器证书
cd agent && gradle :app:assembleDebug             # 构建 APK
```
设备接入与权限/保活必做项见 [docs/device-provisioning.md](docs/device-provisioning.md)；控制通道见 [docs/rustdesk-c1.md](docs/rustdesk-c1.md)。

## 关键平台结论（真机实测，Lenovo TB710FU / Android 16 / ZUXOS）

1. **FGS 类型必须 specialUse**：dataSync 在 Android 15+ 有 6h/24h 配额，超限崩溃
2. **厂商自启动白名单是保活硬前提**：不开启时联想 ZuiAutoRunManager 拦截一切后台拉起（含 JobScheduler），adb 无法绕过
3. **截图走无障碍 takeScreenshot**：规避 Android 14+ MediaProjection 每会话弹窗；重装 App 后无障碍设置可能被重置
4. **相机 while-in-use**：该机型实测亮屏/灭屏后台拍照均成功（camera 型 FGS 已运行时升级类型未被拦截）；其他机型需复测
5. **隐私指示器不可隐藏**：拍照绿点系统强制显示——对孩子保持透明是设计原则
6. 3Mbps 出带宽：不做自研视频流；1fps 截图流与 RustDesk 自适应码率在预算内

## 里程碑

M0 服务端骨架 → M1 Agent 核心 → M2 行为监控 → M3 规则告警 → M4 截图 → M5 拍照 → M6 加固 → M7 实时屏幕（全部完成，2026-12-06）
二期：DeviceOwner（防卸载/远程锁屏/应用限制）、报告推送、告警外发（邮件/Server酱）

## 安全与隐私

- 孩子隐私数据（截图/照片/使用记录）全链路加密 + 鉴权，绝不无鉴权暴露
- 设备 token 哈希存储；媒体上传一次性 token；帧上传设备 token + 流窗口校验
- 登录限流 5 次/分钟；会话 bcrypt + 持久化；指令 ts+nonce 防重放
- 监控对孩子透明：常驻通知与相机绿点均可见，建议告知孩子这是家长的安全功能

## 许可

本项目自用。参考的 RustDesk 源码为 AGPL-3.0（仅借鉴思路与模块实现，未整体 fork）；若对外分发需遵守相应许可。