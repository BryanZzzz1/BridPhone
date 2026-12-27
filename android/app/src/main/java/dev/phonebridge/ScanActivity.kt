package dev.phonebridge

import android.Manifest
import android.annotation.SuppressLint
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.os.Bundle
import android.util.Size
import android.view.Gravity
import android.view.MotionEvent
import android.view.ScaleGestureDetector
import android.view.View
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.SeekBar
import android.widget.TextView
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.camera.core.Camera
import androidx.camera.core.CameraSelector
import androidx.camera.core.FocusMeteringAction
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.ReaderException
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/** Escáner de QR con enfoque continuo, enfoque al tocar, zoom y linterna. */
class ScanActivity : ComponentActivity() {
    companion object {
        const val RESULT = "qr"
    }

    private lateinit var preview: PreviewView
    private var camera: Camera? = null
    private var torch = false
    @Volatile private var done = false
    private val analyzer = Executors.newSingleThreadExecutor()

    /** Oscurece todo salvo el recuadro donde conviene poner el QR. */
    private inner class Frame : View(this) {
        private val shade = Paint().apply { color = Color.argb(150, 0, 0, 0) }
        private val edge = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = ACCENT
            style = Paint.Style.STROKE
            strokeWidth = dp(4).toFloat()
        }

        override fun onDraw(canvas: Canvas) {
            val side = minOf(width, height) * 0.72f
            val box = RectF((width - side) / 2, (height - side) / 2, (width + side) / 2, (height + side) / 2)
            val radius = dp(22).toFloat()
            val outside = Path().apply {
                addRect(0f, 0f, width.toFloat(), height.toFloat(), Path.Direction.CW)
                addRoundRect(box, radius, radius, Path.Direction.CCW)
            }
            canvas.drawPath(outside, shade)
            canvas.drawRoundRect(box, radius, radius, edge)
        }
    }

    private fun button(value: String, action: (Button) -> Unit) = Button(this).apply {
        text = value
        isAllCaps = false
        stateListAnimator = null
        setTextColor(Color.WHITE)
        background = glass(14, 40)
        setOnClickListener { action(this) }
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        preview = PreviewView(this)
        val zoom = SeekBar(this).apply {
            max = 100
            contentDescription = "Zoom"
            setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
                override fun onProgressChanged(bar: SeekBar, value: Int, fromUser: Boolean) {
                    if (fromUser) camera?.cameraControl?.setLinearZoom(value / 100f)
                }

                override fun onStartTrackingTouch(bar: SeekBar) {}
                override fun onStopTrackingTouch(bar: SeekBar) {}
            })
        }
        val controls = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(24), dp(12), dp(24), dp(24))
            addView(TextView(context).apply {
                text = "Toca la imagen para enfocar · usa el zoom si el QR se ve pequeño"
                textSize = 15f
                setTextColor(Color.WHITE)
                gravity = Gravity.CENTER
            })
            addView(zoom, LinearLayout.LayoutParams(-1, dp(48)))
            val row = LinearLayout(context)
            row.addView(button("Linterna") {
                torch = !torch
                camera?.cameraControl?.enableTorch(torch)
                it.text = if (torch) "Apagar linterna" else "Linterna"
            }, LinearLayout.LayoutParams(0, -2, 1f))
            row.addView(button("Cancelar") { finish() }, LinearLayout.LayoutParams(0, -2, 1f).apply {
                marginStart = dp(12)
            })
            addView(row)
        }
        setContentView(FrameLayout(this).apply {
            setBackgroundColor(Color.BLACK)
            fitsSystemWindows = true
            addView(preview)
            addView(Frame())
            addView(controls, FrameLayout.LayoutParams(-1, -2, Gravity.BOTTOM))
        })

        // Pellizco para zoom y toque para fijar el enfoque.
        val pinch = ScaleGestureDetector(this, object : ScaleGestureDetector.SimpleOnScaleGestureListener() {
            override fun onScale(detector: ScaleGestureDetector): Boolean {
                val state = camera?.cameraInfo?.zoomState?.value ?: return true
                camera?.cameraControl?.setZoomRatio(state.zoomRatio * detector.scaleFactor)
                return true
            }
        })
        preview.setOnTouchListener { _, event ->
            pinch.onTouchEvent(event)
            if (event.actionMasked == MotionEvent.ACTION_UP && event.eventTime - event.downTime < 250) {
                focus(event.x, event.y)
            }
            true
        }

        if (checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) {
            start()
        } else {
            requestPermissions(arrayOf(Manifest.permission.CAMERA), 1)
        }
    }

    @Deprecated("Deprecated in Java")
    @Suppress("DEPRECATION")
    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (grantResults.firstOrNull() == PackageManager.PERMISSION_GRANTED) {
            start()
        } else {
            Toast.makeText(this, "Sin permiso de cámara no se puede escanear", Toast.LENGTH_LONG).show()
            finish()
        }
    }

    private fun focus(x: Float, y: Float) {
        val point = preview.meteringPointFactory.createPoint(x, y)
        val action = FocusMeteringAction.Builder(point).setAutoCancelDuration(4, TimeUnit.SECONDS).build()
        camera?.cameraControl?.startFocusAndMetering(action)
    }

    @Suppress("DEPRECATION")
    private fun start() {
        val future = ProcessCameraProvider.getInstance(this)
        future.addListener({
            try {
                val provider = future.get()
                val view = Preview.Builder().build().also { it.setSurfaceProvider(preview.surfaceProvider) }
                val analysis = ImageAnalysis.Builder()
                    .setTargetResolution(Size(1080, 1920))
                    .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                    .build()
                analysis.setAnalyzer(analyzer, ::decode)
                provider.unbindAll()
                camera = provider.bindToLifecycle(this, CameraSelector.DEFAULT_BACK_CAMERA, view, analysis)
                preview.post { focus(preview.width / 2f, preview.height / 2f) }
            } catch (e: Exception) {
                Toast.makeText(this, "No se pudo abrir la cámara: ${e.message}", Toast.LENGTH_LONG).show()
                finish()
            }
        }, mainExecutor)
    }

    private fun decode(image: ImageProxy) {
        image.use {
            if (done) return
            val plane = it.planes[0] // luminancia
            val bytes = ByteArray(plane.buffer.remaining()).also { b -> plane.buffer.get(b) }
            val source = PlanarYUVLuminanceSource(
                bytes, plane.rowStride, it.height, 0, 0, it.width, it.height, false
            )
            val hints = mapOf(
                DecodeHintType.TRY_HARDER to true,
                DecodeHintType.POSSIBLE_FORMATS to listOf(BarcodeFormat.QR_CODE),
            )
            val text = try {
                QRCodeReader().decode(BinaryBitmap(HybridBinarizer(source)), hints).text
            } catch (e: ReaderException) {
                return
            }
            if (!text.startsWith("PB|")) return
            done = true
            runOnUiThread {
                setResult(RESULT_OK, Intent().putExtra(RESULT, text))
                finish()
            }
        }
    }

    override fun onDestroy() {
        analyzer.shutdown()
        super.onDestroy()
    }
}
