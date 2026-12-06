package com.monitorkids.agent

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.widget.Button
import android.widget.EditText
import android.widget.TextView
import androidx.appcompat.app.AppCompatActivity
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat

class MainActivity : AppCompatActivity() {

    private val handler = Handler(Looper.getMainLooper())
    private val refresh = object : Runnable {
        override fun run() {
            updateStatus()
            handler.postDelayed(this, 3000)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.activity_main)

        findViewById<EditText>(R.id.ws_url).setText(Config.wsUrl(this))

        findViewById<Button>(R.id.btn_enroll).setOnClickListener {
            val url = findViewById<EditText>(R.id.ws_url).text.toString().trim()
            val id = findViewById<EditText>(R.id.device_id).text.toString().trim()
            val token = findViewById<EditText>(R.id.token).text.toString().trim()
            if (url.isEmpty() || id.isEmpty() || token.isEmpty()) return@setOnClickListener
            Config.enroll(this, url, id, token)
            requestNotifPermission()
            AgentService.start(this)
            WatchdogJobService.schedule(this)
            AlarmReceiver.schedule(this)
            updateStatus()
        }

        findViewById<Button>(R.id.btn_battery).setOnClickListener {
            runCatching {
                startActivity(
                    Intent(
                        Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS,
                        Uri.parse("package:$packageName")
                    )
                )
            }
        }

        findViewById<Button>(R.id.btn_autostart).setOnClickListener {
            // 联想 ZUXOS：引导用户到应用设置手动开启自启动
            runCatching {
                startActivity(
                    Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:$packageName"))
                )
            }
        }

        if (Config.isEnrolled(this)) {
            requestNotifPermission()
            AgentService.start(this)
            WatchdogJobService.schedule(this)
            AlarmReceiver.schedule(this)
        }

        // adb 部署通道：am start --es device_id X --es token Y [--es ws_url Z]
        val extraId = intent.getStringExtra("device_id")
        val extraToken = intent.getStringExtra("token")
        if (!extraId.isNullOrEmpty() && !extraToken.isNullOrEmpty()) {
            val url = intent.getStringExtra("ws_url") ?: Config.DEFAULT_WS_URL
            Config.enroll(this, url, extraId, extraToken)
            requestNotifPermission()
            AgentService.start(this)
            WatchdogJobService.schedule(this)
            AlarmReceiver.schedule(this)
            updateStatus()
        }
    }

    override fun onResume() {
        super.onResume()
        handler.post(refresh)
    }

    override fun onPause() {
        handler.removeCallbacks(refresh)
        super.onPause()
    }

    private fun requestNotifPermission() {
        if (Build.VERSION.SDK_INT >= 33 &&
            ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            ActivityCompat.requestPermissions(this, arrayOf(Manifest.permission.POST_NOTIFICATIONS), 100)
        }
    }

    private fun updateStatus() {
        val status = findViewById<TextView>(R.id.status)
        val enrollGroup = findViewById<android.view.View>(R.id.enroll_group)
        if (!Config.isEnrolled(this)) {
            status.text = "未绑定：请填写控制台「绑定新设备」给出的信息"
            enrollGroup.visibility = android.view.View.VISIBLE
            return
        }
        enrollGroup.visibility = android.view.View.GONE
        val conn = Config.connected(this)
        val ts = Config.stateTs(this)
        val time = if (ts > 0) android.text.format.DateFormat.format("HH:mm:ss", ts) else "-"
        status.text = buildString {
            append("设备 ID：").append(Config.deviceId(this@MainActivity)).append('\n')
            append("连接状态：").append(if (conn) "已连接" else "未连接（自动重连中）").append('\n')
            append("状态更新时间：").append(time)
        }
    }
}