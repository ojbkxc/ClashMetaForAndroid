package com.github.kr328.clash.design

import android.content.Context
import android.view.View
import com.github.kr328.clash.core.model.Provider
import com.github.kr328.clash.design.adapter.ProviderAdapter
import com.github.kr328.clash.design.databinding.DesignProvidersBinding
import com.github.kr328.clash.design.util.*
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

class ProvidersDesign(
    context: Context,
    providers: List<Provider>,
) : Design<ProvidersDesign.Request>(context) {
    sealed class Request {
        data class Update(val index: Int, val provider: Provider) : Request()
    }

    private val binding = DesignProvidersBinding
        .inflate(context.layoutInflater, context.root, false)

    override val root: View
        get() = binding.root

    private val adapter = ProviderAdapter(context, providers) { index, provider ->
        requests.trySend(Request.Update(index, provider))
    }

    fun updateElapsed() {
        adapter.updateElapsed()
    }

    suspend fun notifyUpdated(index: Int) {
        withContext(Dispatchers.Main) {
            adapter.notifyUpdated(index)
        }
    }

    suspend fun notifyChanged(index: Int) {
        withContext(Dispatchers.Main) {
            adapter.notifyChanged(index)
        }
    }

    init {
        binding.self = this
        binding.emptyMessage.visibility = if (providers.isEmpty()) View.VISIBLE else View.GONE
        binding.updateView.visibility = if (providers.any { it.vehicleType != Provider.VehicleType.Inline }) View.VISIBLE else View.GONE

        binding.activityBarLayout.applyFrom(context)
        binding.emptyMessage.limitReadableWidth()

        binding.mainList.recyclerList.limitReadableWidth()
        binding.mainList.recyclerList.bindAppBarElevation(binding.activityBarLayout)
        binding.mainList.recyclerList.applyLinearAdapter(context, adapter)
        binding.mainList.recyclerList.usePeripheralDividers()
    }

    fun requestUpdateAll() {
        adapter.states.forEachIndexed { index, state ->
            if (!state.updating && state.provider.vehicleType != Provider.VehicleType.Inline) {
                state.updating = true
                if (!requests.trySend(Request.Update(index, state.provider)).isSuccess) state.updating = false
            }
        }
    }
}