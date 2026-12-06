package com.monitorkids.agent

import android.content.Context

object Config {
    private const val PREFS = "agent_config"
    const val DEFAULT_WS_URL = ""

    private fun prefs(ctx: Context) = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    fun isEnrolled(ctx: Context) = prefs(ctx).getBoolean("enrolled", false)

    fun enroll(ctx: Context, wsUrl: String, deviceId: String, token: String) {
        prefs(ctx).edit()
            .putBoolean("enrolled", true)
            .putString("ws_url", wsUrl)
            .putString("device_id", deviceId)
            .putString("token", token)
            .apply()
    }

    fun wsUrl(ctx: Context) = prefs(ctx).getString("ws_url", DEFAULT_WS_URL)!!
    fun deviceId(ctx: Context) = prefs(ctx).getString("device_id", "")!!
    fun token(ctx: Context) = prefs(ctx).getString("token", "")!!

    fun setConnState(ctx: Context, connected: Boolean) {
        prefs(ctx).edit()
            .putBoolean("connected", connected)
            .putLong("state_ts", System.currentTimeMillis())
            .apply()
    }

    fun connected(ctx: Context) = prefs(ctx).getBoolean("connected", false)
    fun stateTs(ctx: Context) = prefs(ctx).getLong("state_ts", 0)
}