package dev.phonebridge

import java.io.DataInputStream
import java.io.DataOutputStream
import java.net.InetSocketAddress
import java.net.Socket
import java.security.MessageDigest
import java.security.SecureRandom
import java.security.cert.X509Certificate
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLSocket
import javax.net.ssl.X509TrustManager

const val PORT = 8765
const val CONTROL = 1
const val AUDIO = 2
const val MIC = 3
const val CAMERA = 4
const val INPUT = 5
const val SENSOR = 6
const val AUDIO_OPUS = 7
const val FILE = 8
const val NOTIFY = 10
const val VIBRATE = 11
const val PING = 9

private fun ByteArray.hex() = joinToString("") { "%02x".format(it) }

/**
 * Conexión TLS con el PC. El certificado es autofirmado: no se valida contra autoridades,
 * sino que se compara su huella con la que el usuario confirmó. No se envía nada antes.
 */
class Tls(host: String) : AutoCloseable {
    private val socket: SSLSocket
    private val input: DataInputStream
    private val output: DataOutputStream

    /** SHA-256 completo del certificado del PC. */
    val pin: String

    init {
        val accept = object : X509TrustManager {
            override fun checkClientTrusted(chain: Array<X509Certificate>, type: String) {}
            override fun checkServerTrusted(chain: Array<X509Certificate>, type: String) {}
            override fun getAcceptedIssuers() = arrayOf<X509Certificate>()
        }
        val context = SSLContext.getInstance("TLS")
        context.init(null, arrayOf(accept), SecureRandom())
        val raw = Socket()
        raw.connect(InetSocketAddress(host, PORT), 3000)
        raw.tcpNoDelay = true
        raw.soTimeout = 5000
        socket = context.socketFactory.createSocket(raw, host, PORT, true) as SSLSocket
        socket.startHandshake()
        val certificate = socket.session.peerCertificates[0].encoded
        pin = MessageDigest.getInstance("SHA-256").digest(certificate).hex()
        input = DataInputStream(socket.inputStream)
        output = DataOutputStream(socket.outputStream.buffered(32 * 1024))
    }

    fun send(type: Int, data: ByteArray) {
        output.writeInt(data.size + 1)
        output.writeByte(type)
        output.write(data)
        output.flush()
    }

    fun receive(): Pair<Int, ByteArray> {
        val length = input.readInt()
        require(length in 1..100_000) { "mensaje no válido" }
        val type = input.readUnsignedByte()
        return type to ByteArray(length - 1).also { input.readFully(it) }
    }

    /** Sin audio entrante por TLS (Wi-Fi) no hay que esperar datos con límite. */
    fun waitForever() {
        socket.soTimeout = 0
    }

    override fun close() = socket.close()
}

/** La misma huella que muestra el PC. */
fun shortFingerprint(pin: String) = pin.take(16).uppercase().chunked(4).joinToString("-")
