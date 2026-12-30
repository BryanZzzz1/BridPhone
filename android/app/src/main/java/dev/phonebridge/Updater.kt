package dev.phonebridge

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import java.net.HttpURLConnection
import java.net.URL
import org.json.JSONObject

/** Busca la última versión publicada en GitHub y la instala sin descargar el APK a mano. */
object Updater {
    const val ACTION = "dev.phonebridge.UPDATE"
    private const val LATEST = "https://api.github.com/repos/BryanZzzz1/BridPhone/releases/latest"

    class Release(val version: String, val url: String)

    fun installed(context: Context): String =
        context.packageManager.getPackageInfo(context.packageName, 0).versionName ?: "0"

    private fun open(address: String) = (URL(address).openConnection() as HttpURLConnection).apply {
        connectTimeout = 8000
        readTimeout = 20000
        setRequestProperty("User-Agent", "PhoneBridge")
        check(responseCode == 200) { "GitHub respondió $responseCode" }
    }

    private fun newer(candidate: String, current: String): Boolean {
        val a = candidate.split('.').map { it.toIntOrNull() ?: 0 }
        val b = current.split('.').map { it.toIntOrNull() ?: 0 }
        for (i in 0 until maxOf(a.size, b.size)) {
            val d = a.getOrElse(i) { 0 } - b.getOrElse(i) { 0 }
            if (d != 0) return d > 0
        }
        return false
    }

    /** null si ya está al día. Llamar fuera del hilo principal. */
    fun find(context: Context): Release? {
        val json = JSONObject(open(LATEST).inputStream.bufferedReader().use { it.readText() })
        val version = json.getString("tag_name").removePrefix("v")
        if (!newer(version, installed(context))) return null
        val assets = json.getJSONArray("assets")
        for (i in 0 until assets.length()) {
            val asset = assets.getJSONObject(i)
            val url = asset.getString("browser_download_url")
            if (asset.getString("name") == "PhoneBridge.apk" && url.startsWith("https://github.com/")) {
                return Release(version, url)
            }
        }
        error("La versión $version no incluye el APK")
    }

    /** Descarga directamente a una sesión de instalación. Android pide confirmación al usuario. */
    fun install(context: Context, release: Release) {
        val installer = context.packageManager.packageInstaller
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
        params.setAppPackageName(context.packageName)
        val id = installer.createSession(params)
        try {
            installer.openSession(id).use { session ->
                session.openWrite("app", 0, -1).use { out ->
                    open(release.url).inputStream.use { it.copyTo(out) }
                    session.fsync(out)
                }
                val answer = Intent(context, MainActivity::class.java)
                    .setAction(ACTION)
                    .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
                // Mutable: el instalador añade el resultado.
                val flags = PendingIntent.FLAG_UPDATE_CURRENT or
                    (if (android.os.Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0)
                session.commit(PendingIntent.getActivity(context, id, answer, flags).intentSender)
            }
        } catch (e: Exception) {
            runCatching { installer.abandonSession(id) }
            throw e
        }
    }
}
