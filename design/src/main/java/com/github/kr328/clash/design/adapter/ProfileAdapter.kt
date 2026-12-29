package com.github.kr328.clash.design.adapter

import android.content.Context
import android.view.View
import android.view.ViewGroup
import java.util.UUID
import androidx.recyclerview.widget.RecyclerView
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.databinding.AdapterProfileBinding
import com.github.kr328.clash.design.model.HomeAllowanceFormat
import com.github.kr328.clash.design.model.ProfileAllowancePresentation
import com.github.kr328.clash.design.model.ProfilePageState
import com.github.kr328.clash.design.ui.ObservableCurrentTime
import com.github.kr328.clash.design.util.layoutInflater
import com.github.kr328.clash.design.util.resolveThemedColor
import com.github.kr328.clash.service.model.Profile

class ProfileAdapter(
    private val context: Context,
    private val onClicked: (Profile) -> Unit,
    private val onMenuClicked: (Profile) -> Unit,
) : RecyclerView.Adapter<ProfileAdapter.Holder>() {
    class Holder(val binding: AdapterProfileBinding) : RecyclerView.ViewHolder(binding.root)

    private val currentTime = ObservableCurrentTime()

    var profiles: List<Profile> = emptyList()
    val states = ProfilePageState()

    /** Payloads refresh only changed subscription rows, preserving list position. */
    fun refreshFeedback(uuids: Set<UUID>) {
        if (uuids.isEmpty()) return
        profiles.forEachIndexed { index, profile ->
            if (profile.uuid in uuids) notifyItemChanged(index, FEEDBACK_PAYLOAD)
        }
    }

    private companion object {
        const val FEEDBACK_PAYLOAD = "UpdateFeedback"
    }

    fun updateElapsed() {
        currentTime.update()
    }

    override fun onCreateViewHolder(parent: ViewGroup, viewType: Int): Holder {
        return Holder(
            AdapterProfileBinding
                .inflate(context.layoutInflater, parent, false)
                .also { it.currentTime = currentTime }
        )
    }

    override fun onBindViewHolder(holder: Holder, position: Int) {
        val current = profiles[position]
        val binding = holder.binding

        binding.updateRequested = states.isRequested(current.uuid)
        binding.profile = current
        bindAllowance(binding, current)
        binding.setClicked {
            onClicked(current)
        }
        binding.setMenu {
            onMenuClicked(current)
        }
    }

    override fun onBindViewHolder(holder: Holder, position: Int, payloads: MutableList<Any>) {
        // Feedback changes affect only the pending-update label. A full bind
        // always re-evaluates metadata, including when a mutable Profile was
        // updated in place or a view was detached when the receipt arrived.
        val profile = profiles[position]
        if (payloads.isNotEmpty() && payloads.all { it == FEEDBACK_PAYLOAD } &&
            holder.binding.profile?.uuid == profile.uuid) {
            holder.binding.updateRequested = states.isRequested(profile.uuid)
            holder.binding.executePendingBindings()
        } else {
            onBindViewHolder(holder, position)
        }
    }

    private fun bindAllowance(binding: AdapterProfileBinding, profile: Profile) {
        val allowance = ProfileAllowancePresentation.from(profile.upload, profile.download, profile.total)
        binding.profileAllowance.visibility = if (allowance == null) View.GONE else View.VISIBLE
        if (allowance == null) {
            // RecyclerView can rebind a previously metered row to an unmetered profile.
            binding.profileAllowanceProgress.progress = 0
            binding.profileAllowanceInfo.text = ""
            binding.profileAllowanceInfo.contentDescription = null
            binding.profileAllowancePercent.text = ""
            binding.profileAllowancePercent.contentDescription = null
            return
        }

        val used = HomeAllowanceFormat.bytes(allowance.used)
        val total = HomeAllowanceFormat.bytes(allowance.total)
        binding.profileAllowanceInfo.text = context.getString(R.string.home_usage_compact, used, total)
        binding.profileAllowanceInfo.contentDescription = context.getString(R.string.home_usage_description, used, total)
        binding.profileAllowancePercent.text = if (allowance.underOnePercent) {
            context.getString(R.string.home_percent_under_one)
        } else {
            context.getString(R.string.home_percent_compact, allowance.percent)
        }
        binding.profileAllowancePercent.contentDescription = if (allowance.underOnePercent) {
            context.getString(R.string.home_used_under_one)
        } else {
            context.getString(R.string.home_used_percent, allowance.percent)
        }
        binding.profileAllowanceProgress.progress = allowance.progress
        val indicatorAttr = when (allowance.tone) {
            ProfileAllowancePresentation.Tone.Normal -> R.attr.colorStatusSuccess
            ProfileAllowancePresentation.Tone.Warning -> R.attr.colorStatusWarning
            ProfileAllowancePresentation.Tone.Critical -> R.attr.colorStatusError
        }
        binding.profileAllowanceProgress.setIndicatorColor(context.resolveThemedColor(indicatorAttr))
    }

    override fun getItemCount(): Int {
        return profiles.size
    }
}
