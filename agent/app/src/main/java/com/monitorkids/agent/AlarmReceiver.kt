package com.monitorkids.agent

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Build

class AlarmReceiver : BroadcastReceiver() {
    override fun onReceive(ctx: Context, intent: Intent) {
        if (Config.isEnrolled(ctx)) {
            AgentService.start(ctx)
            // 灭屏期间闹钟触发时上报存活，服务端可区分"睡觉"与"监控已死"
            val pending = goAsync()
            Thread {
                runCatching { AlivePing.send(ctx) }
                pending.finish()
            }.start()
        }
        schedule(ctx)
    }

    companion object {
        private const val REQ = 2001

        fun schedule(ctx: Context) {
            val am = ctx.getSystemService(Context.ALARM_SERVICE) as AlarmManager
            val pi = PendingIntent.getBroadcast(
                ctx, REQ, Intent(ctx, AlarmReceiver::class.java),
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
            )
            val trigger = System.currentTimeMillis() + 15 * 60 * 1000
            if (Build.VERSION.SDK_INT >= 23) {
                am.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, trigger, pi)
            } else {
                am.set(AlarmManager.RTC_WAKEUP, trigger, pi)
            }
        }
    }
}