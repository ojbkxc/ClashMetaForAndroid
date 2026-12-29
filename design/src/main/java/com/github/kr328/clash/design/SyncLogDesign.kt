package com.github.kr328.clash.design

import android.content.Context
import android.content.DialogInterface
import android.view.View
import com.github.kr328.clash.design.databinding.DesignSyncLogBinding
import com.github.kr328.clash.design.util.applyFrom
import com.github.kr328.clash.design.util.layoutInflater
import com.github.kr328.clash.design.util.limitReadableWidth
import com.github.kr328.clash.design.util.resolveThemedColor
import com.github.kr328.clash.design.util.root
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

class SyncLogDesign(context: Context) : Design<SyncLogDesign.Request>(context) {
    enum class Request {
        Refresh,
        Clear,
        Copy,
    }

    private val binding = DesignSyncLogBinding
        .inflate(context.layoutInflater, context.root, false)

    override val root: View
        get() = binding.root

    suspend fun setLogContent(content: String) {
        withContext(Dispatchers.Main) {
            val display = content.ifBlank { context.getString(R.string.sync_log_empty) }
            if (!android.text.TextUtils.equals(binding.logContent.text, display)) binding.logContent.text = display
            binding.btnCopy.isEnabled = true
            binding.btnClear.isEnabled = content.isNotBlank()
            binding.btnClear.alpha = if (binding.btnClear.isEnabled) 1f else 0.35f
        }
    }

    fun request(request: Request) {
        if (request == Request.Clear) {
            com.google.android.material.dialog.MaterialAlertDialogBuilder(context)
                .setTitle(R.string.log_clear_prompt)
                .setNegativeButton(R.string.btn_cancel, null)
                .setPositiveButton(R.string.clear) { _, _ -> requests.trySend(request) }
                .show().getButton(DialogInterface.BUTTON_POSITIVE)
                ?.setTextColor(context.resolveThemedColor(R.attr.colorStatusError))
        } else {
            requests.trySend(request)
        }
    }

    init {
        binding.self = this
        binding.activityBarLayout.applyFrom(context)
        binding.syncReadableBody.limitReadableWidth()
    }
}
