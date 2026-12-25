# 设备部署手册（Android Agent）

适用：monitorKids Agent APK 安装到被监控 Android 设备。首台验证设备：Lenovo TB710FU / Android 16 / ZUXOS 1.5。

## 一、准备
- Mac 已装 adb；设备开启「开发者选项 → USB 调试」并授权本机
- 控制台（https://<MK_PUBLIC_HOST>:<MK_PUBLIC_PORT>）→「绑定设备」→ 创建设备，记录 **设备 ID** 与 **Token**（Token 仅显示一次）

## 二、安装与绑定
```bash
adb install -r agent/app/build/outputs/apk/debug/app-debug.apk
# 一键绑定（推荐）：
adb shell am start -n com.monitorkids.agent/.MainActivity \
  --es device_id <设备ID> --es token <Token>
```
也可在 App 界面手动填写绑定。

## 三、权限与保活（每台设备必做）
```bash
# 通知权限
adb shell pm grant com.monitorkids.agent android.permission.POST_NOTIFICATIONS
# 使用统计权限（M2 应用监控）
adb shell appops set com.monitorkids.agent GET_USAGE_STATS allow
# 相机权限（M5 拍照）
adb shell pm grant com.monitorkids.agent android.permission.CAMERA
# 电池优化白名单
adb shell dumpsys deviceidle whitelist +com.monitorkids.agent
# 无障碍截图服务（M4）
adb shell settings put secure enabled_accessibility_services \
  com.monitorkids.agent/com.monitorkids.agent.CaptureAccessibilityService
adb shell settings put secure accessibility_enabled 1
# 自愈权限：无障碍被系统重置时 Agent 可自行重写设置触发重绑（华为重启后常见）
adb shell pm grant com.monitorkids.agent android.permission.WRITE_SECURE_SETTINGS
```

**必须手动（adb 无法绕过）：**
1. **厂商自启动白名单**：联想为「安全中心 → 自启动管理」允许 monitorKids Agent。
   不开启时 ZuiAutoRunManager 拦截一切后台拉起（含系统 JobScheduler），保活全部失效。
   其他品牌：小米「手机管家→自启动」、华为「应用启动管理→手动允许」、三星「电池→后台使用限制」豁免。
2. 厂商省电/休眠名单中豁免本应用（如有）。

## 四、验收清单
- [ ] 控制台设备卡片显示在线，电量/网络/当前应用正确
- [ ] 灭屏 → 灰色「待机」；亮屏 → 几秒内恢复「在线」（在线语义：使用期间必须在线）
- [ ] 切换应用 5s 内出现 app_change 事件
- [ ] 「截图」按钮 ~2s 出图
- [ ] 「前置拍照」出图（亮屏/灭屏各测一次）
- [ ] 杀进程测试：`adb shell run-as com.monitorkids.agent kill $(adb shell pidof com.monitorkids.agent)`，10s 内自恢复
- [ ] 重启设备后 Agent 自启（BOOT_COMPLETED）
- [ ] 灭屏 15 分钟后服务端仍有 `alive` 事件（闹钟存活 ping，证明复活链路健康）

## 五、已知平台结论（实测）
| 项 | 结论 |
|----|------|
| FGS 类型 | Android 14+ 用 specialUse（dataSync 有 6h/24h 配额会崩溃）；Android 12–13 自动回退 dataSync（无配额限制）；拍照时叠加 camera 类型 |
| 联想自启动 | 不开白名单则 JobScheduler/START_STICKY 全部失效 |
| 无障碍设置 | 重装 App 后可能被系统重置，需重新执行第三节命令 |
| 相机 while-in-use | TB710FU/Android 16 实测亮屏+灭屏后台拍照均成功；其他机型需复测 |
| 隐私指示器 | 拍照时状态栏绿点不可隐藏（无 root），对孩子保持透明 |
| 存活盲区 | 灭屏断连后服务端无法区分"睡觉"与"Agent 已死"；闹钟每 15 分钟 HTTP 存活 ping 补盲，48h 无信号自动转离线告警 |

## 六、多设备
同一 APK 重复以上步骤，每台设备独立 ID/Token。控制台总览自动汇总。