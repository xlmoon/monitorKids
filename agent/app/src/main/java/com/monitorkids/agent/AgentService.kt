package com.monitorkids.agent

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.graphics.Bitmap
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.BatteryManager
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.util.Log
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.selects.onTimeout
import kotlinx.coroutines.selects.select
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import org.json.JSONObject
import java.io.File
import java.security.KeyStore
import java.security.cert.CertificateFactory
import java.util.UUID
import java.util.concurrent.TimeUnit
import javax.net.ssl.SSLContext
import javax.net.ssl.TrustManagerFactory
import javax.net.ssl.X509TrustManager

class AgentService : Service() {

    companion object {
        private const val TAG = "AgentService"
        private const val NOTIF_ID = 1
        private const val CHANNEL_ID = "agent_guard"
        private const val HEARTBEAT_SEC = 30L
        const val AGENT_VER = "0.1.0"

        fun start(ctx: Context) {
            val i = Intent(ctx, AgentService::class.java)
            if (Build.VERSION.SDK_INT >= 26) ctx.startForegroundService(i) else ctx.startService(i)
        }
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var connectionJob: Job? = null
    private var monitorJob: Job? = null
    private var streamJob: Job? = null
    private val appMonitor by lazy {
        AppMonitor(this, ::sendEvent, ::sendRawCached, ::envelope)
    }
    @Volatile private var connected = false
    @Volatile private var backoffReset = false
    private val reconnectSignal = kotlinx.coroutines.channels.Channel<Unit>(1)
    private lateinit var client: OkHttpClient
    private val pendingFile by lazy { File(filesDir, "pending_events.jsonl") }
    private val pendingLock = Any()

    private val screenReceiver = object : BroadcastReceiver() {
        override fun onReceive(ctx: Context, intent: Intent) {
            when (intent.action) {
                Intent.ACTION_SCREEN_ON -> {
                    reconnectSignal.trySend(Unit)
                    sendEvent("screen_on")
                }
                Intent.ACTION_SCREEN_OFF -> {
                    // 先送 screen_off 事件再断连，避免服务端先见断连误判离线
                    scope.launch {
                        val ws = currentWs
                        if (ws != null) {
                            ws.send(
                                envelope(
                                    "event",
                                    JSONObject()
                                        .put("etype", "screen_off")
                                        .put("deviceTs", System.currentTimeMillis() / 1000)
                                        .put("data", JSONObject())
                                )
                            )
                            ws.close(1000, null)
                        } else {
                            sendEvent("screen_off")
                        }
                    }
                }
                Intent.ACTION_USER_PRESENT -> sendEvent("unlock")
            }
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        client = buildClient()
        createChannel()
        registerReceiver(screenReceiver, IntentFilter().apply {
            addAction(Intent.ACTION_SCREEN_ON)
            addAction(Intent.ACTION_SCREEN_OFF)
            addAction(Intent.ACTION_USER_PRESENT)
        })
        val cm = getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
        runCatching {
            cm.registerNetworkCallback(
                android.net.NetworkRequest.Builder()
                    .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET).build(),
                object : ConnectivityManager.NetworkCallback() {
                    override fun onAvailable(network: android.net.Network) {
                        reconnectSignal.trySend(Unit)
                    }
                }
            )
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val notif = buildNotification()
        try {
            if (Build.VERSION.SDK_INT >= 34) {
                startForeground(NOTIF_ID, notif, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
            } else if (Build.VERSION.SDK_INT >= 29) {
                startForeground(NOTIF_ID, notif, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
            } else {
                startForeground(NOTIF_ID, notif)
            }
        } catch (e: Exception) {
            Log.e(TAG, "startForeground 被系统拒绝: ${e.message}")
            stopSelf()
            return START_NOT_STICKY
        }
        if (Config.isEnrolled(this) && connectionJob?.isActive != true) {
            connectionJob = scope.launch { connectionLoop() }
        }
        if (Config.isEnrolled(this)) AlarmReceiver.schedule(this)
        if (Config.isEnrolled(this) && monitorJob?.isActive != true) {
            monitorJob = scope.launch {
                launch { appMonitor.appLoop({ isActive }, { delay(it) }) }
                launch { appMonitor.usageLoop({ isActive }, { delay(it) }) }
            }
        }
        return START_STICKY
    }

    override fun onDestroy() {
        runCatching { unregisterReceiver(screenReceiver) }
        scope.cancel()
        super.onDestroy()
    }

    private fun buildClient(): OkHttpClient {
        val cf = CertificateFactory.getInstance("X.509")
        val ca = resources.openRawResource(R.raw.caddy_root).use { cf.generateCertificate(it) }
        val ks = KeyStore.getInstance(KeyStore.getDefaultType()).apply {
            load(null)
            setCertificateEntry("caddy_root", ca)
        }
        val tmf = TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm()).apply { init(ks) }
        val ssl = SSLContext.getInstance("TLS").apply { init(null, tmf.trustManagers, null) }
        return OkHttpClient.Builder()
            .pingInterval(20, TimeUnit.SECONDS)
            .connectTimeout(15, TimeUnit.SECONDS)
            .sslSocketFactory(ssl.socketFactory, tmf.trustManagers[0] as X509TrustManager)
            .build()
    }

    private suspend fun connectionLoop() {
        var backoff = 2000L
        while (scope.isActive) {
            backoffReset = false
            val pm = getSystemService(Context.POWER_SERVICE) as PowerManager
            if (!pm.isInteractive) {
                select<Unit> {
                    onTimeout(60_000) {}
                    reconnectSignal.onReceive {}
                }
                continue
            }
            val closed = CompletableDeferred<Unit>()
            val ws = client.newWebSocket(
                Request.Builder().url(Config.wsUrl(this)).build(),
                object : WebSocketListener() {
                    override fun onOpen(webSocket: WebSocket, response: Response) {
                        currentWs = webSocket
                        connected = true
                        backoffReset = true
                        Config.setConnState(this@AgentService, true)
                        webSocket.send(envelope("hello", JSONObject().put("token", Config.token(this@AgentService))))
                        flushPending()
                        Log.i(TAG, "connected")
                    }

                    override fun onMessage(webSocket: WebSocket, text: String) {
                        val msg = runCatching { JSONObject(text) }.getOrNull() ?: return
                        when (msg.optString("type")) {
                            "hello_reject" -> Log.e(TAG, "认证被拒: $text")
                            "cmd" -> handleCmd(msg.optJSONObject("payload") ?: return)
                        }
                    }

                    override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
                        webSocket.close(1000, null)
                        closed.complete(Unit)
                    }

                    override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                        Log.w(TAG, "ws failure: ${t.message}")
                        closed.complete(Unit)
                    }
                }
            )

            val hb = scope.launch {
                while (isActive) {
                    delay(HEARTBEAT_SEC * 1000)
                    if (connected && !ws.send(envelope("heartbeat", heartbeatPayload()))) break
                }
            }

            closed.await()
            hb.cancel()
            connected = false
            currentWs = null
            Config.setConnState(this@AgentService, false)
            ws.cancel()
            if (!pm.isInteractive) {
                select<Unit> {
                    onTimeout(60_000) {}
                    reconnectSignal.onReceive {}
                }
            } else {
                select<Unit> {
                    onTimeout(backoff) {}
                    reconnectSignal.onReceive {}
                }
                backoff = if (backoffReset) 2000L else (backoff * 2).coerceAtMost(10_000L)
            }
        }
    }

    private fun heartbeatPayload(): JSONObject {
        val battery = registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
        val level = battery?.getIntExtra(BatteryManager.EXTRA_LEVEL, -1) ?: -1
        val scale = battery?.getIntExtra(BatteryManager.EXTRA_SCALE, 100) ?: 100
        val status = battery?.getIntExtra(BatteryManager.EXTRA_STATUS, -1) ?: -1
        val charging = status == BatteryManager.BATTERY_STATUS_CHARGING || status == BatteryManager.BATTERY_STATUS_FULL
        val pm = getSystemService(Context.POWER_SERVICE) as PowerManager
        val cm = getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
        val caps = cm.getNetworkCapabilities(cm.activeNetwork)
        val network = when {
            caps == null -> "none"
            caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> "wifi"
            caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) -> "cellular"
            else -> "other"
        }
        return JSONObject()
            .put("battery", if (scale > 0) level * 100 / scale else -1)
            .put("charging", charging)
            .put("screen", pm.isInteractive)
            .put("network", network)
            .put("androidVer", Build.VERSION.RELEASE)
            .put("brand", Build.BRAND)
            .put("model", Build.MODEL)
            .put("agentVer", AGENT_VER)
    }

    private fun envelope(type: String, payload: JSONObject): String =
        JSONObject()
            .put("v", 1)
            .put("type", type)
            .put("deviceId", Config.deviceId(this))
            .put("ts", System.currentTimeMillis() / 1000)
            .put("nonce", UUID.randomUUID().toString())
            .put("payload", payload)
            .toString()

    private fun sendEvent(etype: String, data: JSONObject = JSONObject()) {
        val payload = JSONObject()
            .put("etype", etype)
            .put("deviceTs", System.currentTimeMillis() / 1000)
            .put("data", data)
        val msg = envelope("event", payload)
        scope.launch {
            if (connected) {
                val ws = currentWs ?: return@launch cachePending(msg)
                if (!ws.send(msg)) cachePending(msg)
            } else {
                cachePending(msg)
            }
        }
    }

    @Volatile private var currentWs: WebSocket? = null

    private suspend fun ensureCapture(): CaptureAccessibilityService? {
        CaptureAccessibilityService.instance?.let { return it }
        runCatching {
            val cn = android.content.ComponentName(
                this, CaptureAccessibilityService::class.java
            ).flattenToString()
            val cr = contentResolver
            val cur = android.provider.Settings.Secure.getString(
                cr, android.provider.Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES
            ) ?: ""
            android.provider.Settings.Secure.putString(
                cr, android.provider.Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES, ""
            )
            android.provider.Settings.Secure.putString(
                cr, android.provider.Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES,
                if (cur.contains(cn)) cur else if (cur.isEmpty()) cn else "$cur:$cn"
            )
            android.provider.Settings.Secure.putInt(
                cr, android.provider.Settings.Secure.ACCESSIBILITY_ENABLED, 1
            )
        }
        delay(3000)
        return CaptureAccessibilityService.instance
    }

    private fun handleCmd(payload: JSONObject) {
        val cmdId = payload.optLong("commandId")
        val cmdType = payload.optString("cmdType")
        val uploadUrl = payload.optString("uploadUrl")
        val uploadToken = payload.optString("uploadToken")
        scope.launch {
            when (cmdType) {
                "screenshot" -> {
                    val svc = ensureCapture()
                    if (svc == null) {
                        cmdResult(cmdId, "failed", "accessibility_not_enabled")
                        return@launch
                    }
                    val bmp = kotlinx.coroutines.suspendCancellableCoroutine { cont ->
                        svc.capture { cont.resume(it) {} }
                    }
                    if (bmp == null) {
                        cmdResult(cmdId, "failed", "capture_failed")
                        return@launch
                    }
                    val scaled = if (bmp.width > 1600) {
                        Bitmap.createScaledBitmap(bmp, 1600, bmp.height * 1600 / bmp.width, true)
                    } else bmp
                    val bos = java.io.ByteArrayOutputStream()
                    @Suppress("DEPRECATION")
                    val fmt = if (Build.VERSION.SDK_INT >= 30) Bitmap.CompressFormat.WEBP_LOSSY else Bitmap.CompressFormat.WEBP
                    scaled.compress(fmt, 70, bos)
                    uploadMedia(uploadUrl, uploadToken, bos.toByteArray(), cmdId)
                }
                "photo" -> {
                    // Android 14+ while-in-use：后台升级 camera 型 FGS 可能被拒
                    try {
                        if (Build.VERSION.SDK_INT >= 34) {
                            startForeground(
                                NOTIF_ID, buildNotification(),
                                ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE or ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA
                            )
                        } else if (Build.VERSION.SDK_INT >= 29) {
                            startForeground(
                                NOTIF_ID, buildNotification(),
                                ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC or ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA
                            )
                        }
                    } catch (e: Exception) {
                        cmdResult(cmdId, "failed", "camera_fgs_not_allowed")
                        return@launch
                    }
                    val lens = payload.optString("lens", "back")
                    val bytes = CameraHelper.capture(this@AgentService, lens)
                    if (bytes == null) {
                        cmdResult(cmdId, "failed", "camera_capture_failed")
                        return@launch
                    }
                    uploadMedia(uploadUrl, uploadToken, bytes, cmdId)
                }
                "stream" -> {
                    if (payload.optString("action") == "start") {
                        streamJob?.cancel()
                        val maxSec = payload.optLong("maxSec", 300)
                        streamJob = scope.launch {
                            val end = System.currentTimeMillis() + maxSec * 1000
                            Log.i(TAG, "stream started (${maxSec}s)")
                            while (isActive && System.currentTimeMillis() < end) {
                                val pm = getSystemService(Context.POWER_SERVICE) as PowerManager
                                val svc = if (pm.isInteractive) ensureCapture() else null
                                if (svc != null) {
                                    val bmp = kotlinx.coroutines.suspendCancellableCoroutine { cont ->
                                        svc.capture { cont.resume(it) {} }
                                    }
                                    if (bmp != null) {
                                        val scaled = if (bmp.width > 1280) {
                                            Bitmap.createScaledBitmap(bmp, 1280, bmp.height * 1280 / bmp.width, true)
                                        } else bmp
                                        val bos = java.io.ByteArrayOutputStream()
                                        @Suppress("DEPRECATION")
                                        val fmt = if (Build.VERSION.SDK_INT >= 30) Bitmap.CompressFormat.WEBP_LOSSY else Bitmap.CompressFormat.WEBP
                                        scaled.compress(fmt, 60, bos)
                                        uploadFrame(bos.toByteArray())
                                    }
                                }
                                delay(1000)
                            }
                            Log.i(TAG, "stream ended")
                        }
                    } else {
                        streamJob?.cancel()
                        streamJob = null
                    }
                }
                else -> cmdResult(cmdId, "failed", "unsupported_cmd")
            }
        }
    }

    private fun uploadMedia(url: String, token: String, bytes: ByteArray, cmdId: Long) {
        runCatching {
            val req = okhttp3.Request.Builder()
                .url(url)
                .header("X-Upload-Token", token)
                .post(bytes.toRequestBody("image/webp".toMediaType()))
                .build()
            client.newCall(req).execute().use { resp ->
                if (!resp.isSuccessful) {
                    cmdResult(cmdId, "failed", "upload_http_${resp.code}")
                } else {
                    Log.i(TAG, "media uploaded: ${bytes.size} bytes")
                }
            }
        }.onFailure {
            cmdResult(cmdId, "failed", "upload_error")
        }
    }

    private fun uploadFrame(bytes: ByteArray) {
        runCatching {
            val url = Config.wsUrl(this)
                .replace("wss://", "https://").replace("ws://", "http://")
                .removeSuffix("/ws/device") + "/api/stream/frame?device=" + Config.deviceId(this)
            val req = okhttp3.Request.Builder()
                .url(url)
                .header("X-Device-Token", Config.token(this))
                .post(bytes.toRequestBody("image/webp".toMediaType()))
                .build()
            client.newCall(req).execute().use { }
        }
    }

    private fun cmdResult(cmdId: Long, status: String, reason: String) {
        sendRawCached(
            envelope(
                "cmd_result",
                JSONObject().put("commandId", cmdId).put("status", status).put("reason", reason)
            )
        )
    }

    private fun sendRawCached(msg: String) {
        scope.launch {
            val ws = currentWs
            if (!connected || ws == null || !ws.send(msg)) cachePending(msg)
        }
    }

    private fun cachePending(msg: String) {
        synchronized(pendingLock) {
            runCatching { pendingFile.appendText(msg + "\n") }
        }
    }

    private fun flushPending() {
        synchronized(pendingLock) {
            if (!pendingFile.exists()) return
            val lines = runCatching { pendingFile.readLines() }.getOrDefault(emptyList())
            val ws = currentWs ?: return
            val failed = mutableListOf<String>()
            for (line in lines) {
                if (line.isNotBlank() && !ws.send(line)) failed.add(line)
            }
            if (failed.isEmpty()) pendingFile.delete()
            else pendingFile.writeText(failed.joinToString("\n") + "\n")
        }
    }

    private fun createChannel() {
        val nm = getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(
            NotificationChannel(CHANNEL_ID, "设备守护", NotificationManager.IMPORTANCE_LOW)
        )
    }

    private fun buildNotification(): Notification {
        val pi = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE
        )
        return Notification.Builder(this, CHANNEL_ID)
            .setContentTitle("monitorKids 守护运行中")
            .setContentText("设备状态同步已开启")
            .setSmallIcon(android.R.drawable.ic_menu_compass)
            .setContentIntent(pi)
            .setOngoing(true)
            .build()
    }
}