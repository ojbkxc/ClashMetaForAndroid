package com.github.kr328.clash.design

import android.content.Context
import android.view.View
import com.github.kr328.clash.design.databinding.DesignToolsBinding
import com.github.kr328.clash.design.util.applyFrom
import com.github.kr328.clash.design.util.layoutInflater
import com.github.kr328.clash.design.util.limitReadableWidth
import com.github.kr328.clash.design.util.root

class ToolsDesign(context: Context) : Design<ToolsDesign.Request>(context) {
    enum class Request { Connections }
    private val binding = DesignToolsBinding.inflate(context.layoutInflater, context.root, false)
    override val root: View get() = binding.root

    init {
        binding.self = this
        binding.activityBarLayout.applyFrom(context)
        binding.toolsBody.limitReadableWidth()
        binding.connectionsEntry.setOnClickListener { requests.trySend(Request.Connections) }
    }
}
