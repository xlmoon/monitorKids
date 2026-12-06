# C1：RustDesk 控制通道接入手册

目的：家长 Mac/手机实时查看平板屏幕并远程触控（干预执行器），复用自建 hbbs/hbbr。

## 服务端（自行部署）
- 用官方镜像跑 hbbs/hbbr（Docker），端口 21115–21119，安全组放行
- 启动时自选一个密钥（-k 参数），记下该公钥字符串；示例：
  `docker run -d --name hbbs -p 21115-21119:21115-21119 -p 21116:21116/udp rustdesk/rustdesk-server hbbs -k <你的密钥>`
  `docker run -d --name hbbr -p 21117:21117 rustdesk/rustdesk-server hbbr -k <你的密钥>`

## 平板端
1. 安装官方 RustDesk Android APK（GitHub releases 或官网；勿用修改版）
2. 设置 → ID/中继服务器：
   - ID 服务器：`<你的服务器IP或域名>`
   - 中继服务器：`<你的服务器IP或域名>`
   - Key：`<你的hbbs密钥>`
3. 设置 → 安全 → 启用「固定密码」，设一个家长知道的密码（无人值守访问）
4. 允许屏幕捕获/无障碍等首次授权弹窗
5. 保活：同 Agent 手册——自启动白名单 + 电池优化豁免（RustDesk 客户端同样受 ZUXOS 管控）

## 家长端（Mac/手机）
1. 安装 RustDesk 客户端，同样填写 ID 服务器与 Key
2. 输入平板的 RustDesk ID + 固定密码 → 连接
3. 验证：实时画面流畅、可触控操作

## 注意
- 实时画面走 RustDesk 自适应码率；3Mbps 出带宽下建议中低画质
- 打洞失败时自动经 hbbr 中继（流量过 ECS，注意带宽）
- 此通道为"人主动连上去看"，不做常驻监控；常驻监控/告警走 monitorKids 自建通道
- 对孩子透明：告知这是家长的安全管理功能