package dev.phonebridge

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.ImageFormat
import android.graphics.Rect
import android.graphics.YuvImage
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.media.AudioDeviceInfo
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.Image
import android.media.ImageReader
import android.media.MediaRecorder
import android.os.Handler
import android.os.HandlerThread
import android.util.Range
import java.io.ByteArrayOutputStream
import java.util.Locale
import kotlin.concurrent.thread
import kotlin.math.abs

/** Captura el micrófono del teléfono (no el del auricular, que degradaría el audio Bluetooth). */
class Microphone(private val context: Context, private val send: (ByteArray) -> Unit) {
    @Volatile private var running = true
    @Volatile var muted = false
    @Volatile var level = 0

    @SuppressLint("MissingPermission")
    private val worker = thread {
        val min = AudioRecord.getMinBufferSize(48000, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
        val record = AudioRecord(
            MediaRecorder.AudioSource.MIC, 48000, AudioFormat.CHANNEL_IN_MONO,
            AudioFormat.ENCODING_PCM_16BIT, maxOf(min, 3840)
        )
        val builtIn = context.getSystemService(AudioManager::class.java)
            .getDevices(AudioManager.GET_DEVICES_INPUTS)
            .firstOrNull { it.type == AudioDeviceInfo.TYPE_BUILTIN_MIC }
        record.preferredDevice = builtIn
        try {
            record.startRecording()
            val buffer = ByteArray(960) // 10 ms
            while (running) {
                val n = record.read(buffer, 0, buffer.size)
                if (n <= 0) break
                var peak = 0
                for (i in 0 until n - 1 step 2) {
                    val sample = (buffer[i].toInt() and 0xff) or (buffer[i + 1].toInt() shl 8)
                    peak = maxOf(peak, abs(sample))
                }
                level = if (muted) 0 else peak * 100 / 32768
                if (!muted) send(buffer.copyOf(n))
            }
        } finally {
            record.release()
        }
    }

    fun stop() {
        running = false
    }
}

/** Envía la cámara como imágenes JPEG. */
class Camera(
    private val context: Context,
    front: Boolean,
    hd: Boolean,
    private val send: (ByteArray) -> Unit,
    private val failed: (String) -> Unit,
) {
    private val thread = HandlerThread("camara").apply { start() }
    private val handler = Handler(thread.looper)
    private val width = if (hd) 1280 else 640
    private val height = if (hd) 720 else 480
    private val reader = ImageReader.newInstance(width, height, ImageFormat.YUV_420_888, 3)
    private var device: CameraDevice? = null
    @Volatile private var closed = false

    init {
        reader.setOnImageAvailableListener({ r ->
            val image = r.acquireLatestImage() ?: return@setOnImageAvailableListener
            image.use { send(jpeg(it)) }
        }, handler)
        try {
            open(front)
        } catch (e: Exception) {
            failed(e.message ?: "No se pudo abrir la cámara")
        }
    }

    @SuppressLint("MissingPermission")
    @Suppress("DEPRECATION")
    private fun open(front: Boolean) {
        val manager = context.getSystemService(CameraManager::class.java)
        val facing = if (front) CameraCharacteristics.LENS_FACING_FRONT else CameraCharacteristics.LENS_FACING_BACK
        val id = manager.cameraIdList.firstOrNull {
            manager.getCameraCharacteristics(it).get(CameraCharacteristics.LENS_FACING) == facing
        } ?: manager.cameraIdList.first()
        manager.openCamera(id, object : CameraDevice.StateCallback() {
            override fun onOpened(camera: CameraDevice) {
                if (closed) return camera.close()
                device = camera
                camera.createCaptureSession(listOf(reader.surface), object : CameraCaptureSession.StateCallback() {
                    override fun onConfigured(session: CameraCaptureSession) {
                        if (closed) return
                        val request = camera.createCaptureRequest(CameraDevice.TEMPLATE_RECORD).apply {
                            addTarget(reader.surface)
                            set(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, Range(30, 30))
                        }
                        runCatching { session.setRepeatingRequest(request.build(), null, handler) }
                            .onFailure { failed("La cámara no admite esta resolución") }
                    }

                    override fun onConfigureFailed(session: CameraCaptureSession) =
                        failed("La cámara no admite esta resolución")
                }, handler)
            }

            override fun onDisconnected(camera: CameraDevice) = camera.close()
            override fun onError(camera: CameraDevice, error: Int) {
                camera.close()
                failed("Error de cámara $error")
            }
        }, handler)
    }

    private fun jpeg(image: Image): ByteArray {
        val w = image.width
        val h = image.height
        val data = ByteArray(w * h * 3 / 2) // NV21: Y y luego V,U intercalados
        val y = image.planes[0]
        for (row in 0 until h) {
            y.buffer.position(row * y.rowStride)
            y.buffer.get(data, row * w, w)
        }
        val u = image.planes[1]
        val v = image.planes[2]
        var out = w * h
        for (row in 0 until h / 2) {
            for (col in 0 until w / 2) {
                data[out++] = v.buffer.get(row * v.rowStride + col * v.pixelStride)
                data[out++] = u.buffer.get(row * u.rowStride + col * u.pixelStride)
            }
        }
        val stream = ByteArrayOutputStream()
        YuvImage(data, ImageFormat.NV21, w, h, null).compressToJpeg(Rect(0, 0, w, h), 75, stream)
        return stream.toByteArray()
    }

    fun stop() {
        closed = true
        handler.post {
            device?.close()
            reader.close()
            thread.quitSafely()
        }
    }
}

/** Lee los sensores y manda un resumen diez veces por segundo. */
class Sensors(context: Context, private val send: (String) -> Unit) : SensorEventListener {
    private val manager = context.getSystemService(SensorManager::class.java)
    private val values = linkedMapOf<String, String>()
    private var last = 0L

    @Volatile var text = "Esperando lecturas..."

    init {
        listOf(
            Sensor.TYPE_ACCELEROMETER, Sensor.TYPE_GYROSCOPE,
            Sensor.TYPE_ROTATION_VECTOR, Sensor.TYPE_PROXIMITY,
        ).forEach { type ->
            manager.getDefaultSensor(type)?.let { manager.registerListener(this, it, SensorManager.SENSOR_DELAY_UI) }
        }
    }

    private fun three(v: FloatArray) = String.format(Locale.US, "%.2f %.2f %.2f", v[0], v[1], v[2])

    override fun onSensorChanged(event: SensorEvent) {
        when (event.sensor.type) {
            Sensor.TYPE_ACCELEROMETER -> values["Acelerómetro"] = three(event.values)
            Sensor.TYPE_GYROSCOPE -> values["Giroscopio"] = three(event.values)
            Sensor.TYPE_PROXIMITY -> values["Proximidad"] = String.format(Locale.US, "%.1f cm", event.values[0])
            Sensor.TYPE_ROTATION_VECTOR -> {
                val matrix = FloatArray(9)
                val angles = FloatArray(3)
                SensorManager.getRotationMatrixFromVector(matrix, event.values)
                SensorManager.getOrientation(matrix, angles)
                val degrees = angles.map { Math.toDegrees(it.toDouble()) }
                values["Brújula / orientación"] =
                    String.format(Locale.US, "%.0f° %.0f° %.0f°", degrees[0], degrees[1], degrees[2])
            }
        }
        val now = System.currentTimeMillis()
        if (now - last >= 100) {
            last = now
            val summary = values.entries.joinToString("|") { "${it.key}: ${it.value}" }
            text = summary.replace("|", "\n")
            send(summary)
        }
    }

    override fun onAccuracyChanged(sensor: Sensor?, accuracy: Int) {}

    fun stop() = manager.unregisterListener(this)
}
