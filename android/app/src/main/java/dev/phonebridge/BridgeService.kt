package dev.phonebridge

import android.Manifest
import io.github.jaredmdobson.concentus.OpusDecoder
import java.nio.ByteOrder
import android.os.Vibrator
import android.os.VibrationEffect
import android.net.Uri
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.media.AudioAttributes
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.media.AudioFormat
import android.media.AudioTrack
import android.net.wifi.WifiManager
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.os.Process
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetSocketAddress
import java.nio.ByteBuffer
import java.util.UUID
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import javax.crypto.Cipher
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec
import kotlin.concurrent.thread

private const val CHUNK = 960 // 5 ms
private const val FRAME = 4 // estéreo de 16 bits

/** Mantiene la conexión con el PC y los módulos activos, también en segundo plano. */
class BridgeService : Service() {
    companion object {
        const val STOP = "dev.phonebridge.STOP"
        const val RESUME = "dev.phonebridge.RESUME"
        const val MODULES = "dev.phonebridge.MODULES"

        @Volatile var instance: BridgeService? = null
        @Volatile var status = "Desconectado"
        @Volatile var detail = ""
        @Volatile var connected = false

        /** Huella de un PC todavía no confirmado. */
        @Volatile var pendingPin: String? = null

        // Lo que el usuario pidió. Micrófono y cámara nunca se reactivan solos.
        @Volatile var wantMic = false
        @Volatile var wantCamera = false
        @Volatile var wantSensors = false
        @Volatile var micMuted = false
        @Volatile var cameraError = ""
        /** Los envíos van de uno en uno. */
        private val uploads = Executors.newSingleThreadExecutor()
        @Volatile var preview: ByteArray? = null
    }

    /** Envío cifrado con la clave de la sesión: TLS siempre y, por Wi-Fi, UDP para el audio. */
    private inner class Session {
        @Volatile var running = true
        @Volatile var link: Tls? = null
        @Volatile var udp: DatagramSocket? = null
        @Volatile var key: SecretKeySpec? = null
        @Volatile var lastAudio = 0L
        val outgoing = ArrayBlockingQueue<Pair<Int, ByteArray>>(120)
        val audio = ArrayBlockingQueue<ByteArray>(100)
        var lost = 0
        private val opus = OpusDecoder(48000, 2)
        private val samples = ShortArray(CHUNK / 2)

        /** 5 ms de Opus convertidos a PCM. */
        fun decode(data: ByteArray): ByteArray {
            opus.decode(data, 0, data.size, samples, 0, CHUNK / FRAME, false)
            return ByteArray(CHUNK).also {
                ByteBuffer.wrap(it).order(ByteOrder.LITTLE_ENDIAN).asShortBuffer().put(samples)
            }
        }
        var expected: Long? = null
        var counter = 0L
        var pc: InetSocketAddress? = null

        fun nonce(direction: Int, value: Long) =
            GCMParameterSpec(128, ByteBuffer.allocate(12).put(direction.toByte()).position(4).let {
                (it as ByteBuffer).putLong(value).array()
            })

        @Synchronized
        fun sendUdp(type: Int, data: ByteArray) {
            val socket = udp ?: return
            val secret = key ?: return
            val target = pc ?: return
            counter++
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.ENCRYPT_MODE, secret, nonce(1, counter))
            cipher.updateAAD(byteArrayOf(type.toByte()))
            val body = cipher.doFinal(data)
            val packet = ByteBuffer.allocate(9 + body.size).put(type.toByte()).putLong(counter).put(body).array()
            runCatching { socket.send(DatagramPacket(packet, packet.size, target)) }
        }

        fun push(counter: Long, pcm: ByteArray) {
            val gap = expected?.let { counter - it } ?: 0
            if (gap < 0) return // atrasado o repetido
            if (gap in 1..10) {
                lost += gap.toInt()
                repeat(gap.toInt()) { offer(ByteArray(CHUNK)) }
            }
            offer(pcm)
            expected = counter + 1
            lastAudio = System.currentTimeMillis()
        }

        private fun offer(data: ByteArray) {
            while (!audio.offer(data)) audio.poll()
        }

        fun close() {
            running = false
        }
    }

    private var session: Session? = null
    private var wakeLock: PowerManager.WakeLock? = null
    private var wifiLock: WifiManager.WifiLock? = null
    private var microphone: Microphone? = null
    private var camera: Camera? = null
    private var sensors: Sensors? = null
    private var cameraSettings = ""
    private val prefs by lazy { getSharedPreferences("phonebridge", MODE_PRIVATE) }

    val micLevel get() = microphone?.level ?: 0
    val sensorText get() = sensors?.text ?: ""

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        instance = this
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        foreground()
        if (intent?.action == STOP) {
            prefs.edit().putBoolean("active", false).apply()
            stopSelf()
            return START_NOT_STICKY
        }
        if (intent?.action == MODULES) {
            if (session == null) stopSelf() else applyModules()
            return START_STICKY
        }
        // RESUME o reinicio del sistema: no interrumpir una sesión en marcha.
        if ((intent == null || intent.action == RESUME) && session?.running == true) return START_STICKY
        session?.close()
        if (!prefs.getBoolean("active", false)) {
            stopSelf()
            return START_NOT_STICKY
        }
        acquireLocks()
        status = "Conectando..."
        val s = Session()
        session = s
        thread { connectLoop(s) }
        thread { play(s) }
        return START_STICKY
    }

    private fun granted(permission: String) = checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED

    private fun foreground() {
        var types = ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
        if (Build.VERSION.SDK_INT >= 30) {
            if (wantMic && granted(Manifest.permission.RECORD_AUDIO)) {
                types = types or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
            }
            if (wantCamera && granted(Manifest.permission.CAMERA)) {
                types = types or ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA
            }
        }
        startForeground(1, notification(), types)
    }

    /** Enciende o apaga los módulos según lo pedido y si hay conexión. */
    @Synchronized
    private fun applyModules() {
        val s = session
        val on = s != null && s.running && connected
        // La notificación refleja si hay conexión.
        if (s != null) getSystemService(NotificationManager::class.java).notify(1, notification())

        if (on && wantMic && granted(Manifest.permission.RECORD_AUDIO)) {
            if (microphone == null) {
                microphone = Microphone(this) {
                    if (s!!.udp != null) s.sendUdp(MIC, it) else s.outgoing.offer(MIC to it)
                }
            }
            microphone?.muted = micMuted
        } else {
            microphone?.stop()
            microphone = null
        }

        val settings = "${prefs.getInt("front", 0)}${prefs.getInt("hd", 0)}"
        if (on && wantCamera && granted(Manifest.permission.CAMERA)) {
            if (camera == null || settings != cameraSettings) {
                camera?.stop()
                cameraError = ""
                cameraSettings = settings
                camera = Camera(this, prefs.getInt("front", 0) == 1, prefs.getInt("hd", 0) == 1, {
                    preview = it
                    // Si la red va atrasada se descartan fotogramas.
                    if (s!!.outgoing.size < 3) s.outgoing.offer(CAMERA to it)
                }, { cameraError = it })
            }
        } else {
            camera?.stop()
            camera = null
            preview = null
        }

        if (on && wantSensors) {
            if (sensors == null) sensors = Sensors(this) { s!!.outgoing.offer(SENSOR to it.toByteArray()) }
        } else {
            sensors?.stop()
            sensors = null
        }
    }

    fun notifyPc(message: String) {
        if (connected) session?.outgoing?.offer(NOTIFY to message.toByteArray())
    }

    /** Pide al PC audio comprimido o sin comprimir. */
    fun applyCodec() {
        if (connected) session?.outgoing?.offer(CONTROL to codec())
    }

    private fun codec() = "CODEC ${if (prefs.getInt("codec", 0) == 1) "opus" else "pcm"}".toByteArray()

    /** Pone un archivo en la cola de envío al PC. */
    fun upload(uri: Uri) {
        val s = session
        val (name, total) = describe(this, uri)
        val item = Transfer(name, false).also {
            it.total = total
            Transfer.add(it)
        }
        if (s == null || !connected) return item.fail("no hay conexión con el PC")
        uploads.execute {
            if (item.cancelled) return@execute item.fail("cancelado")
            item.state = Transfer.ACTIVE
            runCatching {
                sendFile(this, uri, item) {
                    var sent = false
                    while (!sent && s.running && connected && session === s) {
                        sent = s.outgoing.offer(FILE to it, 200, TimeUnit.MILLISECONDS)
                    }
                    sent
                }
            }.onSuccess { item.state = Transfer.DONE }.onFailure { item.fail(it.message ?: "error") }
        }
    }

    private fun vibrate() {
        getSystemService(Vibrator::class.java)
            .vibrate(VibrationEffect.createWaveform(longArrayOf(0, 300, 150, 300), -1))
    }

    /** Evento de ratón o teclado. */
    fun input(event: String) {
        if (connected) session?.outgoing?.offer(INPUT to event.toByteArray())
    }

    private fun deviceId(): String = prefs.getString("id", null)
        ?: UUID.randomUUID().toString().also { prefs.edit().putString("id", it).apply() }

    /** Reintenta con espera incremental hasta que se detenga. */
    private fun connectLoop(s: Session) {
        var wait = 500L
        while (s.running) {
            try {
                converse(s) { wait = 500L }
            } catch (e: Exception) {
                if (s.running) {
                    status = "Sin conexión, reintentando..."
                    detail = if (prefs.getInt("usb", 0) == 1) {
                        "Revisa el cable y la depuración USB"
                    } else {
                        "Comprueba la IP, el firewall y que el servicio del PC esté activo"
                    }
                }
            }
            if (s.running && !connected && prefs.getInt("usb", 0) == 0) relocate()
            if (session === s) {
                connected = false
                applyModules()
            }
            if (s.running) Thread.sleep(wait)
            wait = minOf(wait * 2, 5000L)
        }
    }

    private fun relocate() {
        val pin = prefs.getString("pin", null) ?: return
        val pc = Discovery.search().firstOrNull { it.pin == pin } ?: return
        if (pc.host != prefs.getString("host", "")) prefs.edit().putString("host", pc.host).apply()
    }

    private fun converse(s: Session, ready: () -> Unit) {
        val usb = prefs.getInt("usb", 0) == 1
        val host = if (usb) "127.0.0.1" else prefs.getString("host", "") ?: ""
        Tls(host).use { link ->
            val pin = prefs.getString("pin", null)
            if (pin == null) {
                pendingPin = link.pin
                status = "Confirma la huella del PC"
                detail = ""
                s.close()
                return
            }
            if (pin != link.pin) {
                status = "La identidad del PC no coincide"
                detail = "No se envió nada. Si reinstalaste el PC, pulsa «Olvidar este PC»"
                s.close()
                return
            }
            val token = prefs.getString("token", null)
            val id = deviceId()
            val hello = if (token != null) {
                "HELLO $token $id"
            } else {
                "PAIR ${prefs.getString("code", "")} $id ${Build.MODEL.take(40)}"
            }
            link.send(CONTROL, hello.toByteArray())
            val reply = String(link.receive().second).split(' ')
            if (reply[0] != "OK" || reply.size != 3) {
                status = if (reply[0] == "BUSY") "El PC ya está en uso" else "El PC rechazó la conexión"
                detail = if (token == null) "Desconecta y escribe el código actual" else
                    "Si borraste este teléfono en el PC, pulsa «Olvidar este PC»"
                // Insistir con un código malo agotaría los intentos del PC.
                if (reply[0] != "BUSY") s.close()
                return
            }
            prefs.edit().putString("token", reply[1]).remove("code").apply()
            s.key = SecretKeySpec(reply[2].chunked(2).map { it.toInt(16).toByte() }.toByteArray(), "AES")
            s.counter = 0
            s.expected = null
            s.outgoing.clear()
            s.lastAudio = System.currentTimeMillis()
            val socket = if (usb) null else DatagramSocket()
            s.pc = InetSocketAddress(host, PORT)
            s.udp = socket
            s.link = link
            if (!usb) link.waitForever()
            connected = true
            status = "Conectado"
            detail = if (usb) "Por USB · cifrado" else "Por Wi-Fi · cifrado"
            ready()
            applyModules()
            applyCodec()
            val incoming = IncomingFile(this)
            val writer = thread { write(s, link, usb) }
            val listener = socket?.let { thread { listen(s, it) } }
            try {
                while (s.running) {
                    val (type, data) = link.receive()
                    when {
                        type == AUDIO && data.size == 8 + CHUNK ->
                            s.push(ByteBuffer.wrap(data).long, data.copyOfRange(8, data.size))
                        type == AUDIO_OPUS && data.size > 8 ->
                            s.push(ByteBuffer.wrap(data).long, s.decode(data.copyOfRange(8, data.size)))
                        type == FILE -> incoming.accept(data)
                        type == VIBRATE && data.isEmpty() -> vibrate()
                        type == VIBRATE && data.size == 4 -> Gamepad.rumble(
                            this, data[0].toInt() and 0xff, data[1].toInt() and 0xff,
                            (data[2].toInt() and 0xff shl 8) or (data[3].toInt() and 0xff)
                        )
                    }
                }
            } finally {
                incoming.cancel("se perdió la conexión")
                Gamepad.rumble(this, 0, 0, 0)
                s.link = null
                s.udp = null
                socket?.close()
                writer.interrupt()
                listener?.join(500)
            }
        }
    }

    /** Único hilo que escribe en TLS; además vigila que siga llegando audio. */
    private fun write(s: Session, link: Tls, usb: Boolean) {
        var lastPing = 0L
        try {
            while (s.running && s.link === link) {
                val message = s.outgoing.poll(100, TimeUnit.MILLISECONDS)
                if (message != null) link.send(message.first, message.second)
                val now = System.currentTimeMillis()
                if (now - lastPing >= 1000) {
                    lastPing = now
                    link.send(CONTROL, "PING".toByteArray())
                    if (!usb) s.sendUdp(PING, ByteArray(0))
                    detail = (if (usb) "Por USB" else "Por Wi-Fi") +
                        " · cifrado · buffer ${s.audio.size * 5} ms · perdidos ${s.lost}"
                }
                if (now - s.lastAudio > 5000) break
            }
        } catch (e: InterruptedException) {
            return
        } catch (e: Exception) {
            // La conexión se cerró: la lectura fallará y se reintentará.
        }
        runCatching { link.close() }
    }

    private fun listen(s: Session, socket: DatagramSocket) {
        val buffer = ByteArray(2048)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
        while (s.running && !socket.isClosed) {
            try {
                val packet = DatagramPacket(buffer, buffer.size)
                socket.receive(packet)
                val type = buffer[0].toInt()
                if (packet.length < 9 + 16 || (type != AUDIO && type != AUDIO_OPUS)) continue
                val counter = ByteBuffer.wrap(buffer, 1, 8).long
                cipher.init(Cipher.DECRYPT_MODE, s.key, s.nonce(0, counter))
                cipher.updateAAD(byteArrayOf(type.toByte()))
                val sound = cipher.doFinal(buffer, 9, packet.length - 9)
                if (type == AUDIO_OPUS) s.push(counter, s.decode(sound)) else if (sound.size == CHUNK) s.push(counter, sound)
            } catch (e: Exception) {
                // Paquete no auténtico o socket cerrado.
            }
        }
    }

    /** Paquetes de 5 ms en reserva según la calidad elegida. */
    private fun target() = intArrayOf(4, 8, 16, 32)[prefs.getInt("latency2", 2).coerceIn(0, 3)]

    private fun play(s: Session) {
        val min = AudioTrack.getMinBufferSize(48000, AudioFormat.CHANNEL_OUT_STEREO, AudioFormat.ENCODING_PCM_16BIT)
        val track = AudioTrack.Builder()
            .setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                    .build()
            )
            .setAudioFormat(
                AudioFormat.Builder()
                    .setSampleRate(48000)
                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                    .setChannelMask(AudioFormat.CHANNEL_OUT_STEREO)
                    .build()
            )
            .setBufferSizeInBytes(maxOf(min, CHUNK * 8))
            .setPerformanceMode(AudioTrack.PERFORMANCE_MODE_LOW_LATENCY)
            .build()
        Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
        try {
            // Empieza con 10 ms en el dispositivo y solo crece si se queda sin datos.
            var frames = 480
            var underruns = 0
            track.setBufferSizeInFrames(frames)
            track.play()
            var buffering = true
            var output = 0
            val speaker = getSystemService(AudioManager::class.java)
                .getDevices(AudioManager.GET_DEVICES_OUTPUTS)
                .firstOrNull { it.type == AudioDeviceInfo.TYPE_BUILTIN_SPEAKER }
            var level = 0f // promedio de paquetes en cola
            while (s.running) {
                val target = target()
                val wanted = prefs.getInt("output", 0)
                if (wanted != output) {
                    output = wanted
                    track.setPreferredDevice(if (wanted == 1) speaker else null)
                }
                if (buffering) {
                    if (s.audio.size < target) {
                        Thread.sleep(5)
                        continue
                    }
                    buffering = false
                    level = target.toFloat()
                }
                if (track.underrunCount > underruns) {
                    underruns = track.underrunCount
                    if (frames < 1920) {
                        frames += 240
                        track.setBufferSizeInFrames(frames)
                    }
                }
                val data = s.audio.poll(50, TimeUnit.MILLISECONDS)
                if (data == null) {
                    buffering = true
                    continue
                }
                while (s.audio.size > target * 3) s.audio.poll()
                // Deriva de reloj: se quita o repite una sola muestra, casi inaudible.
                level += (s.audio.size - level) * 0.02f
                val margin = maxOf(2, target / 4)
                if (level > target + margin) {
                    track.write(data, 0, data.size - FRAME)
                } else {
                    track.write(data, 0, data.size)
                    if (level < target - margin) track.write(data, data.size - FRAME, FRAME)
                }
            }
        } finally {
            track.release()
        }
    }

    private fun notification(): Notification {
        getSystemService(NotificationManager::class.java).createNotificationChannel(
            NotificationChannel("audio", "Conexión", NotificationManager.IMPORTANCE_LOW)
        )
        val open = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE
        )
        val stop = PendingIntent.getService(
            this, 1, Intent(this, BridgeService::class.java).setAction(STOP), PendingIntent.FLAG_IMMUTABLE
        )
        val active = listOfNotNull("micrófono".takeIf { wantMic }, "cámara".takeIf { wantCamera })
        return Notification.Builder(this, "audio")
            .setContentTitle(if (connected) "Conectado con tu PC" else "PhoneBridge: sin conexión")
            .setContentText(if (active.isEmpty()) "" else "En uso: ${active.joinToString(" y ")}")
            .setSmallIcon(android.R.drawable.ic_media_play)
            .setContentIntent(open)
            .addAction(Notification.Action.Builder(null, "Desconectar", stop).build())
            .build()
    }

    @Suppress("DEPRECATION")
    private fun acquireLocks() {
        if (wakeLock?.isHeld == true) return
        wakeLock = getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "phonebridge:audio")
            .apply { acquire() }
        wifiLock = applicationContext.getSystemService(WifiManager::class.java)
            .createWifiLock(WifiManager.WIFI_MODE_FULL_LOW_LATENCY, "phonebridge:audio")
            .apply { acquire() }
    }

    override fun onDestroy() {
        session?.let {
            it.close()
            // Cerrar en otro hilo: la red no se puede usar en el principal.
            val link = it.link
            thread { runCatching { link?.close() } }
        }
        session = null
        connected = false
        wantMic = false
        wantCamera = false
        wantSensors = false
        applyModules()
        wakeLock?.let { if (it.isHeld) it.release() }
        wifiLock?.let { if (it.isHeld) it.release() }
        instance = null
        status = "Desconectado"
        detail = ""
        super.onDestroy()
    }
}
