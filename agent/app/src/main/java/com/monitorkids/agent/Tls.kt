package com.monitorkids.agent

import android.content.Context
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONObject
import java.security.KeyStore
import java.security.cert.CertificateFactory
import java.util.concurrent.TimeUnit
import javax.net.ssl.SSLContext
import javax.net.ssl.TrustManagerFactory
import javax.net.ssl.X509TrustManager

object Tls {
    fun buildClient(ctx: Context): OkHttpClient {
        val cf = CertificateFactory.getInstance("X.509")
        val ca = ctx.resources.openRawResource(R.raw.caddy_root).use { cf.generateCertificate(it) }
        val ks = KeyStore.getInstance(KeyStore.getDefaultType()).apply {
            load(null)
            setCertificateEntry("caddy_root", ca)
        }
        val tmf = TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm()).apply { init(ks) }
        val ssl = SSLContext.getInstance("TLS").apply { init(null, tmf.trustManagers, null) }
        return OkHttpClient.Builder()
            .pingInterval(20, TimeUnit.SECONDS)
            .connectTimeout(15, TimeUnit.SECONDS)
            .callTimeout(20, TimeUnit.SECONDS)
            .sslSocketFactory(ssl.socketFactory, tmf.trustManagers[0] as X509TrustManager)
            .build()
    }

    fun baseUrl(ctx: Context): String = Config.wsUrl(ctx)
        .replace("wss://", "https://").replace("ws://", "http://")
        .removeSuffix("/ws/device")
}

class AlivePing {
    companion object {
        fun send(ctx: Context) {
            if (!Config.isEnrolled(ctx)) return
            runCatching {
                val battery = ctx.registerReceiver(
                    null,
                    android.content.IntentFilter(android.content.Intent.ACTION_BATTERY_CHANGED)
                )
                val level = battery?.getIntExtra(android.os.BatteryManager.EXTRA_LEVEL, -1) ?: -1
                val scale = battery?.getIntExtra(android.os.BatteryManager.EXTRA_SCALE, 100) ?: 100
                val pm = ctx.getSystemService(Context.POWER_SERVICE) as android.os.PowerManager
                val body = JSONObject()
                    .put("battery", if (scale > 0) level * 100 / scale else -1)
                    .put("screen", pm.isInteractive)
                    .put("agentVer", AgentService.AGENT_VER)
                    .toString()
                val req = Request.Builder()
                    .url(Tls.baseUrl(ctx) + "/api/alive")
                    .header("X-Device-Token", Config.token(ctx))
                    .post(body.toRequestBody("application/json".toMediaType()))
                    .build()
                Tls.buildClient(ctx).newCall(req).execute().close()
            }
        }
    }
}