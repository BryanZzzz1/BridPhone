package dev.phonebridge

import android.content.Context
import android.os.Build
import android.os.VibrationEffect
import android.os.Vibrator
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import kotlin.math.abs
import kotlin.math.roundToInt

/**
 * Lee un mando conectado al teléfono y envía su estado completo como
 * "G botones lx ly rx ry lt rt", con los botones y ejes de un mando XInput.
 */
class Gamepad(private val send: (String) -> Unit) {
    private var buttons = 0
    private var hat = 0
    private val sticks = IntArray(4) // lx ly rx ry, arriba positivo
    private val analog = IntArray(2) // gatillos analógicos
    private val digital = IntArray(2) // gatillos que solo avisan como botón
    private var last = ""

    companion object {
        private var shaking: Vibrator? = null

        private fun vibratorOf(context: Context): Vibrator {
            val pad = InputDevice.getDeviceIds().asSequence()
                .mapNotNull { InputDevice.getDevice(it) }
                .firstOrNull { !it.isVirtual && isPad(it) }
            @Suppress("DEPRECATION")
            val own = if (Build.VERSION.SDK_INT >= 31) pad?.vibratorManager?.defaultVibrator else pad?.vibrator
            // Si el mando no vibra, vibra el teléfono.
            return own?.takeIf { it.hasVibrator() } ?: context.getSystemService(Vibrator::class.java)
        }

        /** Vibración pedida por el juego; fuerza 0 la detiene. */
        fun rumble(context: Context, strong: Int, weak: Int, millis: Int) {
            val force = maxOf(strong, weak)
            if (force == 0 || millis == 0) {
                shaking?.cancel()
                shaking = null
                return
            }
            val vibrator = vibratorOf(context)
            shaking = vibrator
            vibrator.vibrate(VibrationEffect.createOneShot(millis.toLong(), force.coerceIn(1, 255)))
        }

        private val BUTTONS = mapOf(
            KeyEvent.KEYCODE_DPAD_UP to 0x0001, KeyEvent.KEYCODE_DPAD_DOWN to 0x0002,
            KeyEvent.KEYCODE_DPAD_LEFT to 0x0004, KeyEvent.KEYCODE_DPAD_RIGHT to 0x0008,
            KeyEvent.KEYCODE_BUTTON_START to 0x0010, KeyEvent.KEYCODE_BUTTON_SELECT to 0x0020,
            KeyEvent.KEYCODE_BUTTON_THUMBL to 0x0040, KeyEvent.KEYCODE_BUTTON_THUMBR to 0x0080,
            KeyEvent.KEYCODE_BUTTON_L1 to 0x0100, KeyEvent.KEYCODE_BUTTON_R1 to 0x0200,
            KeyEvent.KEYCODE_BUTTON_MODE to 0x0400,
            KeyEvent.KEYCODE_BUTTON_A to 0x1000, KeyEvent.KEYCODE_BUTTON_B to 0x2000,
            KeyEvent.KEYCODE_BUTTON_X to 0x4000, KeyEvent.KEYCODE_BUTTON_Y to 0x8000,
        )

        private fun isPad(device: InputDevice?): Boolean {
            val sources = device?.sources ?: return false
            return sources and InputDevice.SOURCE_GAMEPAD == InputDevice.SOURCE_GAMEPAD ||
                sources and InputDevice.SOURCE_JOYSTICK == InputDevice.SOURCE_JOYSTICK
        }

        fun connectedName(): String? = InputDevice.getDeviceIds().asSequence()
            .mapNotNull { InputDevice.getDevice(it) }
            .firstOrNull { !it.isVirtual && isPad(it) }
            ?.name
    }

    fun key(event: KeyEvent): Boolean {
        if (!isPad(event.device)) return false
        val down = event.action == KeyEvent.ACTION_DOWN
        when (event.keyCode) {
            KeyEvent.KEYCODE_BUTTON_L2 -> digital[0] = if (down) 255 else 0
            KeyEvent.KEYCODE_BUTTON_R2 -> digital[1] = if (down) 255 else 0
            else -> {
                val bit = BUTTONS[event.keyCode] ?: return false
                buttons = if (down) buttons or bit else buttons and bit.inv()
            }
        }
        publish()
        return true
    }

    fun motion(event: MotionEvent): Boolean {
        if (!event.isFromSource(InputDevice.SOURCE_JOYSTICK) || event.action != MotionEvent.ACTION_MOVE) return false
        fun axis(id: Int) = event.getAxisValue(id)
        fun has(id: Int) = event.device?.getMotionRange(id, event.source) != null
        fun stick(value: Float) = if (abs(value) < 0.08f) 0 else (value.coerceIn(-1f, 1f) * 32767).roundToInt()
        // El mando derecho suele ser Z/RZ; algunos usan RX/RY.
        val z = has(MotionEvent.AXIS_Z)
        sticks[0] = stick(axis(MotionEvent.AXIS_X))
        sticks[1] = -stick(axis(MotionEvent.AXIS_Y))
        sticks[2] = stick(axis(if (z) MotionEvent.AXIS_Z else MotionEvent.AXIS_RX))
        sticks[3] = -stick(axis(if (z) MotionEvent.AXIS_RZ else MotionEvent.AXIS_RY))
        analog[0] = (maxOf(axis(MotionEvent.AXIS_LTRIGGER), axis(MotionEvent.AXIS_BRAKE), 0f) * 255).roundToInt()
        analog[1] = (maxOf(axis(MotionEvent.AXIS_RTRIGGER), axis(MotionEvent.AXIS_GAS), 0f) * 255).roundToInt()
        val x = axis(MotionEvent.AXIS_HAT_X)
        val y = axis(MotionEvent.AXIS_HAT_Y)
        hat = (if (y < -0.5f) 0x1 else 0) or (if (y > 0.5f) 0x2 else 0) or
            (if (x < -0.5f) 0x4 else 0) or (if (x > 0.5f) 0x8 else 0)
        publish()
        return true
    }

    private fun state() = "G ${buttons or hat} ${sticks.joinToString(" ")} " +
        "${maxOf(analog[0], digital[0])} ${maxOf(analog[1], digital[1])}"

    private fun publish() {
        val now = state()
        if (now != last) {
            last = now
            send(now)
        }
    }

    /** Suelta todo, para que nada quede pulsado en el PC. */
    fun reset() {
        buttons = 0
        hat = 0
        sticks.fill(0)
        analog.fill(0)
        digital.fill(0)
        publish()
    }

    fun summary() = "Botones %04X\nIzq %6d %6d\nDer %6d %6d\nGatillos %3d %3d".format(
        buttons or hat, sticks[0], sticks[1], sticks[2], sticks[3],
        maxOf(analog[0], digital[0]), maxOf(analog[1], digital[1])
    )
}
