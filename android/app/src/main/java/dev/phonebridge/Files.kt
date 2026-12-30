package dev.phonebridge

import android.content.ContentValues
import android.content.Context
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import android.provider.OpenableColumns
import java.io.OutputStream
import java.nio.ByteBuffer

private const val BEGIN = 0
private const val DATA = 1
private const val END = 2
private const val PIECE = 32 * 1024

/** Archivo que llega del PC; se guarda en Descargas/PhoneBridge. */
class IncomingFile(private val context: Context) {
    private var uri: Uri? = null
    private var out: OutputStream? = null
    private var left = 0L
    private var name = ""

    /** Devuelve un texto cuando hay algo que contar al usuario. */
    fun accept(data: ByteArray): String? = try {
        when (data.firstOrNull()?.toInt()) {
            BEGIN -> begin(data)
            DATA -> {
                out?.let {
                    left -= data.size - 1
                    check(left >= 0) { "sobran datos" }
                    it.write(data, 1, data.size - 1)
                }
                null
            }
            END -> finish()
            else -> null
        }
    } catch (e: Exception) {
        cancel()
        "No se pudo recibir el archivo: ${e.message}"
    }

    private fun begin(data: ByteArray): String {
        cancel()
        left = ByteBuffer.wrap(data, 1, 8).long
        name = String(data, 9, data.size - 9).substringAfterLast('/').substringAfterLast('\\')
            .trim('.', ' ').ifEmpty { "archivo" }
        val values = ContentValues().apply {
            put(MediaStore.Downloads.DISPLAY_NAME, name)
            put(MediaStore.Downloads.RELATIVE_PATH, "${Environment.DIRECTORY_DOWNLOADS}/PhoneBridge")
            put(MediaStore.Downloads.IS_PENDING, 1)
        }
        uri = context.contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
        out = context.contentResolver.openOutputStream(checkNotNull(uri) { "sin acceso a Descargas" })
        return "Recibiendo $name..."
    }

    private fun finish(): String? {
        val target = uri ?: return null
        check(left == 0L) { "archivo incompleto" }
        out?.close()
        out = null
        uri = null
        context.contentResolver.update(target, ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }, null, null)
        return "Recibido en Descargas/PhoneBridge: $name"
    }

    /** Borra lo que quedó a medias. */
    fun cancel() {
        runCatching { out?.close() }
        uri?.let { runCatching { context.contentResolver.delete(it, null, null) } }
        out = null
        uri = null
    }
}

/** Lee el archivo elegido y entrega los mensajes para enviarlo. [send] devuelve false si se cortó. */
fun sendFile(context: Context, uri: Uri, send: (ByteArray) -> Boolean): String {
    var name = "archivo"
    var size = -1L
    context.contentResolver.query(uri, null, null, null, null)?.use {
        if (it.moveToFirst()) {
            val n = it.getColumnIndex(OpenableColumns.DISPLAY_NAME)
            val s = it.getColumnIndex(OpenableColumns.SIZE)
            if (n >= 0) name = it.getString(n) ?: name
            if (s >= 0 && !it.isNull(s)) size = it.getLong(s)
        }
    }
    check(size >= 0) { "no se conoce el tamaño del archivo" }
    val title = name.toByteArray()
    check(send(ByteBuffer.allocate(9 + title.size).put(BEGIN.toByte()).putLong(size).put(title).array())) {
        "se perdió la conexión"
    }
    context.contentResolver.openInputStream(uri)!!.use { input ->
        val buffer = ByteArray(PIECE + 1)
        buffer[0] = DATA.toByte()
        while (true) {
            val n = input.read(buffer, 1, PIECE)
            if (n < 0) break
            check(send(buffer.copyOf(n + 1))) { "se perdió la conexión" }
        }
    }
    check(send(byteArrayOf(END.toByte()))) { "se perdió la conexión" }
    return name
}
