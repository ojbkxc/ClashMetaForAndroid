package com.github.kr328.clash.design.model

import com.github.kr328.clash.common.region.RouteRegionCatalog
import com.github.kr328.clash.common.region.RouteRegionPreset as SharedRouteRegionPreset

/**
 * Shared website/application route-picker presentation. This is not a rule
 * engine, subscription parser or region authority. The caller must supply a
 * current, validated service receipt (including the same loaded leaf directory
 * that drives the outer proxy region bar). A filter never writes a policy.
 *
 * Transport mapping is intentionally separate until the typed backend receipt
 * is finalized. Do not derive these offers from the old selectableGroups list:
 * a group name, leaf name, region code and region pattern are different things.
 */
enum class PurposeRouteTargetKind { RegionFailover, FixedLeaf, ExistingGroup }

data class PurposeTargetRef(
    val kind: PurposeRouteTargetKind,
    /** Exact native target identity, or ISO region code for RegionFailover. */
    val id: String,
    /** Native fingerprint for a fixed target; opaque service-issued approvalId for region.
     * Current backend contract uses domain-separated SHA256 lower-hex. Never calculate it here. */
    val proof: String,
) {
    init {
        require(id.isNotBlank() && id.length <= 256 && id.none(Char::isISOControl))
        require(proof.length == 64 && proof.all { it in "0123456789abcdef" })
        if (kind == PurposeRouteTargetKind.RegionFailover)
            require(SharedRouteRegionPreset.patternForRegionId(id) != null)
    }
    override fun toString() = "PurposeTargetRef($kind,<redacted>)"
}

data class PurposePickerScope(
    val profileId: String, val revision: String, val generation: String,
    /** Service-verified source group/directory receipt, not free-form UI selection. */
    val directoryIdentity: String,
) {
    init {
        require(listOf(profileId, revision, generation, directoryIdentity).all {
            it.isNotBlank() && it.length <= 256 && it.none(Char::isISOControl)
        })
    }
    override fun toString() = "PurposePickerScope(<redacted>)"
}

enum class PurposeTargetState {
    FollowSubscription, InheritCategory, SavedPending, Loaded,
    Inactive, NeedsReselect, NoCandidates, NoAvailable, Blocked, Unavailable, Unsupported, Failed,
}

data class PurposeFixedOffer(
    val ref: PurposeTargetRef,
    val name: String,
    val selectable: Boolean,
) {
    init {
        require(ref.kind != PurposeRouteTargetKind.RegionFailover)
        require(name.isNotBlank() && name.length <= RouteRegionCatalog.MAX_NAME_CHARS && name.none(Char::isISOControl))
    }
    override fun toString() = "PurposeFixedOffer(<redacted>)"
}

data class PurposeRegionOffer(
    val ref: PurposeTargetRef,
    /** Number of actual approved, eligible members. NOT a latency or health count. */
    val candidateCount: Int,
    val selectable: Boolean,
) {
    init {
        require(ref.kind == PurposeRouteTargetKind.RegionFailover)
        require(candidateCount in 0..RouteRegionCatalog.MAX_STATIC_LEAVES)
    }
    override fun toString() = "PurposeRegionOffer(<redacted>)"
}

data class PurposeSavedTarget(
    val ref: PurposeTargetRef,
    /** Current readback's saved display name, not an opaque ID or a guessed name. */
    val displayName: String?,
    val state: PurposeTargetState,
) {
    override fun toString() = "PurposeSavedTarget(<redacted>)"
}

data class PurposeObservedLeaf(
    val scope: PurposePickerScope,
    val target: PurposeTargetRef,
    /** Controller/core-recorded selected leaf, NOT a proof of tested public egress. */
    val displayName: String,
) {
    override fun toString() = "PurposeObservedLeaf(<redacted>)"
}

class PurposePickerReceipt(
    val scope: PurposePickerScope,
    val canEdit: Boolean,
    val canRestore: Boolean,
    /** Null: not verified, so never present new region routing choices. Empty: verified no leaves.
     * Must be the same loaded remote/leaf (non-subscription-hint) names as the proxy region bar,
     * in the server-confirmed origin group. No names are reconstructed from legacy targets. */
    loadedLeafNames: List<String>?,
    fixedOffers: List<PurposeFixedOffer>,
    regionOffers: List<PurposeRegionOffer>,
    val saved: PurposeSavedTarget?,
    val followsCategory: Boolean,
    val observedLeaf: PurposeObservedLeaf? = null,
) {
    val loadedLeafNames = loadedLeafNames?.toList()
    val fixedOffers = fixedOffers.toList()
    val regionOffers = regionOffers.toList()

    init {
        require(this.loadedLeafNames == null || this.loadedLeafNames.size <= RouteRegionCatalog.MAX_STATIC_LEAVES &&
            this.loadedLeafNames.all { it.isNotBlank() && it.length <= RouteRegionCatalog.MAX_NAME_CHARS && it.none(Char::isISOControl) })
        require(this.fixedOffers.size <= 4096 && this.regionOffers.size <= 256)
        // Same name may legitimately denote different *typed* targets, but
        // duplicate identities/different fingerprints in one receipt are ambiguous.
        require(this.fixedOffers.distinctBy { it.ref.kind to it.ref.id }.size == this.fixedOffers.size)
        require(this.regionOffers.distinctBy { it.ref.id }.size == this.regionOffers.size)
        require(saved?.displayName == null || saved.displayName.length in 1..RouteRegionCatalog.MAX_NAME_CHARS &&
            saved.displayName.none(Char::isISOControl))
    }
    override fun toString() = "PurposePickerReceipt(<redacted>)"
}

data class PurposeRegionChip(val pattern: String, val label: String, val count: Int) {
    override fun toString() = "PurposeRegionChip(<redacted>)"
}

enum class PurposeTargetRowKind { RestoreDefault, RegionFailover, FixedNode, ExistingGroup, SavedUnavailable }
data class PurposeTargetRow(
    val kind: PurposeTargetRowKind,
    val target: PurposeTargetRef?,
    val label: String?,
    val regionCode: String? = null,
    /** Same count as outer proxy pill (all loaded leaf names matching its filter). */
    val classifiedCount: Int? = null,
    /** Native-approved count, can be smaller because some leaves are ambiguous/unsupported. */
    val eligibleCount: Int? = null,
    val chosen: Boolean = false,
    val enabled: Boolean = false,
    val state: PurposeTargetState? = null,
    val actualSelectedLeaf: String? = null,
) {
    override fun toString() = "PurposeTargetRow($kind,<redacted>)"
}

sealed class PurposePickerAction {
    object RestoreDefault : PurposePickerAction()
    data class Select(val target: PurposeTargetRef) : PurposePickerAction()
}

/**
 * Build once on a background worker for a verified directory receipt.
 * [regionLabel] MUST use the same ProxyMenu.REGION_PRESETS label resource map
 * and RouteRegionPreset.flagCountry fallback as ProxyDesign.regionChoices.
 * Browsing reuses the original ProxyDesign count/filter semantics through the
 * common catalogue; automatic routing uses its strict unique membership.
 */
class PurposeRouteTargetPresentation(
    private val receipt: PurposePickerReceipt,
    private val regionLabel: (String) -> String?,
) {
    private val catalog = receipt.loadedLeafNames?.let(RouteRegionCatalog::build)
    private val invalidDirectory = receipt.loadedLeafNames != null && catalog == null
    private val names = catalog?.allNames
    private val nameSet = names?.toHashSet().orEmpty()
    private val counts = catalog?.browseCountsByPattern().orEmpty()
    private val fixedByRef = receipt.fixedOffers.associateBy { it.ref }
    private val regionByCode = receipt.regionOffers.associateBy { it.ref.id }
    private val exactObserved = receipt.observedLeaf?.takeIf {
        it.scope == receipt.scope && it.target == receipt.saved?.ref &&
            receipt.saved?.state == PurposeTargetState.Loaded &&
            it.displayName.isNotBlank() && it.displayName.length <= RouteRegionCatalog.MAX_NAME_CHARS &&
            it.displayName.none(Char::isISOControl)
    }
    private val mismatchedObservedRegion = exactObserved?.let {
        it.target.kind == PurposeRouteTargetKind.RegionFailover && catalog?.regionId(it.displayName) != it.target.id
    } == true
    private val actual = exactObserved?.displayName.takeUnless { mismatchedObservedRegion }

    // Identical option keys, order and counts to the proxy header. A saved
    // missing region is NOT synthesized into this list.
    val chips: List<PurposeRegionChip> = counts.mapNotNull { (pattern, count) ->
        regionLabel(pattern)?.let { PurposeRegionChip(pattern, it, count) }
    }

    /** Empty (All) is allowed for browse; unmatched/stale filter returns All,
     * rather than an invented region or a different saved target. */
    fun filter(raw: String): String {
        val canonical = SharedRouteRegionPreset.canonical(raw)
        return canonical.takeIf { it in counts } ?: ""
    }

    private fun regionRow(chip: PurposeRegionChip): PurposeTargetRow? {
        val code = SharedRouteRegionPreset.regionIdForPattern(chip.pattern) ?: return null
        val offer = regionByCode[code]
        // The outer pill deliberately counts ambiguous labels in each matching
        // region. Only strictly unique catalogue members can bound auto offers.
        // Native eligibility/approval and health are still separately verified.
        val strictCeiling = catalog?.members(code)?.size ?: 0
        val consistent = offer != null && offer.candidateCount <= strictCeiling
        val target = offer?.ref?.takeIf { consistent }
        val chosen = receipt.saved?.ref?.kind == PurposeRouteTargetKind.RegionFailover &&
            receipt.saved.ref.id == code
        val exactSaved = receipt.saved?.ref == target
        val savedState = receipt.saved?.state.takeIf { chosen }
        val state = when {
            offer == null -> savedState?.takeUnless { it == PurposeTargetState.Loaded } ?: if (chosen)
                PurposeTargetState.Unavailable else PurposeTargetState.Unsupported
            !consistent -> PurposeTargetState.Unavailable
            offer.candidateCount == 0 -> PurposeTargetState.NoCandidates
            chosen && !exactSaved -> PurposeTargetState.NeedsReselect
            chosen && mismatchedObservedRegion -> PurposeTargetState.Unavailable
            else -> savedState
        }
        val enabled = receipt.canEdit && consistent && offer?.selectable == true &&
            offer.candidateCount > 0 && (!exactSaved || savedState == PurposeTargetState.NeedsReselect)
        return PurposeTargetRow(PurposeTargetRowKind.RegionFailover, target, chip.label,
            regionCode = code, classifiedCount = chip.count,
            eligibleCount = offer?.candidateCount?.takeIf { consistent }, chosen = chosen,
            enabled = enabled, state = state, actualSelectedLeaf = actual.takeIf { chosen && exactSaved })
    }

    private fun fixedRow(offer: PurposeFixedOffer): PurposeTargetRow {
        val saved = receipt.saved
        val chosen = saved?.ref?.kind == offer.ref.kind && saved.ref.id == offer.ref.id
        val exactSaved = saved?.ref == offer.ref
        val state = if (chosen && !exactSaved) PurposeTargetState.NeedsReselect else saved?.state.takeIf { chosen }
        val kind = if (offer.ref.kind == PurposeRouteTargetKind.FixedLeaf) PurposeTargetRowKind.FixedNode
            else PurposeTargetRowKind.ExistingGroup
        val enabled = receipt.canEdit && !invalidDirectory && offer.selectable &&
            (!exactSaved || state == PurposeTargetState.NeedsReselect)
        return PurposeTargetRow(kind, offer.ref, offer.name, chosen = chosen, enabled = enabled,
            state = state, actualSelectedLeaf = actual.takeIf { chosen && exactSaved })
    }

    /** The filter only controls visible rows. Selecting a chip never creates
     * an action, changes persisted state, or initiates network work.
     * All offers remain accessible by clearing the browsing filter.
     */
    fun rows(rawFilter: String = "", search: String = ""): List<PurposeTargetRow> {
        val pattern = filter(rawFilter)
        val needle = search.trim()
        fun matches(row: PurposeTargetRow): Boolean {
            if (needle.isEmpty()) return true
            if (row.kind == PurposeTargetRowKind.RestoreDefault) return false
            return row.label?.contains(needle, ignoreCase = true) == true ||
                row.actualSelectedLeaf?.contains(needle, ignoreCase = true) == true ||
                row.regionCode?.equals(needle, ignoreCase = true) == true
        }
        val targetRows = buildList {
            // Region auto rows follow the exact outer pill order. Unsupported
            // routes are visibly disabled, not secretly mapped to a group.
            chips.filter { it.pattern.isNotEmpty() && (pattern.isEmpty() || it.pattern == pattern) }
                .mapNotNull(::regionRow).filter(::matches).forEach(::add)
            for (offer in receipt.fixedOffers) {
                if (offer.ref.kind == PurposeRouteTargetKind.FixedLeaf &&
                    (names == null && pattern.isEmpty() ||
                        offer.name in nameSet && (pattern.isEmpty() || catalog?.browseMatches(offer.name, pattern) == true)) ||
                    offer.ref.kind == PurposeRouteTargetKind.ExistingGroup && pattern.isEmpty()) {
                    fixedRow(offer).takeIf(::matches)?.let(::add)
                }
            }
            // The visible directory may contain long or otherwise unsupported
            // names for which there is no verified native target. Keep the
            // original display name browsable, not a truncated/fabricated ID.
            // A real service-issued opaque ref is the only authority to save.
            val namesWithOffer = receipt.fixedOffers.asSequence()
                .filter { it.ref.kind == PurposeRouteTargetKind.FixedLeaf }
                .map { it.name }.toHashSet()
            for (name in names.orEmpty()) if (name !in namesWithOffer &&
                (pattern.isEmpty() || catalog?.browseMatches(name, pattern) == true)) {
                PurposeTargetRow(PurposeTargetRowKind.FixedNode, null, name,
                    state = PurposeTargetState.Unsupported).takeIf(::matches)?.let(::add)
            }
        }
        val saved = receipt.saved
        val savedPresent = saved != null && targetRows.any {
            it.chosen && it.target == saved.ref
        }
        val savedChoiceExists = saved?.let {
            when (it.ref.kind) {
                PurposeRouteTargetKind.RegionFailover -> {
                    val p = SharedRouteRegionPreset.patternForRegionId(it.ref.id)
                    p != null && counts.containsKey(p) && regionByCode[it.ref.id]?.ref == it.ref
                }
                PurposeRouteTargetKind.FixedLeaf -> fixedByRef[it.ref]?.let { offer ->
                        names == null || offer.name in nameSet
                    } == true
                    PurposeRouteTargetKind.ExistingGroup -> fixedByRef.containsKey(it.ref)
            }
        } == true
        val placeholder = saved?.takeIf { !savedPresent && !savedChoiceExists && targetRows.none { row -> row.chosen } }?.let {
            val label = if (it.ref.kind == PurposeRouteTargetKind.RegionFailover)
                SharedRouteRegionPreset.patternForRegionId(it.ref.id)?.let(regionLabel) else it.displayName
            // Retain missing targets as visible, inert historical selections;
            // do not add fake regions to the pill list.
            val classified = if (it.ref.kind == PurposeRouteTargetKind.RegionFailover)
                SharedRouteRegionPreset.patternForRegionId(it.ref.id)?.let { key -> counts[key] ?: if (names != null) 0 else null }
                else null
            PurposeTargetRow(PurposeTargetRowKind.SavedUnavailable, it.ref, label,
                regionCode = it.ref.id.takeIf { _ -> it.ref.kind == PurposeRouteTargetKind.RegionFailover },
                classifiedCount = classified, chosen = true, enabled = false,
                state = if (classified == 0) PurposeTargetState.NoCandidates else
                    if (it.state == PurposeTargetState.Loaded) PurposeTargetState.Unavailable else it.state)
        }
        // Reset always available in the filtered/search view, including when
        // a previously saved target disappeared or the engine is restore-only.
        val reset = PurposeTargetRow(PurposeTargetRowKind.RestoreDefault, null, null,
            chosen = saved == null, enabled = saved != null && receipt.canRestore,
            state = if (receipt.followsCategory) PurposeTargetState.InheritCategory else PurposeTargetState.FollowSubscription)
        return buildList {
            add(reset)
            placeholder?.let(::add)
            addAll(targetRows)
        }
    }

    /** Revalidate exact target identity against a fresh CAS-equivalent receipt.
     * Search label/index and filter state can never authorize a write. */
    fun action(row: PurposeTargetRow, latest: PurposePickerReceipt): PurposePickerAction? {
        if (!row.enabled || latest.scope != receipt.scope || latest.saved?.ref != receipt.saved?.ref) return null
        // Reuse the already built index when caller still has this exact
        // receipt; a changed directory must be revalidated off-main-thread.
        val other = if (latest === receipt) this else PurposeRouteTargetPresentation(latest, regionLabel)
        // Empty filter exposes all genuine offers; do not allow callers to
        // fabricate enabled rows, even if labels happen to match.
        val verified = other.rows().firstOrNull { it.kind == row.kind && it.target == row.target && it.enabled }
            ?: return null
        return if (verified.kind == PurposeTargetRowKind.RestoreDefault) PurposePickerAction.RestoreDefault
        else verified.target?.let(PurposePickerAction::Select)
    }
}
