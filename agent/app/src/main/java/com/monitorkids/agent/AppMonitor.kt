package com.monitorkids.agent

import android.app.usage.UsageEvents
import android.app.usage.UsageStatsManager
import android.content.Context
import android.content.pm.PackageManager
import android.os.PowerManager
import android.util.Log
import org.json.JSONArray
import org.json.JSONObject
import java.text.SimpleDateFormat
import java.util.Calendar
import java.util.Date
import java.util.Locale

class AppMonitor(
    private val ctx: Context,
    private val sendEvent: (String, JSONObject) -> Unit,
    private val sendRaw: (String) -> Unit,
    private val envelope: (String, JSONObject) -> String,
) {
    companion object {
        private const val TAG = "AppMonitor"
        private const val USAGE_REPORT_SEC = 300L
    }

    private val usm = ctx.getSystemService(Context.USAGE_STATS_SERVICE) as UsageStatsManager
    private var lastPkg = ""
    private var warnedNoPermission = false

    suspend fun appLoop(isActive: () -> Boolean, delayMs: suspend (Long) -> Unit) {
        var lastPoll = System.currentTimeMillis() - 5000
        while (isActive()) {
            val now = System.currentTimeMillis()
            val fg = runCatching {
                val events = usm.queryEvents(lastPoll, now)
                var found: String? = null
                val e = UsageEvents.Event()
                while (events.hasNextEvent()) {
                    events.getNextEvent(e)
                    if (e.eventType == UsageEvents.Event.MOVE_TO_FOREGROUND) found = e.packageName
                }
                found
            }.getOrElse {
                if (!warnedNoPermission) {
                    warnedNoPermission = true
                    Log.w(TAG, "UsageStats 无权限: ${it.message}")
                    sendEvent("agent_warning", JSONObject().put("reason", "usage_stats_not_granted"))
                }
                null
            }
            lastPoll = now
            if (fg != null && fg != lastPkg) {
                lastPkg = fg
                sendEvent(
                    "app_change",
                    JSONObject().put("package", fg).put("label", appLabel(fg))
                )
            }
            val pm = ctx.getSystemService(Context.POWER_SERVICE) as PowerManager
            delayMs(if (pm.isInteractive) 5000L else 60000L)
        }
    }

    suspend fun usageLoop(isActive: () -> Boolean, delayMs: suspend (Long) -> Unit) {
        while (isActive()) {
            runCatching { reportUsage() }
                .onFailure { Log.w(TAG, "usage report failed: ${it.message}") }
            delayMs(USAGE_REPORT_SEC * 1000)
        }
    }

    private fun reportUsage() {
        val cal = Calendar.getInstance().apply {
            set(Calendar.HOUR_OF_DAY, 0)
            set(Calendar.MINUTE, 0)
            set(Calendar.SECOND, 0)
            set(Calendar.MILLISECOND, 0)
        }
        val startOfDay = cal.timeInMillis
        val now = System.currentTimeMillis()
        val stats = usm.queryUsageStats(UsageStatsManager.INTERVAL_DAILY, startOfDay, now)
        val launches = HashMap<String, Int>()
        runCatching {
            val events = usm.queryEvents(startOfDay, now)
            val e = UsageEvents.Event()
            while (events.hasNextEvent()) {
                events.getNextEvent(e)
                if (e.eventType == UsageEvents.Event.MOVE_TO_FOREGROUND) {
                    launches[e.packageName] = (launches[e.packageName] ?: 0) + 1
                }
            }
        }
        val arr = JSONArray()
        for (s in stats) {
            if (s.totalTimeInForeground <= 0) continue
            arr.put(
                JSONObject()
                    .put("package", s.packageName)
                    .put("foregroundMs", s.totalTimeInForeground)
                    .put("launchCount", launches[s.packageName] ?: 0)
            )
        }
        val date = SimpleDateFormat("yyyy-MM-dd", Locale.US).format(Date())
        val payload = JSONObject().put("date", date).put("stats", arr)
        sendRaw(envelope("usage_report", payload))
        Log.i(TAG, "usage_report: ${arr.length()} apps")
    }

    private fun appLabel(pkg: String): String = runCatching {
        val pm = ctx.packageManager
        pm.getApplicationLabel(pm.getApplicationInfo(pkg, 0)).toString()
    }.getOrDefault(pkg)
}