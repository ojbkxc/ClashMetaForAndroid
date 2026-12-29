package com.github.kr328.clash.design

import android.content.Context
import android.content.DialogInterface
import android.view.View
import androidx.core.view.ViewCompat
import com.github.kr328.clash.design.adapter.LogFileAdapter
import com.github.kr328.clash.design.databinding.DesignLogsBinding
import com.github.kr328.clash.design.model.LogFile
import com.github.kr328.clash.design.util.*
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import kotlin.coroutines.resume

class LogsDesign(context: Context) : Design<LogsDesign.Request>(context) {
    sealed class Request {
        object OpenDiagnostics : Request()
        object DeleteAll : Request()

        data class OpenFile(val file: LogFile) : Request()
    }

    private val binding = DesignLogsBinding
        .inflate(context.layoutInflater, context.root, false)
    private val adapter = LogFileAdapter(context) {
        requests.trySend(Request.OpenFile(it))
    }

    override val root: View
        get() = binding.root

    suspend fun patchLogs(logs: List<LogFile>) {
        adapter.patchDataSet(adapter::logs, logs, false, LogFile::fileName)
        withContext(Dispatchers.Main) {
            binding.emptyMessage.visibility = if (logs.isEmpty()) View.VISIBLE else View.GONE
            binding.deleteView.visibility = if (logs.isEmpty()) View.GONE else View.VISIBLE
        }
    }

    suspend fun requestDeleteAll(): Boolean {
        return withContext(Dispatchers.Main) {
            suspendCancellableCoroutine { ctx ->
                MaterialAlertDialogBuilder(context)
                    .setTitle(R.string.delete_all_logs)
                    .setMessage(R.string.delete_all_logs_warn)
                    .setPositiveButton(R.string.delete) { _, _ -> ctx.resume(true) }
                    .setNegativeButton(R.string.cancel) { _, _ -> }
                    .show().apply {
                        getButton(DialogInterface.BUTTON_POSITIVE)?.setTextColor(context.resolveThemedColor(R.attr.colorStatusError))
                        setOnDismissListener { if (!ctx.isCompleted) ctx.resume(false) }
                    }
            }
        }
    }

    init {
        binding.self = this

        binding.activityBarLayout.applyFrom(context)
        binding.logsReadableControls.limitReadableWidth()
        binding.recyclerList.limitReadableWidth()
        ViewCompat.setAccessibilityHeading(binding.historyHeading, true)

        binding.recyclerList.applyLinearAdapter(context, adapter)
        binding.recyclerList.usePeripheralDividers()
    }
}