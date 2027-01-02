package com.github.kr328.clash.service.clash.module

import android.app.PendingIntent
import android.app.Service
import android.view.View
import android.widget.RemoteViews
import androidx.core.app.NotificationCompat
import com.github.kr328.clash.service.R

/** The foreground service still owns the same notification id, channel and actions.
 * Only the ready notification's visible content is tightened; no sampling or timers here.
 */
internal object ServiceNotificationContent {
    fun apply(
        service: Service,
        builder: NotificationCompat.Builder,
        title: CharSequence,
        content: CharSequence,
        total: CharSequence?,
        disconnect: PendingIntent
    ): NotificationCompat.Builder {
        // Native title and content remain available to the system and accessibility.
        builder.setContentTitle(title).setContentText(content)
        val config = service.resources.configuration
        // The Android system can cap collapsed custom content at 48 dp. Keep the
        // native template on very narrow screens/large accessibility text.
        if (!useCompactNotification(config.screenWidthDp, config.fontScale)) {
            return builder.setStyle(null)
                .setCustomContentView(null)
                .setCustomBigContentView(null)
                .setSubText(total)
        }

        // Build fresh RemoteViews only when the caller's existing dedup publishes;
        // reusing and appending RemoteViews actions would grow each notification.
        val compact = RemoteViews(service.packageName, R.layout.notification_service_compact).apply {
            // The compact row prioritizes current traffic or running status;
            // a long profile title is retained in the expanded view, only.
            setTextViewText(R.id.notification_service_content, content.toString().replace('\t', ' '))
            setTextViewText(R.id.notification_service_disconnect, service.getText(R.string.disconnect))
            setContentDescription(R.id.notification_service_disconnect, service.getText(R.string.disconnect))
            setOnClickPendingIntent(R.id.notification_service_disconnect, disconnect)
        }
        val expanded = RemoteViews(service.packageName, R.layout.notification_service_expanded).apply {
            setTextViewText(R.id.notification_service_title, title)
            setTextViewText(R.id.notification_service_content, content)
            setTextViewText(R.id.notification_service_total, total ?: "")
            setViewVisibility(R.id.notification_service_total, if (total == null) View.GONE else View.VISIBLE)
        }
        // Android 12+ retains the mandatory system header and expand affordance.
        // Expanded content relies on the existing native Disconnect action rather
        // than repeating the compact custom button a second time.
        return builder.setStyle(NotificationCompat.DecoratedCustomViewStyle())
            .setCustomContentView(compact)
            .setCustomBigContentView(expanded)
            .setSubText(null)
    }
}
