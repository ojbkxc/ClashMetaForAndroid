package com.github.kr328.clash

import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import com.github.kr328.clash.design.AboutDesign
import com.github.kr328.clash.design.ui.ToastDuration
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.isActive
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.withContext
import com.github.kr328.clash.design.R as DesignR

class AboutActivity : BaseActivity<AboutDesign>() {
    override suspend fun main() {
        val engineLabel = when (ReleasePolicy.Engine.fromId(BuildConfig.CORE_ENGINE)) {
            ReleasePolicy.Engine.GO -> "Mihomo · Go"
            ReleasePolicy.Engine.RUST -> if (BuildConfig.PURE_RUST) "Meow · 纯 Rust" else "Meow · Rust"
            null -> BuildConfig.CORE_ENGINE
        }
        val design = AboutDesign(this, "${BuildConfig.VERSION_NAME} (${BuildConfig.VERSION_CODE}) · $engineLabel")
        setContentDesign(design)
        while (isActive) {
            select<Unit> {
                events.onReceive { }
                design.requests.onReceive {
                    when (it) {
                        AboutDesign.Request.Privacy ->
                            showDocument(design, DesignR.string.settings_about_privacy, R.raw.about_privacy_policy)
                        AboutDesign.Request.License ->
                            showDocument(design, DesignR.string.settings_about_license, R.raw.about_license)
                        AboutDesign.Request.Notices ->
                            showDocument(design, DesignR.string.settings_about_notices, R.raw.about_notice)
                        AboutDesign.Request.Source -> {
                            try {
                                startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(SOURCE_URL)))
                            } catch (_: ActivityNotFoundException) {
                                design.showToast(DesignR.string.ph_link_unavailable, ToastDuration.Long)
                            } catch (_: SecurityException) {
                                design.showToast(DesignR.string.ph_link_unavailable, ToastDuration.Long)
                            }
                        }
                    }
                }
            }
        }
    }

    private suspend fun showDocument(design: AboutDesign, title: Int, document: Int) {
        val content = try {
            withContext(Dispatchers.IO) {
                resources.openRawResource(document).bufferedReader(Charsets.UTF_8).use { it.readText() }
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) {
            design.showToast(DesignR.string.settings_about_document_unavailable, ToastDuration.Long)
            return
        }
        if (!activityStarted || isFinishing || isDestroyed) return
        MaterialAlertDialogBuilder(this)
            .setTitle(title)
            .setMessage(content)
            .setPositiveButton(android.R.string.ok, null)
            .show().findViewById<android.widget.TextView>(android.R.id.message)?.apply {
                textSize = 14f
                setLineSpacing(resources.displayMetrics.density * 2f, 1f)
                setTextIsSelectable(true)
            }
    }

    private companion object {
        const val SOURCE_URL = "https://github.com/ojbkxc/ClashMetaForAndroid"
    }
}
