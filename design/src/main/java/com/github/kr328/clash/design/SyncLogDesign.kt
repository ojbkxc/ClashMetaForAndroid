package com.github.kr328.clash.design

import android.content.Context
import android.view.View
import com.github.kr328.clash.design.databinding.DesignSyncLogBinding
import com.github.kr328.clash.design.util.applyFrom
import com.github.kr328.clash.design.util.layoutInflater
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

    suspend fun setLogContent(path: String, content: String) {
        withContext(Dispatchers.Main) {
            binding.pathText.text = path
            binding.logContent.text = content.ifBlank { context.getString(R.string.sync_log_empty) }
        }
    }

    fun currentLogText(): String {
        return binding.logContent.text?.toString() ?: ""
    }

    fun request(request: Request) {
        requests.trySend(request)
    }

    init {
        binding.self = this
        binding.activityBarLayout.applyFrom(context)
    }
}
