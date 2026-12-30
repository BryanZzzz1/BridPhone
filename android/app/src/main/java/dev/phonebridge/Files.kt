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
private const val ABORT = 3
private const val PIECE = 32 * 1024

/** Una transferencia, para mostrarla en la página Archivos. */
class Transfer(@Volatile var name: String, val incoming: Boolean) {
    @Volatile var done = 0L
    @Volatile var total = 0L
    @Volatile var state = WAITING
    @Volatile var error = ""
    @Volatile var cancelled = false

    /** Archivo guardado, para poder abrirlo. */
    @Volatile var saved: Uri? = null

    companion object {
        const val WAITING = 0
        const val ACTIVE = 1
        const val DONE = 2
        const val FAILED = 3

        /** La más reciente primero; se conserva mientras la app siga en memoria. */
        val list = java.util.concurrent.CopyOnWriteArrayList<Transfer>()

        fun add(transfer: Transfer) {
            list.add(0, transfer)
            while (list.size > 30) list.removeAt(list.size - 1)
        }
    }

    fun fail(reason: String) {
        error = reason
        state = FAILED
    }
}

/** Archivo que llega del PC; se guarda en Descargas/PhoneBridge. */
class IncomingFile(private val context: Context) {
    private var uri: Uri? = null
    private var out: OutputStream? = null
    private var left = 0L
    private var name = ""
    private var item: Transfer? = null

    fun accept(data: ByteArray) {
        try {
            when (data.firstOrNull()?.toInt()) {
                BEGIN -> begin(data)
                DATA -> out?.let {
                    left -= data.size - 1
                    check(left >= 0) { "sobran datos" }
                    it.write(data, 1, data.size - 1)
                    item?.let { t -> t.done = t.total - left }
                }
                END -> finish()
                ABORT -> cancel("cancelado en el PC")
            }
        } catch (e: Exception) {
            cancel("${e.message}")
        }
    }

    private fun begin(data: ByteArray) {
        cancel("interrumpido")
        left = ByteBuffer.wrap(data, 1, 8).long
        name = String(data, 9, data.size - 9).substringAfterLast('/').substringAfterLast('\\')
            .trim('.', ' ').ifEmpty { "archivo" }
        item = Transfer(name, true).also {
            it.total = left
            it.state = Transfer.ACTIVE
            Transfer.add(it)
        }
        val values = ContentValues().apply {
            put(MediaStore.Downloads.DISPLAY_NAME, name)
            put(MediaStore.Downloads.RELATIVE_PATH, "${Environment.DIRECTORY_DOWNLOADS}/PhoneBridge")
            put(MediaStore.Downloads.IS_PENDING, 1)
        }
        uri = context.contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
        out = context.contentResolver.openOutputStream(checkNotNull(uri) { "sin acceso a Descargas" })
    }

    private fun finish() {
        val target = uri ?: return
        check(left == 0L) { "archivo incompleto" }
        out?.close()
        out = null
        uri = null
        context.contentResolver.update(target, ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }, null, null)
        item?.let {
            it.saved = target
            it.state = Transfer.DONE
        }
        item = null
    }

    /** Borra lo que quedó a medias. */
    fun cancel(reason: String) {
        runCatching { out?.close() }
        uri?.let { runCatching { context.contentResolver.delete(it, null, null) } }
        out = null
        uri = null
        item?.fail(reason)
        item = null
    }
}

/** Nombre y tamaño de un archivo elegido; -1 si no se conoce. */
fun describe(context: Context, uri: Uri): Pair<String, Long> {
    var name = "archivo"
    var size = -1L
    runCatching {
        context.contentResolver.query(uri, null, null, null, null)?.use {
            if (it.moveToFirst()) {
                val n = it.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                val s = it.getColumnIndex(OpenableColumns.SIZE)
                if (n >= 0) name = it.getString(n) ?: name
                if (s >= 0 && !it.isNull(s)) size = it.getLong(s)
            }
        }
    }
    return name to size
}

/** Lee el archivo y entrega los mensajes para enviarlo. [send] devuelve false si se cortó. */
fun sendFile(context: Context, uri: Uri, item: Transfer, send: (ByteArray) -> Boolean) {
    check(item.total >= 0) { "no se conoce el tamaño del archivo" }
    fun deliver(data: ByteArray) {
        if (item.cancelled || !send(data)) {
            send(byteArrayOf(ABORT.toByte()))
            error(if (item.cancelled) "cancelado" else "se perdió la conexión")
        }
    }
    val title = item.name.toByteArray()
    deliver(ByteBuffer.allocate(9 + title.size).put(BEGIN.toByte()).putLong(item.total).put(title).array())
    context.contentResolver.openInputStream(uri)!!.use { input ->
        val buffer = ByteArray(PIECE + 1)
        buffer[0] = DATA.toByte()
        while (true) {
            val n = input.read(buffer, 1, PIECE)
            if (n < 0) break
            deliver(buffer.copyOf(n + 1))
            item.done += n
        }
    }
    deliver(byteArrayOf(END.toByte()))
}
