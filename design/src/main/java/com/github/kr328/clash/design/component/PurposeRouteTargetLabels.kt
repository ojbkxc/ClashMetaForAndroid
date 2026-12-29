package com.github.kr328.clash.design.component

import android.content.Context
import androidx.core.os.ConfigurationCompat
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.model.*

/** One label source for proxy and purpose-region controls. The common catalog
 * supplies keys/counts; these functions never classify or authorize a target. */
internal fun routeRegionLabel(context: Context, pattern: String): String? {
    val locale = ConfigurationCompat.getLocales(context.resources.configuration)[0] ?: java.util.Locale.getDefault()
    return ProxyMenu.REGION_PRESETS.firstOrNull { it.pattern == pattern }?.let { context.getString(it.labelResId) }
        ?: RouteRegionPreset.flagCountry(pattern, locale)
}

internal fun PurposeRouteTargetPresentation.regionSheetChoices(): List<RouteRegionSheet.Choice> =
    chips.map { RouteRegionSheet.Choice(it.pattern, it.label, it.count) }

/** Localized presentation of backend-validated row data. The caller shares
 * the existing searchable choice sheet (labels, subtitles, disabled indices)
 * and the same region pill/expanded sheet renderer, not a second country UI. */
internal fun PurposeTargetRow.title(context: Context): String = when (kind) {
    PurposeTargetRowKind.RestoreDefault -> context.getString(
        if (state == PurposeTargetState.InheritCategory) R.string.purpose_route_restore_category
        else R.string.purpose_route_restore_subscription)
    PurposeTargetRowKind.RegionFailover -> context.getString(R.string.purpose_route_region_failover,
        label ?: context.getString(R.string.purpose_route_unknown_target))
    PurposeTargetRowKind.SavedUnavailable -> context.getString(
        if (target?.kind == PurposeRouteTargetKind.RegionFailover) R.string.purpose_route_region_failover
        else R.string.purpose_route_saved_target,
        label ?: context.getString(R.string.purpose_route_unknown_target))
    else -> label ?: context.getString(R.string.purpose_route_unknown_target)
}

internal fun PurposeTargetRow.detail(context: Context): String = buildList {
    when (kind) {
        PurposeTargetRowKind.FixedNode -> add(context.getString(R.string.purpose_route_fixed_node))
        PurposeTargetRowKind.ExistingGroup -> add(context.getString(R.string.purpose_route_existing_group))
        PurposeTargetRowKind.RegionFailover, PurposeTargetRowKind.SavedUnavailable -> {
            if (classifiedCount != null) {
                add(if (eligibleCount != null)
                    context.getString(R.string.purpose_route_region_candidate_count, eligibleCount, classifiedCount)
                else context.resources.getQuantityString(R.plurals.route_region_node_count, classifiedCount, classifiedCount))
            }
            if (kind == PurposeTargetRowKind.RegionFailover && eligibleCount == 1)
                add(context.getString(R.string.purpose_route_single_candidate))
        }
        else -> Unit
    }
    when (state) {
        PurposeTargetState.SavedPending -> R.string.purpose_route_pending
        PurposeTargetState.Loaded -> R.string.purpose_route_loaded
        PurposeTargetState.Inactive -> R.string.purpose_route_inactive
        PurposeTargetState.NeedsReselect -> R.string.purpose_route_reconfirm
        PurposeTargetState.NoCandidates -> R.string.purpose_route_no_candidates
        PurposeTargetState.NoAvailable -> R.string.purpose_route_no_available
        PurposeTargetState.Blocked -> R.string.purpose_route_blocked
        PurposeTargetState.Unavailable -> R.string.purpose_route_unavailable
        PurposeTargetState.Unsupported -> R.string.purpose_route_unsupported
        PurposeTargetState.Failed -> R.string.purpose_route_failed
        else -> null
    }?.let { add(context.getString(it)) }
    actualSelectedLeaf?.let { add(context.getString(R.string.purpose_route_active_leaf, it)) }
}.joinToString(" · ")
