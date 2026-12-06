package com.monitorkids.agent

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageFormat
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.media.ImageReader
import android.os.Handler
import android.os.HandlerThread
import android.util.Log
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withTimeoutOrNull
import java.io.ByteArrayOutputStream

object CameraHelper {
    private const val TAG = "CameraHelper"

    @SuppressLint("MissingPermission")
    suspend fun capture(ctx: Context, lens: String): ByteArray? = withTimeoutOrNull(15_000) {
        suspendCancellableCoroutine { cont ->
            val cm = ctx.getSystemService(Context.CAMERA_SERVICE) as CameraManager
            val wanted = if (lens == "front") CameraCharacteristics.LENS_FACING_FRONT
            else CameraCharacteristics.LENS_FACING_BACK
            val cameraId = cm.cameraIdList.firstOrNull {
                cm.getCameraCharacteristics(it).get(CameraCharacteristics.LENS_FACING) == wanted
            } ?: cm.cameraIdList.firstOrNull()
            if (cameraId == null) {
                cont.resume(null) {}
                return@suspendCancellableCoroutine
            }

            val thread = HandlerThread("mk-camera").apply { start() }
            val handler = Handler(thread.looper)
            val reader = ImageReader.newInstance(1280, 960, ImageFormat.JPEG, 2)
            var session: CameraCaptureSession? = null
            var device: CameraDevice? = null

            fun cleanup() {
                runCatching { session?.close() }
                runCatching { device?.close() }
                runCatching { reader.close() }
                thread.quitSafely()
            }

            reader.setOnImageAvailableListener({ r ->
                val img = r.acquireLatestImage() ?: return@setOnImageAvailableListener
                val buf = img.planes[0].buffer
                val jpeg = ByteArray(buf.remaining()).also { buf.get(it) }
                img.close()
                val bmp = BitmapFactory.decodeByteArray(jpeg, 0, jpeg.size)
                val out = ByteArrayOutputStream()
                if (bmp != null) {
                    @Suppress("DEPRECATION")
                    val fmt = if (android.os.Build.VERSION.SDK_INT >= 30) Bitmap.CompressFormat.WEBP_LOSSY else Bitmap.CompressFormat.WEBP
                    bmp.compress(fmt, 75, out)
                }
                cleanup()
                if (cont.isActive) cont.resume(if (out.size() > 0) out.toByteArray() else null) {}
            }, handler)

            cm.openCamera(cameraId, object : CameraDevice.StateCallback() {
                override fun onOpened(camera: CameraDevice) {
                    device = camera
                    runCatching {
                        @Suppress("DEPRECATION")
                        camera.createCaptureSession(
                            listOf(reader.surface),
                            object : CameraCaptureSession.StateCallback() {
                                override fun onConfigured(s: CameraCaptureSession) {
                                    session = s
                                    val req = camera.createCaptureRequest(CameraDevice.TEMPLATE_STILL_CAPTURE).apply {
                                        addTarget(reader.surface)
                                        set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE)
                                    }.build()
                                    s.capture(req, null, handler)
                                }

                                override fun onConfigureFailed(s: CameraCaptureSession) {
                                    Log.w(TAG, "session configure failed")
                                    cleanup()
                                    if (cont.isActive) cont.resume(null) {}
                                }
                            },
                            handler
                        )
                    }.onFailure {
                        cleanup()
                        if (cont.isActive) cont.resume(null) {}
                    }
                }

                override fun onDisconnected(camera: CameraDevice) {
                    cleanup()
                    if (cont.isActive) cont.resume(null) {}
                }

                override fun onError(camera: CameraDevice, error: Int) {
                    Log.w(TAG, "camera error: $error")
                    cleanup()
                    if (cont.isActive) cont.resume(null) {}
                }
            }, handler)

            cont.invokeOnCancellation { cleanup() }
        }
    }
}