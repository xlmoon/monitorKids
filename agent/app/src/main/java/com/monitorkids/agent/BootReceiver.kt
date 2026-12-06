package com.monitorkids.agent

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

class BootReceiver : BroadcastReceiver() {
    override fun onReceive(ctx: Context, intent: Intent) {
        if (intent.action == Intent.ACTION_BOOT_COMPLETED && Config.isEnrolled(ctx)) {
            AgentService.start(ctx)
            WatchdogJobService.schedule(ctx)
            AlarmReceiver.schedule(ctx)
        }
    }
}