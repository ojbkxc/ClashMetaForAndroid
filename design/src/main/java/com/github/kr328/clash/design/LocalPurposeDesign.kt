package com.github.kr328.clash.design

import android.content.Context
import android.view.View
import android.widget.FrameLayout
import com.github.kr328.clash.design.component.LocalPurposeRouteSheet
import com.github.kr328.clash.design.databinding.DesignLocalPurposeBinding
import com.github.kr328.clash.design.model.LocalPurposeRoutes
import com.github.kr328.clash.design.util.applyFrom
import com.github.kr328.clash.design.util.layoutInflater
import com.github.kr328.clash.design.util.root

/** Dedicated rule-routing page; the offline recovery sheet retains the same editor model. */
class LocalPurposeDesign(context: Context) : Design<LocalPurposeDesign.Request>(context) {
    sealed class Request {
        object Refresh : Request()
        data class Save(val snapshot: LocalPurposeRoutes, val purpose: String, val group: String) : Request()
    }

    private val binding = DesignLocalPurposeBinding.inflate(context.layoutInflater, context.root, false)
    override val root: View get() = binding.root

    private val panel: LocalPurposeRouteSheet = LocalPurposeRouteSheet(context,
        refresh = { if (!requests.trySend(Request.Refresh).isSuccess) showFailure() },
        save = { snapshot, purpose, group ->
            if (!requests.trySend(Request.Save(snapshot, purpose, group)).isSuccess) showFailure()
        },
        fullPage = true,
        onBusyChanged = { busy ->
            binding.pageRefresh.isEnabled = !busy
            binding.pageRefresh.alpha = if (busy) .55f else 1f
        })

    init {
        binding.self = this
        binding.activityBarLayout.applyFrom(context)
        binding.purposePageContent.addView(panel.pageContent(), FrameLayout.LayoutParams(-1, -1))
        binding.pageRefresh.setOnClickListener { panel.requestRefresh() }
    }

    fun update(snapshot: LocalPurposeRoutes): Unit { panel.update(snapshot) }
    fun showFailure(): Unit { panel.showFailure() }
}
