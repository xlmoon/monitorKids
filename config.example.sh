# monitorKids 部署配置模板
# 使用方法：cp config.example.sh config.sh && 编辑 config.sh（config.sh 已被 gitignore）
# 服务端对应文件：/opt/monitorkids/config.env（格式见 docs/setup.md）

# SSH 私钥路径（登录你的服务器用）
MK_SSH_KEY=~/path/to/your-server-key.pem
# 服务器 SSH 地址
MK_SERVER=root@YOUR_SERVER_IP
# 公网访问主机（IP 或域名；域名需自行备案/解析）
MK_PUBLIC_HOST=YOUR_SERVER_IP
# 公网业务端口（安全组需放行）
MK_PUBLIC_PORT=8443
# 控制台初始管理员密码（首次启动生效，之后请在控制台改密）
MK_ADMIN_PASSWORD=CHANGE_ME_LONG_RANDOM