package dev.phonebridge

import android.Manifest
import android.text.format.Formatter
import android.text.TextUtils
import android.net.Uri
import android.content.pm.PackageInstaller
import android.annotation.SuppressLint
import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.content.res.ColorStateList
import android.content.pm.PackageManager
import android.graphics.BitmapFactory
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.RippleDrawable
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.text.Editable
import android.text.InputType
import android.text.TextWatcher
import android.view.Gravity
import android.view.HapticFeedbackConstants
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.WindowManager
import android.view.inputmethod.EditorInfo
import android.widget.Button
import android.widget.EditText
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import kotlin.concurrent.thread

private const val SCAN = 7
private const val PICK_FILE = 8

private enum class Page(val title: String, val hint: String, val icon: Int, val color: Int) {
    HOME("PhoneBridge", "Tu teléfono, extensión del PC", R.drawable.ic_link, ACCENT),
    CONNECTION("Conexión", "Vincular y red", R.drawable.ic_link, ACCENT),
    AUDIO("Audio", "Sonido del PC", R.drawable.ic_audio, Color.rgb(129, 140, 248)),
    MIC("Micrófono", "Voz hacia el PC", R.drawable.ic_mic, Color.rgb(244, 114, 182)),
    CAMERA("Cámara", "Webcam para el PC", R.drawable.ic_camera, Color.rgb(56, 189, 248)),
    TOUCHPAD("Touchpad", "Ratón y teclado", R.drawable.ic_touch, Color.rgb(251, 191, 36)),
    GAMEPAD("Mando", "Joystick del PC", R.drawable.ic_gamepad, Color.rgb(167, 139, 250)),
    FILES("Archivos", "Enviar y recibir", R.drawable.ic_files, Color.rgb(251, 146, 60)),
    NOTICES("Avisos", "Notificaciones en el PC", R.drawable.ic_notify, Color.rgb(248, 113, 113)),
    SENSORS("Sensores", "Movimiento", R.drawable.ic_sensors, Color.rgb(52, 211, 153)),
}

/** Panel central con una página completa por función. */
class MainActivity : Activity() {
    private val handler = Handler(Looper.getMainLooper())
    private val prefs by lazy { getSharedPreferences("phonebridge", MODE_PRIVATE) }
    private var page = Page.HOME
    private var onTick: () -> Unit = {}
    private var onLeave: () -> Unit = {}
    private var asking = false
    private lateinit var column: LinearLayout

    private var wasConnected = false

    /** Aviso visible y vibración corta al establecerse la conexión. */
    private fun announce() {
        val now = BridgeService.connected
        if (now && !wasConnected) {
            Toast.makeText(this, "✓ Conectado con tu PC", Toast.LENGTH_SHORT).show()
            window.decorView.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
        }
        wasConnected = now
    }

    private val tick = object : Runnable {
        override fun run() {
            announce()
            onTick()
            confirmPin()
            handler.postDelayed(this, 200)
        }
    }

    private val service get() = BridgeService.instance

    // ---- piezas de interfaz ----

    private fun bold() = Typeface.create("sans-serif-medium", Typeface.NORMAL)

    private fun text(value: String, size: Float = 14f, color: Int = MUTED) = TextView(this).apply {
        text = value
        textSize = size
        setTextColor(color)
        setLineSpacing(0f, 1.15f)
    }

    /** Icono sobre un cuadro redondeado del color de la función. */
    private fun badge(icon: Int, color: Int, size: Int = 44) = ImageView(this).apply {
        setImageResource(icon)
        setColorFilter(color)
        background = shape(tint(color, 36), 13)
        setPadding(dp(size / 5), dp(size / 5), dp(size / 5), dp(size / 5))
        layoutParams = LinearLayout.LayoutParams(dp(size), dp(size))
    }

    private fun card(title: String, vararg views: View) {
        val box = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = glass()
            setPadding(dp(18), dp(16), dp(18), dp(18))
            addView(text(title.lowercase().replaceFirstChar { it.uppercase() }, 16f, TEXT).apply {
                typeface = bold()
                setPadding(0, 0, 0, dp(8))
            })
            views.forEach { addView(it) }
        }
        column.addView(box, LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = dp(14) })
    }

    private fun button(label: String, primary: Boolean = false, action: () -> Unit = {}) = Button(this).apply {
        text = label
        isAllCaps = false
        textSize = 15f
        typeface = bold()
        stateListAnimator = null
        minHeight = dp(50)
        minWidth = 0
        minimumWidth = 0
        setPadding(dp(6), 0, dp(6), 0)
        setTextColor(if (primary) NIGHT else TEXT)
        val fill = if (primary) shape(ACCENT, 14) else glass(14, 22)
        background = RippleDrawable(ColorStateList.valueOf(Color.argb(60, 255, 255, 255)), fill, null)
        layoutParams = LinearLayout.LayoutParams(-1, -2).apply { topMargin = dp(10) }
        setOnClickListener { action() }
    }

    private fun row(vararg views: View) = LinearLayout(this).apply {
        views.forEachIndexed { i, view ->
            addView(view, LinearLayout.LayoutParams(0, -2, 1f).apply {
                topMargin = dp(8)
                if (i > 0) marginStart = dp(8)
            })
        }
    }

    /** Selector segmentado. */
    private fun options(key: String, default: Int, labels: List<String>, changed: () -> Unit = {}): LinearLayout {
        val bar = LinearLayout(this).apply {
            background = shape(Color.argb(60, 0, 0, 0), 14)
            setPadding(dp(4), dp(4), dp(4), dp(4))
            layoutParams = LinearLayout.LayoutParams(-1, -2).apply { topMargin = dp(8) }
        }
        val items = labels.map { text(it, 14f).apply { gravity = Gravity.CENTER; setPadding(0, dp(10), 0, dp(10)) } }
        fun paint() = items.forEachIndexed { i, item ->
            val on = prefs.getInt(key, default) == i
            item.background = if (on) shape(Color.argb(40, 255, 255, 255), 11) else null
            item.setTextColor(if (on) TEXT else MUTED)
        }
        items.forEachIndexed { i, item ->
            bar.addView(item, LinearLayout.LayoutParams(0, -2, 1f))
            item.setOnClickListener {
                prefs.edit().putInt(key, i).apply()
                paint()
                changed()
            }
        }
        paint()
        return bar
    }

    private fun field(hintText: String, value: String) = EditText(this).apply {
        hint = hintText
        setText(value)
        textSize = 16f
        setTextColor(TEXT)
        setHintTextColor(tint(MUTED, 170))
        setSingleLine()
        background = shape(Color.argb(60, 0, 0, 0), 14, Color.argb(30, 255, 255, 255))
        setPadding(dp(14), dp(14), dp(14), dp(14))
        layoutParams = LinearLayout.LayoutParams(-1, -2).apply { topMargin = dp(10) }
    }

    // ---- navegación ----

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.decorView.background = Glow()
        window.statusBarColor = NIGHT
        window.navigationBarColor = NIGHT
        show(if (prefs.getString("token", null) == null) Page.CONNECTION else Page.HOME)
        if (savedInstanceState == null) shared(intent)
        if (Build.VERSION.SDK_INT >= 33) requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1)
    }

    private fun show(target: Page) {
        onLeave()
        onLeave = {}
        onTick = {}
        pad = null
        page = target
        column = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(18), dp(18), dp(18), dp(18))
        }
        val header = LinearLayout(this).apply {
            gravity = Gravity.CENTER_VERTICAL
            if (target == Page.HOME) {
                addView(badge(Page.AUDIO.icon, ACCENT))
            } else {
                addView(badge(R.drawable.ic_back, TEXT).apply {
                    contentDescription = "Volver al panel"
                    setOnClickListener { show(Page.HOME) }
                })
            }
            val titles = LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                setPadding(dp(14), 0, 0, 0)
                addView(text(target.title, 22f, TEXT).apply { typeface = bold() })
                addView(text(target.hint, 13f))
            }
            addView(titles)
        }
        column.addView(header)

        // Franja de estado común a todas las páginas.
        val dot = View(this)
        val state = text("", 13f, TEXT).apply { setPadding(dp(10), 0, 0, 0) }
        val strip = LinearLayout(this).apply {
            gravity = Gravity.CENTER_VERTICAL
            background = glass(14, 10)
            setPadding(dp(14), dp(12), dp(14), dp(12))
            addView(dot, LinearLayout.LayoutParams(dp(8), dp(8)))
            addView(state)
            setOnClickListener { if (page != Page.CONNECTION) show(Page.CONNECTION) }
        }
        column.addView(strip, LinearLayout.LayoutParams(-1, -2).apply {
            topMargin = dp(16)
            bottomMargin = dp(14)
        })

        when (target) {
            Page.HOME -> home()
            Page.CONNECTION -> connection()
            Page.AUDIO -> audio()
            Page.MIC -> mic()
            Page.CAMERA -> camera()
            Page.TOUCHPAD -> touchpad()
            Page.SENSORS -> sensors()
            Page.GAMEPAD -> gamepad()
            Page.FILES -> files()
            Page.NOTICES -> notices()
        }
        val pageTick = onTick
        onTick = {
            state.text = BridgeService.status
            val live = BridgeService.connected
            dot.background = shape(if (live) ACCENT else MUTED, 4)
            strip.background = if (live) shape(tint(ACCENT, 30), 14, tint(ACCENT, 110)) else glass(14, 10)
            if (live) state.text = "Conectado con tu PC" 
            pageTick()
        }
        onTick()

        val root: View = if (target == Page.TOUCHPAD) column else ScrollView(this).apply {
            isFillViewport = true
            addView(column)
        }
        root.fitsSystemWindows = true
        setContentView(root)
    }

    @Deprecated("Deprecated in Java")
    @Suppress("DEPRECATION")
    override fun onBackPressed() {
        if (page == Page.HOME) super.onBackPressed() else show(Page.HOME)
    }

    // ---- panel central ----

    private fun home() {
        val tiles = Page.entries.filter { it != Page.HOME }
        val subtitles = tiles.associateWith { text("", 12.5f) }
        val views = tiles.map { target ->
            LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                background = RippleDrawable(ColorStateList.valueOf(tint(target.color, 60)), glass(), null)
                setPadding(dp(16), dp(16), dp(16), dp(16))
                addView(badge(target.icon, target.color))
                addView(text(target.title, 16f, TEXT).apply {
                    typeface = bold()
                    setPadding(0, dp(14), 0, dp(2))
                })
                addView(subtitles.getValue(target))
                setOnClickListener { show(target) }
            }
        }
        views.chunked(2).forEach { pair ->
            val line = LinearLayout(this)
            pair.forEachIndexed { i, tile ->
                line.addView(tile, LinearLayout.LayoutParams(0, -1, 1f).apply { if (i > 0) marginStart = dp(12) })
            }
            column.addView(line, LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = dp(12) })
        }
        column.addView(button("Buscar actualizaciones · versión ${Updater.installed(this)}") {
            checkUpdate(silent = false)
        })
        onTick = {
            subtitles.forEach { (target, view) ->
                val live = when (target) {
                    Page.CONNECTION, Page.AUDIO -> BridgeService.connected
                    Page.MIC -> BridgeService.wantMic
                    Page.CAMERA -> BridgeService.wantCamera
                    Page.SENSORS -> BridgeService.wantSensors
                    else -> false
                }
                view.text = when (target) {
                    Page.CONNECTION -> if (live) "Conectado" else "Sin conexión"
                    Page.AUDIO -> if (live) "Recibiendo" else "Parado"
                    Page.TOUCHPAD -> "Ratón y teclado"
                    Page.GAMEPAD -> "Mando Bluetooth"
                    Page.FILES -> "Con tu PC"
                    Page.NOTICES -> if (noticesOn()) "Activado" else "Apagado"
                    else -> if (live) "Activo" else "Apagado"
                }
                view.setTextColor(if (live) target.color else MUTED)
            }
        }
    }

    // ---- conexión ----

    private fun connection() {
        val connected = BridgeService.connected
        // Al conectar o desconectar se vuelve a dibujar la página completa.
        fun watch(extra: () -> Unit) {
            onTick = {
                if (BridgeService.connected != connected) show(Page.CONNECTION) else extra()
            }
        }
        val forget = button("Olvidar este PC") {
            disconnect()
            prefs.edit().remove("token").remove("pin").apply()
            show(Page.CONNECTION)
        }
        forget.visibility = if (prefs.getString("pin", null) != null) View.VISIBLE else View.GONE

        if (connected) {
            val detail = text("", 13f)
            val usb = prefs.getInt("usb", 0) == 1
            val hero = LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                gravity = Gravity.CENTER_HORIZONTAL
                background = shape(tint(ACCENT, 30), 24, tint(ACCENT, 150))
                setPadding(dp(20), dp(28), dp(20), dp(24))
                addView(badge(R.drawable.ic_check, ACCENT, 84))
                addView(text("Conectado", 28f, ACCENT).apply {
                    typeface = bold()
                    gravity = Gravity.CENTER
                    setPadding(0, dp(14), 0, dp(4))
                })
                val where = if (usb) "por cable USB" else "en ${prefs.getString("host", "")}"
                addView(text("Enlazado con tu PC $where", 15f, TEXT).apply { gravity = Gravity.CENTER })
                addView(detail.apply {
                    gravity = Gravity.CENTER
                    setPadding(0, dp(8), 0, 0)
                })
            }
            column.addView(hero, LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = dp(14) })
            column.addView(button("Ir al panel", primary = true) { show(Page.HOME) })
            column.addView(button("Desconectar") { disconnect() })
            column.addView(forget)
            watch { detail.text = BridgeService.detail }
            return
        }

        val detail = text("")
        val host = field("IP del PC (ej. 192.168.1.110)", prefs.getString("host", "") ?: "")
        val code = field("Código de 6 cifras del PC", "").apply { inputType = InputType.TYPE_CLASS_NUMBER }
        code.visibility = if (prefs.getString("token", null) != null) View.GONE else View.VISIBLE
        val transport = options("usb", 0, listOf("Wi-Fi / LAN", "USB")) {
            host.visibility = if (prefs.getInt("usb", 0) == 1) View.GONE else View.VISIBLE
        }
        host.visibility = if (prefs.getInt("usb", 0) == 1) View.GONE else View.VISIBLE
        card(
            "VINCULAR CON EL PC", transport,
            button("Escanear QR del PC", primary = true) {
                startActivityForResult(Intent(this, ScanActivity::class.java), SCAN)
            },
            text("O escribe la IP y el código:").apply { setPadding(0, dp(14), 0, 0) },
            button("Buscar PC en la red") { searchPc() },
            host, code,
            button("Conectar") {
                val ip = host.text.toString().trim()
                val pairing = code.text.toString().trim()
                if (prefs.getInt("usb", 0) == 0 && ip.isEmpty()) {
                    host.error = "Escribe la IP del PC"
                } else if (prefs.getString("token", null) == null && pairing.isEmpty()) {
                    code.error = "Escribe el código"
                } else {
                    prefs.edit().putString("host", ip).putString("code", pairing).apply()
                    connect()
                }
            },
            button("Dejar de intentar") { disconnect() },
            forget
        )
        card("ESTADO", detail)
        val network = text("")
        val check = { checkNetwork(host.text.toString().trim(), network) }
        card("RED", network, button("Comprobar red") { check() })
        check()
        card(
            "SEGUNDO PLANO",
            text("Si el audio se corta con la pantalla apagada, quita la optimización de batería a PhoneBridge."),
            button("Ajustes de batería") {
                startActivity(Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS))
            }
        )
        watch { detail.text = BridgeService.detail.ifEmpty { BridgeService.status } }
    }

    @Deprecated("Deprecated in Java")
    @Suppress("DEPRECATION")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == PICK_FILE && resultCode == RESULT_OK) {
            val many = data?.clipData
            val uris = if (many != null) (0 until many.itemCount).map { many.getItemAt(it).uri } else listOfNotNull(data?.data)
            val bridge = service ?: return notice("Conéctate al PC para enviar archivos")
            uris.forEach { bridge.upload(it) }
        }
        if (requestCode != SCAN) return
        val parts = data?.getStringExtra(ScanActivity.RESULT)?.split('|') ?: return
        val valid = parts.size == 4 && parts[0] == "PB" &&
            parts[1].split(',').all { it.matches(Regex("[0-9]{1,3}(\\.[0-9]{1,3}){3}")) } &&
            parts[2].matches(Regex("[0-9]{6}")) && parts[3].matches(Regex("[0-9a-f]{64}"))
        if (!valid) {
            Toast.makeText(this, "Ese QR no es de PhoneBridge", Toast.LENGTH_LONG).show()
            return
        }
        disconnect()
        // El QR trae la huella del PC: se fija sin preguntar.
        Toast.makeText(this, "Buscando el PC en la red...", Toast.LENGTH_SHORT).show()
        thread {
            val host = Network.choose(applicationContext, parts[1].split(','))
            runOnUiThread {
                prefs.edit().remove("token").putString("host", host).putString("code", parts[2])
                    .putString("pin", parts[3]).apply()
                connect()
                show(Page.CONNECTION) // muestra el estado y la comprobación de red
            }
        }
    }

    private fun checkNetwork(pc: String, into: TextView) {
        if (prefs.getInt("usb", 0) == 1) {
            into.text = "Modo USB: no necesita Wi-Fi ni red."
            return
        }
        into.text = "Comprobando..."
        thread {
            val result = Network.report(applicationContext, pc)
            runOnUiThread { into.text = result }
        }
    }

    private fun connect() {
        prefs.edit().putBoolean("active", true).apply()
        startForegroundService(Intent(this, BridgeService::class.java))
    }

    private fun disconnect() {
        prefs.edit().putBoolean("active", false).apply()
        stopService(Intent(this, BridgeService::class.java))
    }

    private fun confirmPin() {
        val pin = BridgeService.pendingPin ?: return
        if (asking) return
        asking = true
        BridgeService.pendingPin = null
        AlertDialog.Builder(this)
            .setTitle("¿Es tu PC?")
            .setMessage("Huella recibida:\n\n${shortFingerprint(pin)}\n\nDebe ser idéntica a la que muestra PhoneBridge en el PC.")
            .setPositiveButton("Coincide") { _, _ ->
                prefs.edit().putString("pin", pin).apply()
                connect()
            }
            .setNegativeButton("No coincide") { _, _ -> disconnect() }
            .setOnDismissListener { asking = false }
            .setCancelable(false)
            .show()
    }

    // ---- audio ----

    private fun audio() {
        val detail = text("")
        card("ESTADO", detail)
        card(
            "CALIDAD", options("latency2", 2, listOf("Mínima", "Rápido", "Normal", "Estable")),
            text("Mínima y Rápido: menos retraso. Estable: menos cortes. Los audífonos Bluetooth añaden su propio retraso.")
        )
        card(
            "COMPRESIÓN", options("codec", 0, listOf("Sin comprimir", "Opus")) { service?.applyCodec() },
            text("Opus usa unas diez veces menos red: útil si la Wi-Fi es débil.")
        )
        card(
            "SALIDA", options("output", 0, listOf("Automática", "Altavoces")),
            text("Automática: audífonos si están conectados. Altavoces: fuerza los del teléfono, en estéreo si tiene dos."),
            button("Ajustes de Bluetooth") { startActivity(Intent(Settings.ACTION_BLUETOOTH_SETTINGS)) }
        )
        onTick = { detail.text = BridgeService.detail.ifEmpty { "Conéctate en la página Conexión" } }
    }

    // ---- micrófono y cámara ----

    private fun allowed(permission: String): Boolean {
        if (checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED) return true
        requestPermissions(arrayOf(permission), 2)
        return false
    }

    private fun applyModules() {
        if (service != null) {
            startForegroundService(Intent(this, BridgeService::class.java).setAction(BridgeService.MODULES))
        }
    }

    private fun toggle(
        label: String, on: () -> Boolean, set: (Boolean) -> Unit, permission: String? = null,
    ): Button {
        val view = button("", primary = true)
        view.setOnClickListener {
            if (!BridgeService.connected && !on()) {
                show(Page.CONNECTION)
            } else if (on() || permission == null || allowed(permission)) {
                set(!on())
                applyModules()
            }
        }
        view.tag = Runnable { view.text = if (on()) "Detener $label" else "Activar $label" }
        (view.tag as Runnable).run()
        return view
    }

    private fun mic() {
        val start = toggle(
            "micrófono", { BridgeService.wantMic }, { BridgeService.wantMic = it }, Manifest.permission.RECORD_AUDIO
        )
        val level = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply { max = 100 }
        val mute = button("") {
            BridgeService.micMuted = !BridgeService.micMuted
            applyModules()
        }
        card("MICRÓFONO DEL TELÉFONO", start, mute, level)
        card("EN EL PC", text("Elige «PhoneBridge-Microfono» como micrófono en tu programa."))
        onTick = {
            (start.tag as Runnable).run()
            mute.text = if (BridgeService.micMuted) "Quitar silencio" else "Silenciar"
            level.progress = if (BridgeService.wantMic) minOf((service?.micLevel ?: 0) * 2, 100) else 0
        }
    }

    private fun camera() {
        val start = toggle(
            "cámara", { BridgeService.wantCamera }, { BridgeService.wantCamera = it }, Manifest.permission.CAMERA
        )
        val preview = ImageView(this).apply {
            adjustViewBounds = true
            minimumHeight = dp(180)
            background = glass(14, 10)
        }
        val error = text("", 13f, Color.rgb(252, 165, 165))
        val switch = button("Cambiar cámara") {
            prefs.edit().putInt("front", 1 - prefs.getInt("front", 0)).apply()
            applyModules()
            show(Page.CAMERA) // refresca el selector
        }
        card("VISTA PREVIA", preview, error, start, switch)
        card(
            "AJUSTES",
            options("front", 0, listOf("Trasera", "Frontal"), ::applyModules),
            options("hd", 0, listOf("480p", "720p"), ::applyModules),
            text("Sujeta el teléfono en horizontal. En el PC elige «PhoneBridge» como cámara.")
        )
        var shown: ByteArray? = null
        onTick = {
            (start.tag as Runnable).run()
            error.text = BridgeService.cameraError
            val frame = BridgeService.preview
            if (frame !== shown) {
                shown = frame
                preview.setImageBitmap(frame?.let { BitmapFactory.decodeByteArray(it, 0, it.size) })
            }
        }
    }

    // ---- touchpad y teclado ----

    @SuppressLint("ClickableViewAccessibility")
    private fun touchpad() {
        val send = { event: String -> service?.input(event) ?: Unit }
        column.addView(
            TouchpadView(this, send),
            LinearLayout.LayoutParams(-1, 0, 1f)
        )

        fun held(label: String, down: () -> Unit, up: () -> Unit) = button(label).apply {
            setOnTouchListener { _, e ->
                if (e.actionMasked == MotionEvent.ACTION_DOWN) down()
                if (e.actionMasked == MotionEvent.ACTION_UP || e.actionMasked == MotionEvent.ACTION_CANCEL) up()
                false
            }
        }

        // Puntero con giroscopio mientras se mantiene el botón.
        val manager = getSystemService(SensorManager::class.java)
        val air = object : SensorEventListener {
            var x = 0f
            var y = 0f
            override fun onSensorChanged(e: SensorEvent) {
                x += -e.values[2] * 18f
                y += -e.values[0] * 18f
                val dx = x.toInt()
                val dy = y.toInt()
                if (dx != 0 || dy != 0) {
                    send("M $dx $dy")
                    x -= dx
                    y -= dy
                }
            }

            override fun onAccuracyChanged(s: Sensor?, a: Int) {}
        }
        onLeave = { manager.unregisterListener(air) }

        column.addView(row(
            held("Clic izq.", { send("B l 1") }, { send("B l 0") }),
            held("Puntero aéreo", {
                manager.getDefaultSensor(Sensor.TYPE_GYROSCOPE)?.let {
                    manager.registerListener(air, it, SensorManager.SENSOR_DELAY_GAME)
                }
            }, { manager.unregisterListener(air) }),
            held("Clic der.", { send("B r 1") }, { send("B r 0") }),
        ))

        val keyboard = field("Toca para escribir en el PC", "").apply {
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            imeOptions = EditorInfo.IME_ACTION_SEND or EditorInfo.IME_FLAG_NO_EXTRACT_UI
            addTextChangedListener(object : TextWatcher {
                var old = ""
                override fun beforeTextChanged(s: CharSequence, start: Int, count: Int, after: Int) {
                    old = s.toString()
                }

                override fun onTextChanged(s: CharSequence, start: Int, before: Int, count: Int) {
                    val new = s.toString()
                    val common = old.commonPrefixWith(new).length
                    repeat(old.length - common) { send("K backspace") }
                    if (new.length > common) send("T ${new.substring(common)}")
                }

                override fun afterTextChanged(s: Editable) {}
            })
            setOnEditorActionListener { _, _, _ ->
                send("K enter")
                true
            }
            // Con el campo vacío, borrar también debe llegar al PC.
            setOnKeyListener { _, key, event ->
                val empty = key == KeyEvent.KEYCODE_DEL && text.isEmpty()
                if (empty && event.action == KeyEvent.ACTION_DOWN) send("K backspace")
                empty
            }
        }
        column.addView(keyboard)

        fun key(label: String, name: String) = button(label) { send("K $name") }
        column.addView(row(key("Esc", "esc"), key("Tab", "tab"), key("←", "left"), key("↑", "up"), key("↓", "down"), key("→", "right")))
        column.addView(row(key("⏮", "previous"), key("⏯", "playpause"), key("⏭", "next"), key("Vol −", "voldown"), key("Vol +", "volup")))
        column.addView(text("Requiere el permiso de teclado y ratón activado en el PC.", 12f))
    }

    // ---- mando ----

    private var pad: Gamepad? = null

    private fun gamepad() {
        val controller = Gamepad { service?.input(it) }
        val found = text("", 17f, TEXT)
        val live = text("").apply { typeface = Typeface.MONOSPACE }
        card("MANDO", found, live,
            button("Ajustes de Bluetooth") { startActivity(Intent(Settings.ACTION_BLUETOOTH_SETTINGS)) })
        card(
            "CÓMO USARLO",
            text("1. Empareja el mando con este teléfono por Bluetooth."),
            text("2. En el PC permite teclado, ratón y mando."),
            text("3. Deja esta página abierta mientras juegas; la pantalla no se apaga.")
        )
        pad = controller
        onTick = {
            val name = Gamepad.connectedName()
            found.text = name ?: "No hay ningún mando conectado"
            live.text = if (name == null) "" else controller.summary()
        }
        onLeave = { controller.reset() }
    }

    // Mientras la página Mando está abierta, sus botones van al PC y no mueven la app.
    override fun dispatchKeyEvent(event: KeyEvent) =
        pad?.key(event) == true || super.dispatchKeyEvent(event)

    override fun dispatchGenericMotionEvent(event: MotionEvent) =
        pad?.motion(event) == true || super.dispatchGenericMotionEvent(event)

    // ---- archivos y avisos ----

    private fun files() {
        val pick = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER_HORIZONTAL
            background = RippleDrawable(
                ColorStateList.valueOf(tint(Page.FILES.color, 70)),
                shape(tint(Page.FILES.color, 30), 24, tint(Page.FILES.color, 150)), null
            )
            setPadding(dp(20), dp(26), dp(20), dp(24))
            addView(badge(Page.FILES.icon, Page.FILES.color, 72))
            addView(text("Enviar archivos al PC", 20f, TEXT).apply {
                typeface = bold()
                gravity = Gravity.CENTER
                setPadding(0, dp(14), 0, dp(4))
            })
            addView(text("Toca para elegir uno o varios. También puedes usar «Compartir» en otra app.", 13f).apply {
                gravity = Gravity.CENTER
            })
            setOnClickListener {
                val choose = Intent(Intent.ACTION_OPEN_DOCUMENT)
                    .addCategory(Intent.CATEGORY_OPENABLE)
                    .setType("*/*")
                    .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
                @Suppress("DEPRECATION")
                startActivityForResult(choose, PICK_FILE)
            }
        }
        column.addView(pick, LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = dp(14) })
        val list = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        column.addView(list)
        var shown = ""
        onTick = {
            // Solo se vuelve a dibujar cuando algo cambió, para no perder toques.
            val now = Transfer.list.joinToString { "${it.name}/${it.state}/${it.done}" }
            if (now != shown || list.childCount == 0) {
                shown = now
                drawTransfers(list)
            }
        }
    }

    private fun size(bytes: Long) = Formatter.formatShortFileSize(this, maxOf(bytes, 0))

    private fun drawTransfers(list: LinearLayout) {
        list.removeAllViews()
        if (Transfer.list.isEmpty()) {
            list.addView(text("Lo que envíes desde el PC se guarda en Descargas/PhoneBridge.", 13f).apply {
                gravity = Gravity.CENTER
            })
            return
        }
        Transfer.list.forEach { item ->
            val way = if (item.incoming) "Del PC" else "Al PC"
            val (state, color) = when (item.state) {
                Transfer.WAITING -> "En espera" to MUTED
                Transfer.ACTIVE -> "${size(item.done)} de ${size(item.total)}" to Page.FILES.color
                Transfer.DONE -> "Completado · ${size(item.total)}" to ACCENT
                else -> "No se completó: ${item.error}" to Color.rgb(251, 113, 133)
            }
            val row = LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                background = glass()
                setPadding(dp(16), dp(14), dp(16), dp(14))
                addView(text(item.name, 15f, TEXT).apply {
                    maxLines = 1
                    ellipsize = TextUtils.TruncateAt.MIDDLE
                })
                addView(text("$way · $state", 12.5f, color))
            }
            if (item.state == Transfer.ACTIVE) {
                row.addView(ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply {
                    max = 1000
                    progress = (item.done * 1000 / maxOf(item.total, 1)).toInt()
                    progressTintList = ColorStateList.valueOf(Page.FILES.color)
                })
            }
            if (!item.incoming && item.state < Transfer.DONE) {
                row.addView(button("Cancelar") { item.cancelled = true })
            }
            val saved = item.saved
            if (saved != null) {
                row.addView(button("Abrir") { openFile(saved) })
            }
            list.addView(row, LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = dp(10) })
        }
        if (Transfer.list.any { it.state >= Transfer.DONE }) {
            list.addView(button("Limpiar lista") { Transfer.list.removeAll { it.state >= Transfer.DONE } })
        }
    }

    private fun openFile(uri: Uri) {
        val view = Intent(Intent.ACTION_VIEW)
            .setDataAndType(uri, contentResolver.getType(uri) ?: "*/*")
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        runCatching { startActivity(view) }.onFailure { notice("No hay ninguna app para abrir este archivo") }
    }

    /** Archivos que otra app manda con «Compartir». Se confirma antes de enviar nada. */
    private fun shared(intent: Intent) {
        @Suppress("DEPRECATION")
        val uris = when (intent.action) {
            Intent.ACTION_SEND -> listOfNotNull(intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM))
            Intent.ACTION_SEND_MULTIPLE -> intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM).orEmpty()
            else -> return
        }.filter {
            // Nunca archivos internos de esta app, que otra podría pedir que enviemos.
            it.scheme == "content" && it.authority?.contains(packageName) == false
        }
        if (uris.isEmpty()) return notice("Solo se pueden enviar archivos")
        show(Page.FILES)
        if (!BridgeService.connected) return notice("Conéctate al PC y vuelve a compartir")
        AlertDialog.Builder(this)
            .setTitle("Enviar al PC")
            .setMessage(uris.joinToString("\n") { describe(this, it).first }.take(400))
            .setPositiveButton("Enviar") { _, _ -> uris.forEach { service?.upload(it) } }
            .setNegativeButton("Cancelar", null)
            .show()
    }

    private fun noticesOn(): Boolean {
        val access = Settings.Secure.getString(contentResolver, "enabled_notification_listeners").orEmpty()
        return prefs.getInt("notify", 0) == 1 && access.contains("$packageName/")
    }

    private fun notices() {
        val state = text("", 15f, TEXT)
        card(
            "NOTIFICACIONES", state,
            options("notify", 0, listOf("No enviar", "Enviar al PC")),
            button("Dar acceso a las notificaciones") {
                startActivity(Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS))
            },
            text("Se envían el nombre de la app, el título y el texto, cifrados y solo a tu PC.")
        )
        onTick = { state.text = if (noticesOn()) "Activadas" else "Apagadas" }
    }

    // ---- sensores ----

    private fun sensors() {
        val start = toggle("envío de sensores", { BridgeService.wantSensors }, { BridgeService.wantSensors = it })
        val values = text("", 17f, TEXT).apply { typeface = Typeface.MONOSPACE }
        card("LECTURAS", values, start)
        card("EN EL PC", text("Aparecen en la página Sensores y se reenvían a otros programas."))
        onTick = {
            (start.tag as Runnable).run()
            values.text = if (BridgeService.wantSensors) service?.sensorText ?: "" else "Envío apagado"
        }
    }

    // ---- búsqueda del PC ----

    private fun searchPc() {
        notice("Buscando en la red...")
        thread {
            val found = Discovery.search()
            runOnUiThread {
                if (isFinishing || isDestroyed) return@runOnUiThread
                if (found.isEmpty()) {
                    notice("No se encontró ningún PC. Revisa la red y el firewall")
                    return@runOnUiThread
                }
                AlertDialog.Builder(this)
                    .setTitle("Equipos encontrados")
                    .setItems(found.map { "${it.name}  ·  ${it.host}" }.toTypedArray()) { _, i ->
                        prefs.edit().putString("host", found[i].host).apply()
                        show(Page.CONNECTION)
                        notice("Ahora escribe el código que muestra el PC y conecta")
                    }
                    .show()
            }
        }
    }

    // ---- actualizaciones ----

    private var checked = false

    /** Con [silent] solo avisa si hay una versión nueva. */
    private fun checkUpdate(silent: Boolean) {
        thread {
            val result = runCatching { Updater.find(this) }
            runOnUiThread {
                if (isFinishing || isDestroyed) return@runOnUiThread
                val release = result.getOrNull()
                if (release != null) {
                    offer(release)
                } else if (!silent) {
                    notice(result.exceptionOrNull()?.let { "No se pudo comprobar: ${it.message}" }
                        ?: "Ya tienes la última versión")
                }
            }
        }
    }

    private fun notice(message: String) = Toast.makeText(this, message, Toast.LENGTH_LONG).show()

    private fun offer(release: Updater.Release) {
        AlertDialog.Builder(this)
            .setTitle("Actualización ${release.version}")
            .setMessage("Tienes la ${Updater.installed(this)}. ¿Descargar e instalar la nueva?")
            .setPositiveButton("Actualizar") { _, _ -> update(release) }
            .setNegativeButton("Ahora no", null)
            .show()
    }

    private fun update(release: Updater.Release) {
        if (!packageManager.canRequestPackageInstalls()) {
            notice("Permite que PhoneBridge instale apps y vuelve a pulsar Actualizar")
            startActivity(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:$packageName")))
            return
        }
        notice("Descargando la actualización...")
        thread {
            runCatching { Updater.install(applicationContext, release) }.onFailure {
                runOnUiThread { notice("No se pudo actualizar: ${it.message}") }
            }
        }
    }

    /** Respuesta del instalador del sistema. */
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        shared(intent)
        if (intent.action != Updater.ACTION) return
        when (val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, -999)) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                @Suppress("DEPRECATION")
                val confirm = intent.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)
                confirm?.let { startActivity(it) }
            }
            PackageInstaller.STATUS_SUCCESS -> {}
            PackageInstaller.STATUS_FAILURE_CONFLICT ->
                notice("La versión nueva tiene otra firma: desinstala la app e instálala una vez a mano")
            else -> notice("La instalación no se completó ($status)")
        }
    }

    override fun onResume() {
        super.onResume()
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        // Retoma la sesión si el sistema cerró la app.
        if (prefs.getBoolean("active", false)) {
            startForegroundService(Intent(this, BridgeService::class.java).setAction(BridgeService.RESUME))
        }
        handler.post(tick)
        if (!checked) {
            checked = true
            checkUpdate(silent = true)
        }
    }

    override fun onPause() {
        pad?.reset()
        handler.removeCallbacks(tick)
        super.onPause()
    }

    override fun onStop() {
        onLeave()
        super.onStop()
    }
}
