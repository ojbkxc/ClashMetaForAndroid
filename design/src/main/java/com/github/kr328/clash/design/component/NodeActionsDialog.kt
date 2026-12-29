package com.github.kr328.clash.design.component

import android.content.Context
import android.view.View
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import androidx.appcompat.app.AlertDialog
import androidx.core.widget.NestedScrollView
import com.github.kr328.clash.design.R
import kotlin.math.roundToInt

/** The share button is absent until a non-secret capability query has succeeded. */
internal class NodeActionsDialog(
    private val context: Context,
    name: String,
    directTest: Boolean,
    latencyDetails: String,
    private val speedTest: () -> Unit,
    private val share: () -> Unit,
    private val onDismiss: () -> Unit,
) {
    private val density = context.resources.displayMetrics.density
    private fun dp(value: Int) = (value * density).roundToInt()

    private val status = TextView(context).apply {
        setText(R.string.node_share_checking)
        textSize = 14f
        setPaddingRelative(dp(4), dp(8), dp(4), dp(8))
        accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
    }
    private val speed = Button(context).apply {
        setText(if (directTest) R.string.route_test_node_latency else R.string.node_share_group_test)
        isAllCaps = false
        minimumHeight = dp(48)
        setOnClickListener { speedTest() }
    }
    private val shareButton = Button(context).apply {
        setText(R.string.node_share_action)
        isAllCaps = false
        minimumHeight = dp(48)
        visibility = View.GONE
        setOnClickListener { share() }
    }
    private val body = LinearLayout(context).apply {
        orientation = LinearLayout.VERTICAL
        setPaddingRelative(dp(20), dp(8), dp(20), dp(12))
        addView(TextView(context).apply {
            text = name
            textSize = 16f
            maxLines = 2
            ellipsize = android.text.TextUtils.TruncateAt.END
            setPaddingRelative(dp(4), dp(8), dp(4), dp(8))
        })
        if (latencyDetails.isNotBlank()) addView(TextView(context).apply {
            text = latencyDetails
            textSize = 14f
            setPaddingRelative(dp(4), 0, dp(4), dp(8))
        })
        addView(speed)
        addView(shareButton)
        addView(status)
    }
    private val dialog = AlertDialog.Builder(context)
        .setTitle(R.string.node_actions_title)
        .setView(NestedScrollView(context).apply { addView(body) })
        .setNegativeButton(android.R.string.cancel, null)
        .create().apply { setOnDismissListener { onDismiss() } }

    val isShowing get() = dialog.isShowing
    fun show() = dialog.show()
    fun dismiss() = dialog.dismiss()

    fun capability(available: Boolean) {
        shareButton.visibility = if (available) View.VISIBLE else View.GONE
        status.setText(if (available) R.string.node_share_available else R.string.node_share_unavailable)
    }

    fun exporting() {
        speed.isEnabled = false
        shareButton.isEnabled = false
        status.setText(R.string.node_share_generating)
    }

    fun failed() {
        speed.isEnabled = true
        shareButton.visibility = View.GONE
        status.setText(R.string.node_share_expired)
    }
}
