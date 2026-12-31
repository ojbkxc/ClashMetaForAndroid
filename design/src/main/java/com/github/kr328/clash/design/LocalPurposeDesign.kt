package com.github.kr328.clash.design

import android.content.Context
import android.content.res.ColorStateList
import android.view.View
import android.widget.FrameLayout
import androidx.appcompat.widget.PopupMenu
import androidx.core.view.ViewCompat
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import com.github.kr328.clash.design.component.LocalPurposeRouteSheet
import com.github.kr328.clash.design.component.LocalAppRoutePanel
import com.github.kr328.clash.design.model.LocalAppRoutes
import com.github.kr328.clash.design.model.LocalAppItem
import com.github.kr328.clash.design.util.limitReadableWidth
import com.github.kr328.clash.design.util.resolveThemedColor
import com.github.kr328.clash.design.databinding.DesignLocalPurposeBinding
import com.github.kr328.clash.design.model.LocalPurposeRoutes
import com.github.kr328.clash.design.util.applyFrom
import com.github.kr328.clash.design.util.layoutInflater
import com.github.kr328.clash.design.util.root

/** Dedicated rule-routing page; the offline recovery sheet retains the same editor model. */
class LocalPurposeDesign(context: Context) : Design<LocalPurposeDesign.Request>(context) {
    sealed class Request {
        object Refresh : Request()
        object AppRouting : Request()
        object AppTab : Request()
        object AppRefresh : Request()
        data class AppSave(val snapshot: LocalAppRoutes, val packageName: String, val group: String, val reset:Boolean) : Request()
        data class Save(val snapshot: LocalPurposeRoutes, val purpose: String, val group: String) : Request()
    }

    private val binding = DesignLocalPurposeBinding.inflate(context.layoutInflater, context.root, false)
    override val root: View get() = binding.root

    private val tabSelectedBg = ColorStateList.valueOf(context.resolveThemedColor(R.attr.colorPrimaryButtonBg))
    private val tabSelectedText = context.resolveThemedColor(R.attr.colorPrimaryButtonText)
    private val tabIdleBg = ColorStateList.valueOf(context.resolveThemedColor(R.attr.colorSubtlePill))
    private val tabIdleText = context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)
    private var websiteBusy = true
    private var appBusy = false

    private fun updateRefreshState() {
        val busy = if (isAppTab) appBusy else websiteBusy
        binding.pageRefresh.isEnabled = !busy
        binding.pageRefresh.alpha = if (busy) .55f else 1f
    }

    private val panel: LocalPurposeRouteSheet = LocalPurposeRouteSheet(context,
        refresh = { if (!requests.trySend(Request.Refresh).isSuccess) showFailure() },
        save = { snapshot, purpose, group ->
            if (!requests.trySend(Request.Save(snapshot, purpose, group)).isSuccess) showFailure()
        },
        fullPage = true,
        onBusyChanged = { busy ->
            websiteBusy = busy
            updateRefreshState()
        })

    var isAppTab: Boolean = false
        private set
    private val websiteContent by lazy { panel.pageContent() }
    private val appPanel = LocalAppRoutePanel(
        context = context,
        scope = this,
        save = { snapshot, packageName, group, reset ->
            if (!requests.trySend(Request.AppSave(snapshot, packageName, group, reset)).isSuccess)
                appPanelFailure()
        },
        onBusyChanged = { busy ->
            appBusy = busy
            updateRefreshState()
        },
    )
    private fun appPanelFailure() { appPanel.update(null, failed = true) }

    private fun selectAppTab(app: Boolean) {
        if (isAppTab == app || panel.savePending || appPanel.saving) return
        isAppTab = app
        websiteContent.visibility = if (app) View.GONE else View.VISIBLE
        appPanel.visibility = if (app) View.VISIBLE else View.GONE
        renderTab()
        updateRefreshState()
        requests.trySend(if (app) Request.AppTab else Request.Refresh)
    }

    private fun renderTab() {
        for ((button, chosen) in listOf(binding.pageApps to isAppTab, binding.pageWebsites to !isAppTab)) {
            button.isSelected = chosen
            button.backgroundTintList = if (chosen) tabSelectedBg else tabIdleBg
            button.setTextColor(if (chosen) tabSelectedText else tabIdleText)
            ViewCompat.setStateDescription(button, context.getString(
                if (chosen) R.string.local_purpose_choice_selected else R.string.not_selected
            ))
        }
    }

    fun updateApps(snapshot: LocalAppRoutes?, catalog:List<LocalAppItem>? = null, failed:Boolean = false, highlight:String? = null) =
        appPanel.update(snapshot,catalog,failed,highlight)
    fun invalidateApps() = appPanel.invalidatePolicy()

    init {
        binding.self = this
        binding.activityBarLayout.applyFrom(context)
        binding.purposeTabs.limitReadableWidth()
        binding.purposePageContent.addView(websiteContent, FrameLayout.LayoutParams(-1, -1))
        binding.purposePageContent.addView(appPanel.apply { visibility = View.GONE }, FrameLayout.LayoutParams(-1,-1))
        binding.pageApps.setOnClickListener { selectAppTab(true) }
        binding.pageWebsites.setOnClickListener { selectAppTab(false) }
        renderTab()
        updateRefreshState()
        binding.pageRefresh.setOnClickListener {
            if (isAppTab) requests.trySend(Request.AppRefresh) else panel.requestRefresh()
        }
        binding.pageMore.setOnClickListener { anchor ->
            PopupMenu(context, anchor).apply {
                val reset = menu.add(if (isAppTab) R.string.local_app_reset else R.string.local_purpose_reset_all)
                reset.isEnabled = if (isAppTab) appPanel.canReset else panel.canResetAll
                reset.setOnMenuItemClickListener {
                    if (isAppTab) appPanel.reset() else panel.requestResetAll()
                    true
                }
                menu.add(R.string.app_vpn_scope_title).setOnMenuItemClickListener {
                    requests.trySend(Request.AppRouting)
                    true
                }
                menu.add(R.string.local_purpose_help_title).setOnMenuItemClickListener {
                    MaterialAlertDialogBuilder(context)
                        .setTitle(R.string.local_purpose_help_title)
                        .setMessage(R.string.local_purpose_explanation)
                        .setPositiveButton(android.R.string.ok, null)
                        .show()
                    true
                }
                show()
            }
        }
    }

    val savePending: Boolean get() = panel.savePending || appPanel.saving
    fun update(snapshot: LocalPurposeRoutes, savedPurpose: String? = null): Unit {
        panel.update(snapshot, savedPurpose)
    }
    fun showFailure(): Unit { panel.showFailure() }
}
