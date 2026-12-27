package dev.phonebridge

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.ColorFilter
import android.graphics.Paint
import android.graphics.PixelFormat
import android.graphics.RadialGradient
import android.graphics.Shader
import android.graphics.drawable.Drawable
import android.graphics.drawable.GradientDrawable
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import kotlin.math.abs

val ACCENT = Color.rgb(94, 234, 212)
val TEXT = Color.rgb(237, 240, 247)
val MUTED = Color.rgb(148, 156, 178)
val NIGHT = Color.rgb(12, 14, 23)

fun Context.dp(v: Int) = (v * resources.displayMetrics.density).toInt()

fun tint(color: Int, alpha: Int) = Color.argb(alpha, Color.red(color), Color.green(color), Color.blue(color))

fun Context.shape(fill: Int, radius: Int, border: Int = 0) = GradientDrawable().apply {
    setColor(fill)
    if (border != 0) setStroke(dp(1), border)
    cornerRadius = dp(radius).toFloat()
}

fun Context.glass(radius: Int = 20, alpha: Int = 12, border: Int = Color.argb(26, 255, 255, 255)) =
    shape(Color.argb(alpha, 255, 255, 255), radius, border)

/** Fondo oscuro con dos luces tenues. */
class Glow : Drawable() {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)

    override fun draw(canvas: Canvas) {
        val w = bounds.width().toFloat()
        val h = bounds.height().toFloat()
        canvas.drawColor(NIGHT)
        light(canvas, w, 0f, 1.2f * w, Color.argb(75, 79, 70, 229))
        light(canvas, 0f, h, 1.1f * w, Color.argb(60, 13, 148, 136))
    }

    private fun light(canvas: Canvas, x: Float, y: Float, r: Float, color: Int) {
        paint.shader = RadialGradient(x, y, r, color, color and 0x00ffffff, Shader.TileMode.CLAMP)
        canvas.drawCircle(x, y, r, paint)
    }

    override fun setAlpha(alpha: Int) {}
    override fun setColorFilter(filter: ColorFilter?) {}

    @Suppress("OVERRIDE_DEPRECATION")
    override fun getOpacity() = PixelFormat.OPAQUE
}

/** Superficie de touchpad: un dedo mueve o hace clic; dos, clic derecho o desplazamiento. */
@SuppressLint("ViewConstructor")
class TouchpadView(context: Context, private val send: (String) -> Unit) : View(context) {
    private val slop = ViewConfiguration.get(context).scaledTouchSlop
    private var lastX = 0f
    private var lastY = 0f
    private var travel = 0f
    private var fingers = 0
    private var started = 0L
    private var restX = 0f
    private var restY = 0f
    private var scroll = 0f

    init {
        background = context.glass(24, 10)
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(e: MotionEvent): Boolean {
        val x = (0 until e.pointerCount).map { e.getX(it) }.average().toFloat()
        val y = (0 until e.pointerCount).map { e.getY(it) }.average().toFloat()
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                parent.requestDisallowInterceptTouchEvent(true)
                travel = 0f
                fingers = 1
                scroll = 0f
                restX = 0f
                restY = 0f
                started = e.eventTime
            }
            MotionEvent.ACTION_POINTER_DOWN -> fingers = maxOf(fingers, e.pointerCount)
            MotionEvent.ACTION_MOVE -> {
                val dx = x - lastX
                val dy = y - lastY
                travel += abs(dx) + abs(dy)
                if (e.pointerCount >= 2) {
                    scroll += dy / context.dp(24)
                    val steps = scroll.toInt()
                    if (steps != 0) {
                        send("S $steps")
                        scroll -= steps
                    }
                } else if (fingers == 1) {
                    // Aceleración suave: los movimientos rápidos recorren más.
                    val speed = 1f + minOf((abs(dx) + abs(dy)) / context.dp(12), 2f)
                    restX += dx * speed * 0.6f
                    restY += dy * speed * 0.6f
                    val mx = restX.toInt()
                    val my = restY.toInt()
                    if (mx != 0 || my != 0) {
                        send("M $mx $my")
                        restX -= mx
                        restY -= my
                    }
                }
            }
            MotionEvent.ACTION_UP -> if (travel < slop * fingers && e.eventTime - started < 300) {
                val button = if (fingers >= 2) "r" else "l"
                send("B $button 1")
                send("B $button 0")
            }
        }
        // Al cambiar el número de dedos, el centro salta: se toma como nuevo punto de partida.
        if (e.actionMasked == MotionEvent.ACTION_POINTER_UP) {
            val rest = (0 until e.pointerCount).filter { it != e.actionIndex }
            lastX = rest.map { e.getX(it) }.average().toFloat()
            lastY = rest.map { e.getY(it) }.average().toFloat()
        } else {
            lastX = x
            lastY = y
        }
        return true
    }
}
