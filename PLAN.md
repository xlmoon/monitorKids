# monitorKids 实施计划

> 家长监控孩子偷玩 Android 平板的系统：采集 → 判断 → 告警 → 干预 → 回溯。
> 制定：2026-12-06。修订：2026-12-06（确认双通道架构 + Rust 服务端，零手写 JS）。

## 0. 已确认的核心决策
- **双通道架构**：自建轻量监控通道（Kotlin Agent + Rust 服务端）+ 复用现成 RustDesk 作控制通道（实时屏幕查看/远程触控）。不整体 fork RustDesk 客户端，仅借鉴源码模块。
- **服务端用 Rust**，不用 Node.js；Web 控制台服务端渲染（askama + htmx + SSE），零手写 JS、无前端构建链。
- 公网访问，复用现有阿里云 ECS（<你的服务器IP或域名>，2C2G/3Mbps/40G，已跑 RustDesk hbbs/hbbr Docker 容器）。
- 多设备支持：同一 APK，一机一 token 绑定。
- 摄像头：一期按需拍照（接受可见通知/绿点）；实时取景由 RustDesk 通道承接。

## 1. 目标与范围

### MVP（一期）
| # | 功能 | 说明 |
|---|------|------|
| F1 | 多设备管理 | 设备注册表，一机一 token，同一 APK 扫码/输码绑定；命名/分组 |
| F2 | 在线状态与遥测 | 心跳、在线/离线判定、电量、充电、网络类型、屏幕亮灭、解锁/锁屏事件 |
| F3 | 使用行为监控 | 当前前台应用 + 切换事件流；按应用/按天使用时长统计（UsageStatsManager） |
| F4 | 规则引擎 + 告警 | 时段规则（上课/深夜不应亮屏）、应用黑名单、连续使用时长上限、设备离线/agent 异常告警 |
| F5 | 按需截图 | 指令下发 → MediaProjection 截屏 → 压缩回传 → Web 查看 |
| F6 | 按需拍照 | 前置/后置摄像头拍一张回传（camera 型前台服务） |
| F7 | Web 控制台 | 登录、设备总览、单设备详情/时间线、规则配置、告警中心、媒体查看 |
| F8 | 审计基础 | 事件时间线回放、媒体保留策略（30 天自动清理） |

### 控制通道（并行小任务，依赖现成 RustDesk）
| # | 功能 | 说明 |
|---|------|------|
| C1 | RustDesk 无人值守接入 | 平板装官方 RustDesk APK → 指向自建 hbbs → 设固定密码；家长 Mac/手机即可实时看屏幕+触控 |

### 二期
- DeviceOwner 路线：防卸载、远程锁屏、应用限制、每日配额
- 每日/每周报告推送
- 告警外发通道（邮件/Server酱）

## 2. 总体架构（端 → 云 → 控制端）

```
┌────────────────── 设备端（每台 Android）──────────────────┐
│ ① MonitorKids Agent（自建 Kotlin，常驻前台服务）           │
│    遥测心跳/应用监控/使用统计/按需截图/按需拍照            │
│    离线事件缓存/保活/绑定认证                              │
│ ② RustDesk 官方客户端（控制通道）                          │
│    指向自建 hbbs，固定密码无人值守 → 实时屏幕+远程触控     │
└──────────┬──────────────────────────────┬─────────────────┘
           │ WSS 遥测/事件                 │ RustDesk 协议
           │ HTTPS 媒体上传                │ TCP/UDP 21115–21119
           ▼                              ▼
┌────────────────── 云端（ECS <你的服务器IP或域名>）────────────────┐
│ ③ monitorkids-server（Rust：axum+tokio+rusqlite，单二进制）│
│    连接管理(心跳判活)/规则引擎/告警/指令路由               │
│    SQLite/媒体存储+30天清理/REST+SSE+htmx 控制台           │
│    127.0.0.1:8080 ← Caddy TLS :8443（唯一新增公网端口）    │
│ ④ hbbs（已在跑，Docker）：ID 注册/打洞协调                 │
│ ⑤ hbbr（已在跑，Docker）：流量中继                         │
└──────────┬──────────────────────────────┬─────────────────┘
           │ HTTPS / SSE                   │ RustDesk 客户端协议
           ▼                              ▼
┌────────────────── 控制端（家长）───────────────────────────┐
│ ⑥ Web 控制台（浏览器，主入口）：总览/时间线/统计/规则/     │
│    告警/截图·拍照按钮/媒体库                               │
│ ⑦ RustDesk 客户端（Mac/手机，按需）：实时屏幕+远程操作     │
└────────────────────────────────────────────────────────────┘
```

职责划分：
| 需求 | 通道 |
|------|------|
| 7×24 状态/行为监控、规则告警 | 自建 Agent + Rust 服务 |
| 按需截图/拍照取证（留档） | 自建 Agent |
| 实时看屏幕 + 远程操作 | RustDesk 现成全套（不自研视频流） |
| 防卸载/远程锁屏（二期） | DeviceOwner（自建 Agent 内） |

端口规划：8443 唯一新增公网端口；8080 仅绑 127.0.0.1；勿动 22/111/21115–21119。

## 3. 技术选型

| 层 | 选型 | 理由 |
|----|------|------|
| 服务端 | **Rust：axum（HTTP+WS）+ tokio + rusqlite** | 单静态二进制，常驻内存预计 30–50MB（对标 hbbs）；2C2G 从容 |
| Web 控制台 | **askama 服务端渲染 + htmx + SSE** | 零手写 JS、无 npm/构建链；实时更新走 SSE |
| TLS | Caddy 反代 :8443 | sslip.io（47-115-61-193.sslip.io）+ Let's Encrypt 免备案拿可信证书；失败回退自签 |
| Agent | Kotlin 原生（minSdk 26） | 深度系统集成；Flutter/RN 不适用 |
| 控制通道 | RustDesk 官方客户端 + 现有 hbbs/hbbr | 已部署，零开发 |
| 进程管理 | systemd（Restart=always） | 开机自启、崩溃重拉 |
| 构建/部署 | Mac 上 cargo-zigbuild 交叉编译 x86_64-unknown-linux-gnu | 与 ECS 同架构；scp 单二进制上线，不在小机器上编译 |

## 4. 参考源码（已下载到 reference/，只借鉴不 fork）
| 仓库 | 借鉴内容 |
|------|----------|
| reference/rustdesk（客户端） | Android MediaProjection 截屏的 Kotlin 实现 → Agent capture 模块；连接/重连模型 |
| reference/rustdesk-server（hbbs/hbbr） | tokio 长连接管理、心跳判活模式 → 服务端连接层；密钥认证思路 |
| 不照搬 | RustDesk 的 protobuf-over-TCP/UDP 打洞协议（我们用 JSON-over-WSS）；Flutter UI 层 |

许可证注意：RustDesk 为 AGPL-3.0。本项目自用不受影响；借鉴代码若对外分发需遵守 AGPL。

## 5. 服务端设计

### 5.1 数据模型（SQLite）
```
devices      id, name, group_name, token_hash, android_ver, brand, model,
             agent_ver, last_seen_at, status, created_at
events       id, device_id, type, payload_json, device_ts, server_ts
             -- type: heartbeat/online/offline/screen_on/screen_off/unlock/
             --       app_foreground/app_change/battery/agent_warning
usage_daily  device_id, date, package_name, foreground_ms, launch_count
rules        id, device_id(NULL=全局), kind(time_window/app_blacklist/duration/offline),
             params_json, enabled
alerts       id, device_id, rule_id, kind, message, media_id(NULL), created_at, read_at
media        id, device_id, kind(screenshot/photo), path, size, device_ts, created_at
commands     id, device_id, type, params_json, status(pending/acked/done/failed/expired),
             created_at, finished_at
users        id, username, password_hash  -- Web 登录，初始单管理员
```

### 5.2 设备通信协议（WSS，JSON 消息）
统一信封：`{ v:1, type, deviceId, ts, nonce, payload }`

| 方向 | type | 说明 |
|------|------|------|
| 设备→云 | `hello` | 连接认证：deviceId + token；校验后标记在线 |
| 设备→云 | `heartbeat` | 每 30s；携带电量/屏幕/网络摘要 |
| 设备→云 | `event` | 遥测与应用切换事件（断网本地缓存，重连补传，按 device_ts 入库） |
| 设备→云 | `usage_report` | 每日使用统计增量 |
| 设备→云 | `cmd_ack` / `cmd_result` | 指令确认与结果（含媒体上传凭证） |
| 云→设备 | `cmd` | screenshot / photo(lens) / set_config；commandId，60s 超时 expired |

在线判定：90s 无心跳 → offline + 触发离线规则。指令防重放：ts ±300s 窗口 + nonce 去重。

### 5.3 媒体管道
1. Web 发起 → commands 记录 → WSS 下发
2. Agent 采集压缩（截图 WebP q70 目标 <300KB；照片 <500KB）
3. HTTPS POST `/api/media/upload`（一次性 upload token，绑定 commandId）
4. 落盘 `data/media/{device}/{date}/`（随机文件名），写 media 表，回执
5. 每日清理 30 天前媒体；出方向媒体请求排队串行（保护 3Mbps）

### 5.4 REST / 页面路由（session 认证）
```
POST /login                        登录（bcrypt，限流 5 次/分钟）
GET  /                             设备总览（htmx 局部刷新 + SSE 状态推送）
GET  /devices/:id                  详情：时间线/统计/截图·拍照按钮
GET/POST/PUT/DELETE /rules         规则 CRUD
GET  /alerts                       告警中心；POST /alerts/:id/read
POST /devices/:id/commands         下指令（screenshot/photo）
GET  /media/:id                    媒体文件（鉴权流式返回）
POST /api/media/upload             设备上传（upload token）
POST /devices/enroll               生成绑定码/二维码
WS   /ws/device                    设备接入
GET  /sse                          Web 实时推送（状态/事件/告警）
```

### 5.5 规则引擎
- 事件驱动：事件入库后过该设备生效规则（全局 + 设备级）
- 类型：time_window（禁止时段亮屏/解锁/前台）、app_blacklist（包名命中）、duration（单应用连续前台 > N 分钟）、offline（离线 > N 分钟）
- 去抖：同规则同设备 10 分钟内不重复告警
- MVP 通道：SSE 实时推送 + 告警中心；邮件/Server酱 二期配置化

### 5.6 安全清单
- 全链路 TLS；设备 token 哈希存储；Web 密码 bcrypt
- 指令 nonce 防重放；媒体上传一次性 token；媒体 URL 鉴权 + 随机文件名
- 登录限流；安全组仅 22 + 8443；SSH 保持密钥登录
- 孩子隐私数据（截图/照片/使用记录）绝不无鉴权暴露

## 6. Android Agent 设计

### 6.1 模块
```
agent/
├── core/        前台服务、WSS 客户端（OkHttp）、重连退避、离线事件缓存
├── enroll/      首启绑定（扫码或输 token + 服务器地址）
├── telemetry/   电量/屏幕/解锁广播，心跳组装
├── appmonitor/  UsageStatsManager 前台应用轮询（亮屏 5s/灭屏 60s 自适应）+ 日统计
├── capture/     无障碍 takeScreenshot 按需截图（主）+ MediaProjection（备选）
├── camera/      Camera2 拍照，camera 型 FGS，前后摄
├── keepalive/   BOOT_COMPLETED 自启、电池优化白名单、厂商自启动引导页
└── policy/      （二期）DeviceAdminReceiver、防卸载、锁屏
```

### 6.2 权限路线（首台设备已确认：Lenovo TB710FU / Android 16 SDK 36 / arm64）
| 能力 | 方案 |
|------|------|
| 前台应用/时长 | UsageStats 授权一次；辅以无障碍窗口事件 |
| 截图 | **AccessibilityService.takeScreenshot()（API 30+）为主**：一次启用后按需静默截图，规避 Android 14+ MediaProjection 每会话弹窗；MediaProjection 仅作备选 |
| 拍照 | camera FGS + 可见通知 + 绿点；Android 16 while-in-use 最严，仅亮屏/前台场景可用 |
| 防卸载/保活 | 普通路线弱；DeviceOwner（二期）可禁卸载。联想 ZUXOS 需手动开自启动 + 电池优化白名单 |
| 远程锁屏 | 二期 DeviceOwner lockNow() |

### 6.3 保活与在线语义（真机实测结论，Lenovo ZUXOS / Android 16 + Huawei / Android 12）
- **在线语义**：亮屏使用期间必须在线；灭屏 = 待机（idle，灰色徽标，不告警）；亮屏期间失联 = 真离线（红色，告警）。Agent 灭屏主动 graceful close（先送 screen_off 事件再 ws.close，cancel 会丢帧）、零锁零耗电；亮屏信号立即重连
- **FGS 类型**：Android 14+ specialUse（dataSync 有 6h/24h 配额会崩溃）；12–13 回退 dataSync；拍照叠加 camera
- **厂商自启动白名单是硬前提**：不开启时 ZuiAutoRunManager/华为管家拦截一切后台拉起（含 JobScheduler），adb 无法绕过，必须 UI 手动开启
- 四层保活：START_STICKY + JobScheduler 看门狗（15min persisted）+ AlarmManager 闹钟链（setAndAllowWhileIdle 15min，进程死后系统仍触发）+ BOOT_COMPLETED
- **复活锚点（无 root 最强自启动）**：CaptureAccessibilityService 由系统绑定，进程被杀后系统自动重启进程重绑；onServiceConnected 内拉起 AgentService + 重排闹钟。华为实测：未开白名单杀进程后仍自动复活重连
- 真·系统服务（/system/priv-app）需 root/刷机；华为 2018 起停发解锁码，该路不可行；DeviceOwner（二期）防卸载防篡改但不豁免厂商杀进程
- 重连：网络恢复回调立即重连；退避上限 10s、成功重置
- 电池优化白名单：adb `dumpsys deviceidle whitelist +包名` 可代劳

### 6.4 控制通道初始化（C1，家长操作手册）
1. 平板装官方 RustDesk APK
2. 设置 → ID/中继服务器：填自建 hbbs（<你的服务器IP或域名>），key 用自建 hbbs 的公钥
3. 设固定密码（无人值守）；关闭"仅本次允许"类选项
4. 家长 Mac/手机 RustDesk 客户端验证：实时屏幕 + 触控可用
5. 注意：RustDesk 客户端自身也需保活设置；实时查看依赖平板端服务存活

## 7. 部署方案（ECS）
1. 目录：`/opt/monitorkids/{bin,data}`；data 独立便于备份
2. 构建：Mac `cargo zigbuild --release --target x86_64-unknown-linux-gnu` → scp 单二进制
3. systemd：`monitorkids.service`（Restart=always，MemoryMax=512M）
4. Caddy：`47-115-61-193.sslip.io:8443` 自动 HTTPS → 127.0.0.1:8080；失败回退自签
5. 安全组放行 8443（**需用户控制台操作**）
6. `scripts/deploy.sh`：构建 + rsync + 远端重启 + 健康检查，可回滚（保留上一版二进制）
7. 备份：SQLite 每日 `.backup` 到 data/backups 保留 7 份；媒体不备份
8. 共存验证：部署后确认 hbbs/hbbr（21115–21119）不受影响

## 8. 里程碑

| 里程碑 | 内容 | 验收标准 |
|--------|------|----------|
| M0 服务端骨架 ✅ | Rust axum 服务 + SQLite + 登录 + 设备注册 + WSS 接入 + 模拟设备脚本；已部署上线（2026-12-06 公网验收通过，含断连/心跳超时双路径离线判定） | 浏览器登录看到模拟设备在线；心跳/离线判定正确 |
| M1 Agent 核心 ✅ | Kotlin 工程、绑定（UI + adb intent 双通道）、前台服务（specialUse）、WSS、心跳遥测、保活（2026-12-06 真机验收：杀进程 10s 自恢复重连） | 真机绑定后稳定在线 24h（长期观察中）；杀进程自恢复或触发告警 ✅ |
| C1 控制通道 | 平板 RustDesk 无人值守配置（可与 M2–M5 并行） | 家长 Mac 实时看到平板屏幕并可触控 |
| M2 行为监控 ✅ | 前台应用事件流 + 使用统计 + Web 时间线/图表（2026-12-06 真机验收：app_change 5s 内可见、当前应用卡片、日统计入库展示；UsageStats 权限经 adb appops GET_USAGE_STATS 授予） | 真机切换应用 Web 5s 内可见；日统计与系统基本一致 |
| M3 规则告警 ✅ | 四类规则 + 去抖 + 告警中心 + 未读徽标（2026-12-06 真机全链路验证：黑名单/时段/时长/离线均触发；测试规则已清理） | 模拟违规全部触发且无告警风暴 |
| M4 按需截图 ✅ | 无障碍 takeScreenshot 全链路 + 媒体库 + 指令状态（2026-12-06 真机验收：Web 下指令 ~2s 回传可见；无障碍经 adb settings 启用，注意重装 App 后可能被系统重置需重新启用） | 真机下指令 10s 内 Web 看到截图 |
| M5 按需拍照 ✅ | Camera2 全链路 + 前后摄（2026-12-06 真机实测：TB710FU/Android 16 亮屏与灭屏后台拍照均成功，camera 型 FGS 已运行时升级类型未被 while-in-use 拦截；其他机型需复测；绿点指示器仍会显示，保持对孩子透明） | 亮屏状态指令拍照成功；记录各版本限制 |
| M6 加固收尾 ✅ | session 持久化（重启不掉登录）、媒体 30 天清理、指令 60s 超时、SQLite 每日 3:10 备份保留 7 份、安全抽查（未认证 303/伪造上传 401）、部署/备份脚本、设备部署手册与 RustDesk 手册（2026-12-06 验收通过） | 安全清单全过；断电重启全链路自恢复 |
| M7 实时屏幕 ✅ | 浏览器 1fps 截图流直播（2026-12-06 验收：帧率 ~1fps、单帧 ~7-100KB、5 分钟自动停、灭屏暂停、设备 token 鉴权帧上传；入口：设备详情→实时屏幕） | 网页零安装看实时画面 |
| M8 数据管理 ✅ | 历史数据按设备+时间范围+类型删除（含媒体文件），二次确认 guard（2026-12-06 验收通过） | 删除范围精确、不可恢复提示明确 |

依赖：M0 → M1 → M2 → M3；M4/M5 仅依赖 M1 可并行；C1 独立随时可做。

## 9. 测试计划
- 服务端：协议单测（认证/重放/离线判定）、规则引擎单测、模拟设备压测（10 台并发心跳）
- Agent：真机矩阵（待设备清单）；重点：Doze、厂商杀后台、断网补传、权限被收回
- 控制通道：RustDesk 打洞成功率（家庭 NAT 下）、中继回退、无人值守重连
- 端到端：各里程碑验收标准即 E2E 用例
- 安全：未认证 API 全 401；token 重放拒绝；媒体无鉴权不可读

## 10. 风险与对策
| 风险 | 等级 | 对策 |
|------|------|------|
| 厂商杀后台导致离线（Agent 与 RustDesk 客户端都受影响） | 高 | 保活引导 + 离线告警兜底 + 开机自启；DeviceOwner 二期根治 |
| Android 14+ 相机后台启动被拒 | 高 | M5 限定亮屏/豁免场景；实时看娃改用 RustDesk 通道 |
| MediaProjection 授权弹窗需配合 | 中 | 首装家长完成授权；14+ 每会话确认问题 M4 实测定对策 |
| 3Mbps 带宽争抢 | 中 | 媒体压缩 + 出队串行 + 事件流优先；RustDesk 自适应码率 |
| 孩子发现并卸载/对抗 | 中 | 透明化沟通 + 卸载告警；DeviceOwner 防卸载（二期） |
| Rust 开发/编译速度慢 | 中 | Mac 交叉编译；axum 生态成熟；MVP 控制复杂度 |
| sslip.io 证书申请失败 | 低 | 回退自签证书，设备端固定信任 |
| 公网暴露被扫 | 中 | 仅 8443 + 登录限流 + fail2ban（可选） |

## 11. 待决问题
1. ~~设备品牌 + Android 版本~~ **已确认首台：Lenovo TB710FU，Android 16（SDK 36），ZUXOS 1.5，arm64-v8a**（adb 已授权连接）。其余设备待补充。
2. **[阻塞二期干预]** 是否接受恢复出厂 + adb DeviceOwner
3. ~~安全组放行 8443~~ **已放行，公网验收通过（2026-12-06）**

## 12. 仓库结构
```
monitorKids/
├── PLAN.md              本文件
├── server/              Rust（axum + tokio + rusqlite + askama/htmx 模板）
├── agent/               Kotlin Android 工程
├── reference/           参考源码（已下载，不修改）
│   ├── rustdesk/        客户端：借鉴 Android 截屏/连接模型
│   └── rustdesk-server/ hbbs/hbbr：借鉴连接管理/心跳
├── scripts/             deploy.sh / backup.sh / simulate-device（Rust 或 shell）
└── docs/                协议文档、权限引导、RustDesk 无人值守手册、运维手册
```