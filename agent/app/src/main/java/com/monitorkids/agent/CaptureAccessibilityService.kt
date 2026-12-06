package com.monitorkids.agent

import android.accessibilityservice.AccessibilityService
import android.graphics.Bitmap
import android.os.Build
import android.view.Display
import android.view.accessibility.AccessibilityEvent

class CaptureAccessibilityService : AccessibilityService() {

    companion object {
        @Volatile
        var instance: CaptureAccessibilityService? = null
    }

    override fun onServiceConnected() {
        instance = this
        // 无障碍服务由系统绑定：进程被杀后系统会重启进程重绑，
        // 借此拉起主服务，构成无 root 下最强的自启动/复活锚点
        if (Config.isEnrolled(this)) {
            AgentService.start(this)
            AlarmReceiver.schedule(this)
        }
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent?) {}

    override fun onInterrupt() {}

    override fun onDestroy() {
        instance = null
        super.onDestroy()
    }

    fun capture(cb: (Bitmap?) -> Unit) {
        if (Build.VERSION.SDK_INT < 30) {
            cb(null)
            return
        }
        takeScreenshot(Display.DEFAULT_DISPLAY, mainExecutor, object : TakeScreenshotCallback {
            override fun onSuccess(screenshot: ScreenshotResult) {
                val hw = Bitmap.wrapHardwareBuffer(screenshot.hardwareBuffer, screenshot.colorSpace)
                val copy = hw?.copy(Bitmap.Config.ARGB_8888, false)
                screenshot.hardwareBuffer.close()
                cb(copy)
            }

            override fun onFailure(errorCode: Int) {
                cb(null)
            }
        })
    }
}