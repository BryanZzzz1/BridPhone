package dev.phonebridge

import android.app.Notification
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification

/** Reenvía las notificaciones nuevas al PC, solo si el usuario lo activó y dio el acceso. */
class Notifications : NotificationListenerService() {
    private var last = ""

    override fun onNotificationPosted(posted: StatusBarNotification) {
        val prefs = getSharedPreferences("phonebridge", MODE_PRIVATE)
        if (prefs.getInt("notify", 0) != 1) return
        val n = posted.notification
        if (posted.packageName == packageName || posted.isOngoing) return
        if (n.flags and Notification.FLAG_GROUP_SUMMARY != 0) return
        // Las marcadas como secretas no salen del teléfono.
        if (n.visibility == Notification.VISIBILITY_SECRET) return
        val title = n.extras.getCharSequence(Notification.EXTRA_TITLE)?.toString().orEmpty()
        val body = n.extras.getCharSequence(Notification.EXTRA_TEXT)?.toString().orEmpty()
        if (title.isEmpty() && body.isEmpty()) return
        val app = runCatching {
            packageManager.getApplicationLabel(packageManager.getApplicationInfo(posted.packageName, 0)).toString()
        }.getOrDefault("Teléfono")
        val message = "$app: ${title.take(120)}\n${body.take(200)}"
        if (message == last) return
        last = message
        BridgeService.instance?.notifyPc(message)
    }
}
