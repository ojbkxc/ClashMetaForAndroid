package com.github.kr328.clash.service.clash.module

import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.getSystemService
import com.github.kr328.clash.common.compat.getColorCompat
import com.github.kr328.clash.common.compat.pendingIntentFlags
import com.github.kr328.clash.common.constants.Components
import com.github.kr328.clash.common.constants.Intents
import com.github.kr328.clash.core.Clash
import com.github.kr328.clash.core.util.trafficDownload
import com.github.kr328.clash.core.util.trafficUpload
import com.github.kr328.clash.service.R
import com.github.kr328.clash.service.StatusProvider
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.selects.onTimeout
import kotlinx.coroutines.selects.select

class DynamicNotificationModule(service: Service) : Module<Unit>(service) {
    private val defaultTitle: CharSequence =
        service.applicationInfo.loadLabel(service.packageManager)
            .takeIf { it.isNotBlank() }
            ?: service.getText(R.string.clash_meta_for_android)

    private val builder = NotificationCompat.Builder(service, StaticNotificationModule.CHANNEL_ID)
        .setSmallIcon(R.drawable.ic_logo_service)
        .setOngoing(true)
        .setColor(service.getColorCompat(R.color.color_clash))
        .setOnlyAlertOnce(true)
        .setShowWhen(false)
        .setContentTitle(defaultTitle)
        .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
        .setContentIntent(
            PendingIntent.getActivity(
                service,
                R.id.nf_clash_status,
                Intent().setComponent(Components.MAIN_ACTIVITY)
                    .setFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP),
                pendingIntentFlags(PendingIntent.FLAG_UPDATE_CURRENT)
            )
        )
        .addAction(
            0,
            service.getText(R.string.disconnect),
            PendingIntent.getBroadcast(
                service,
                R.id.nf_clash_stop,
                Intent(Intents.ACTION_CLASH_REQUEST_STOP).setPackage(service.packageName),
                pendingIntentFlags(PendingIntent.FLAG_UPDATE_CURRENT)
            )
        )

    private val notificationManager = NotificationManagerCompat.from(service)

    private data class TrafficSample(val speed: Long, val total: Long)
    private data class NotificationText(val title: CharSequence, val content: String, val subtext: String?)

    @OptIn(ExperimentalCoroutinesApi::class)
    override suspend fun run() {
        val powerManager = service.getSystemService<PowerManager>()

        val screenToggle = receiveBroadcast(requireSelf = false, capacity = Channel.CONFLATED) {
            addAction(Intent.ACTION_SCREEN_ON)
            addAction(Intent.ACTION_SCREEN_OFF)
        }

        val profileChanged = receiveBroadcast(capacity = Channel.CONFLATED) {
            addAction(Intents.ACTION_CLASH_STARTED)
            addAction(Intents.ACTION_PROFILE_LOADED)
        }
        var interactive = powerManager?.isInteractive ?: true
        var lastSample: TrafficSample? = null
        var lastText: NotificationText? = null

        fun publish() {
            // Do not replace the loading notification before service readiness.
            val profileName = StatusProvider.currentProfile ?: return
            val title = profileName.takeIf { it.isNotBlank() } ?: defaultTitle
            val text = if (interactive) {
                val sample = TrafficSample(Clash.queryTrafficNow(), Clash.queryTrafficTotal())
                if (lastSample == sample && lastText?.title == title) return
                lastSample = sample
                NotificationText(
                    title,
                    service.getString(
                        R.string.clash_notification_content,
                        "${sample.speed.trafficUpload()}/s", "${sample.speed.trafficDownload()}/s"
                    ),
                    service.getString(
                        R.string.clash_notification_content,
                        sample.total.trafficUpload(), sample.total.trafficDownload()
                    )
                )
            } else {
                // Stop sampling with the screen off and remove old instant speeds.
                lastSample = null
                NotificationText(title, service.getString(R.string.running), null)
            }
            if (lastText == text) return
            notificationManager.notify(
                R.id.nf_clash_status,
                builder.setContentTitle(text.title).setContentText(text.content).setSubText(text.subtext).build()
            )
            lastText = text
        }

        publish()
        while (true) {
            select<Unit> {
                screenToggle.onReceive {
                    val next = powerManager?.isInteractive ?: (it.action == Intent.ACTION_SCREEN_ON)
                    if (next != interactive) {
                        interactive = next
                        publish()
                    }
                }
                profileChanged.onReceive { publish() }
                if (interactive && StatusProvider.currentProfile != null) {
                    onTimeout(1000L) { publish() }
                }
            }
        }
    }
}
