package com.github.kr328.clash.design.model

import java.util.Collections

/**
 * Android presentation-only counterpart of the Web extension model.
 * The input is a private projection of the authenticated host, not plugin
 * metadata, an installer, a permission grant, Binder or a source of truth.
 * Calls must be serialized by the owning Activity / view controller.
 */
class OptionalPluginPresentation(private val owner: String, private val session: String) {
    enum class Capability { Hidden, ReadOnly, Manage }
    enum class Kind { DataPack, CoreWasm }
    enum class Abi { DataV1, Core1V1 }
    enum class Permission { RankHint, ReadReviewedStatus, ProposeSetMode, ProposeSelectTarget, RequestConfiguredAigx, SmartRouteAdvice }
    enum class Installation { Installed, Disabled, NeedsRecovery }
    enum class Activation { Inactive, Starting, Active, Failed, Unknown }
    enum class Offer { Install, Update, Current, Unavailable }
    enum class Action { Install, Update, Enable, Disable, Remove }
    enum class State { Available, Unavailable, InstalledInactive, InstalledMetadataOnly, Disabled, Starting, Active, Failed, Unverified, NeedsRecovery }
    enum class Outcome { Applied, Failed, Unknown }
    enum class Settlement { Confirmed, Failed, Unknown, Ignored }
    enum class Dispatch { Unconfirmed, Pending, Confirmed, Failed }

    data class Stamp(val revision: Long, val digest: String)
    data class PackageRef(
        val kind: Kind, val abi: Abi, val version: String, val packSha: String, val manifestSha: String,
        val signerId: String, val permissions: List<Permission>, val bytes: Long,
        val requiredPermissions: List<Permission> = permissions, val optionalPermissions: List<Permission> = emptyList(),
    )
    data class Catalog(val offer: Offer, val pack: PackageRef)
    data class Installed(val state: Installation, val pack: PackageRef?)
    data class Activated(val state: Activation, val packSha: String, val manifestSha: String)
    data class Row(
        val id: String, val kind: Kind, val catalog: Catalog?, val installed: Installed?,
        val activation: Activated?, val actions: List<Action>, val managementOnly: Boolean = false,
    )
    data class Snapshot(
        val owner: String, val session: String, val viewRevision: Long, val inventory: Stamp,
        val capability: Capability, val rows: List<Row>,
    )
    data class Permissions(val added: List<Permission>, val retained: List<Permission>, val removed: List<Permission>,
        val newlyRequired: List<Permission>, val noLongerRequired: List<Permission>)
    data class Proposal(
        val owner: String, val session: String, val viewRevision: Long, val inventory: Stamp,
        val id: String, val kind: Kind, val action: Action, val managementOnly: Boolean, val previousState: Installation?,
        val previous: PackageRef?, val next: PackageRef?, val permissions: Permissions,
    )
    data class Request(val proposal: Proposal, val requestId: String)
    data class Receipt(val owner: String, val session: String, val requestId: String, val outcome: Outcome)

    private var closed = false
    private var review: Proposal? = null
    private var inFlight: Request? = null
    private var dispatchProposal: Proposal? = null
    private var dispatch = Dispatch.Unconfirmed
    private val usedRequests = HashSet<String>()
    var snapshot: Snapshot? = null
        private set
    val pending: Boolean get() = inFlight != null
    fun dispatchState(proposal: Proposal): Dispatch = if (dispatchProposal === proposal) dispatch else Dispatch.Unconfirmed

    init { require(token.matches(owner) && token.matches(session)) }

    fun close() {
        closed = true
        snapshot = null
        review = null
        inFlight = null
        dispatchProposal = null
        dispatch = Dispatch.Unconfirmed
        usedRequests.clear()
    }

    fun observe(raw: Snapshot?): Boolean {
        if (closed) return false
        val next = try { checked(raw) } catch (_: IllegalArgumentException) { null }
        if (next == null || next.owner != owner || next.session != session) {
            close()
            return false
        }
        val old = snapshot
        if (old != null) {
            if (next.viewRevision < old.viewRevision || next.inventory.revision < old.inventory.revision) return false
            if (next.inventory.revision == old.inventory.revision && next.inventory.digest != old.inventory.digest) {
                close()
                return false
            }
            if (next.viewRevision == old.viewRevision) {
                if (next != old) { close(); return false }
                return true
            }
        }
        snapshot = next
        review = null
        return true
    }

    fun review(id: String, action: Action): Proposal? {
        if (closed || pending) return null
        val s = snapshot?.takeIf { it.capability == Capability.Manage } ?: return null
        val row = s.rows.firstOrNull { it.id == id && action in it.actions } ?: return null
        val before = row.installed?.pack
        val after = when (action) {
            Action.Install, Action.Update -> row.catalog?.pack
            Action.Remove -> null
            else -> before
        }
        val oldPerm = before?.permissions.orEmpty()
        val newPerm = after?.permissions.orEmpty()
        val oldRequired=before?.requiredPermissions.orEmpty()
        val newRequired=after?.requiredPermissions.orEmpty()
        return Proposal(owner, session, s.viewRevision, s.inventory, row.id, row.kind,
            action, row.managementOnly, row.installed?.state, before, after, Permissions(
                frozen(newPerm.filterNot { it in oldPerm }),
                frozen(newPerm.filter { it in oldPerm }),
                frozen(oldPerm.filterNot { it in newPerm }),
                frozen(newRequired.filterNot { it in oldRequired }),
                frozen(oldRequired.filterNot { it in newRequired }),
            )).also { review = it }
    }

    fun dismiss(proposal: Proposal) { if (review === proposal) review = null }

    /**
     * Call only after the native platform confirmation adapter authorizes the
     * exact review and issues its authenticated request ID. The returned
     * value is a presentation expectation, not a permission or commit.
     */
    fun expect(proposal: Proposal, requestId: String): Request? {
        if (closed || pending || review !== proposal || proposal.viewRevision != snapshot?.viewRevision ||
            !token.matches(requestId) || requestId in usedRequests) return null
        if (usedRequests.size >= 256) { close(); return null }
        usedRequests.add(requestId)
        review = null
        dispatchProposal = proposal
        dispatch = Dispatch.Pending
        return Request(proposal, requestId).also { inFlight = it }
    }

    fun settle(request: Request, receipt: Receipt, readback: Snapshot?): Settlement {
        if (closed || request !== inFlight) return Settlement.Ignored
        if (receipt.owner != owner || receipt.session != session || receipt.requestId != request.requestId ||
            receipt.outcome == Outcome.Unknown || !observe(readback)) {
            close()
            return Settlement.Unknown
        }
        val s = snapshot ?: return Settlement.Unknown
        val p = request.proposal
        if (receipt.outcome == Outcome.Failed) {
            if (effectMatches(p, s.rows.firstOrNull { it.id == p.id })) {
                close()
                return Settlement.Unknown
            }
            inFlight = null
            dispatch = Dispatch.Failed
            return Settlement.Failed
        }
        val changesInventory = p.action != Action.Enable || p.previousState == Installation.Disabled
        if (s.viewRevision <= p.viewRevision ||
            (changesInventory && (s.inventory.revision <= p.inventory.revision || s.inventory.digest == p.inventory.digest)) ||
            !effectMatches(p, s.rows.firstOrNull { it.id == p.id })) {
            close()
            return Settlement.Unknown
        }
        inFlight = null
        dispatch = Dispatch.Confirmed
        return Settlement.Confirmed
    }

    private fun effectMatches(p: Proposal, row: Row?): Boolean {
        // Remove means authority tombstone; physical cleanup is separate.
        if (p.action == Action.Remove) return row == null || (row.installed == null && row.activation == null)
        row ?: return false
        val i = row.installed ?: return false
        if (row.kind != p.kind || row.managementOnly != p.managementOnly || i.pack == null) return false
        val desired = if (p.action == Action.Install || p.action == Action.Update) p.next else p.previous
        if (i.pack != desired) return false
        return when (p.action) {
            Action.Install, Action.Update -> {
                val expected = if (p.action == Action.Update && p.previousState == Installation.Disabled)
                    Installation.Disabled else Installation.Installed
                i.state == expected && if (p.managementOnly) row.activation == null else row.activation?.state == Activation.Inactive
            }
            Action.Enable -> i.state == Installation.Installed && row.activation?.state == Activation.Active
            Action.Disable -> i.state == Installation.Disabled &&
                (if (p.managementOnly) row.activation == null else row.activation?.state == Activation.Inactive)
            Action.Remove -> false
        }
    }

    companion object {
        private val token = Regex("[A-Za-z0-9_-]{1,128}")
        private val pluginId = Regex("[a-z](?:[a-z0-9-]*[a-z0-9])?(?:\\.[a-z](?:[a-z0-9-]*[a-z0-9])?)*")
        private val signer = Regex("[a-z0-9_-]{1,64}")
        private val sha = Regex("[0-9a-f]{64}")
        private val version = Regex("(0|[1-9][0-9]{0,9})\\.(0|[1-9][0-9]{0,9})\\.(0|[1-9][0-9]{0,9})")
        private fun <T> frozen(values: List<T>): List<T> = Collections.unmodifiableList(ArrayList(values))
        private fun checkedPackage(p: PackageRef): PackageRef {
            require(p.version.length <= 32 && version.matches(p.version) &&
                p.version.split('.').all { it.toLong() <= 4294967295L } && sha.matches(p.packSha) &&
                sha.matches(p.manifestSha) && signer.matches(p.signerId) && p.bytes in 1..134217728 &&
                p.permissions.size <= Permission.values().size && p.permissions.toSet().size == p.permissions.size &&
                p.requiredPermissions.size <= Permission.values().size && p.requiredPermissions.toSet().size == p.requiredPermissions.size &&
                p.optionalPermissions.size <= Permission.values().size && p.optionalPermissions.toSet().size == p.optionalPermissions.size &&
                p.requiredPermissions.none { it in p.optionalPermissions } &&
                (p.requiredPermissions+p.optionalPermissions).toSet()==p.permissions.toSet() &&
                (p.kind != Kind.DataPack || p.permissions.isEmpty()) &&
                (Permission.SmartRouteAdvice !in p.permissions ||
                    (p.permissions == listOf(Permission.SmartRouteAdvice) &&
                        p.requiredPermissions == p.permissions && p.optionalPermissions.isEmpty())) &&
                p.abi == if (p.kind == Kind.DataPack) Abi.DataV1 else Abi.Core1V1)
            return p.copy(permissions = frozen(p.permissions.sortedBy { it.name }),
                requiredPermissions=frozen(p.requiredPermissions.sortedBy { it.name }),
                optionalPermissions=frozen(p.optionalPermissions.sortedBy { it.name }))
        }
        private fun checked(raw: Snapshot?): Snapshot? {
            if (raw == null || raw.capability == Capability.Hidden) return null
            require(token.matches(raw.owner) && token.matches(raw.session) && raw.viewRevision >= 0 &&
                raw.inventory.revision >= 0 && sha.matches(raw.inventory.digest) && raw.rows.size <= 128 &&
                raw.rows.map { it.id }.toSet().size == raw.rows.size)
            val rows = raw.rows.map { r ->
                require(r.id.length <= 64 && pluginId.matches(r.id) && (r.catalog != null || r.installed != null) &&
                    r.actions.size <= Action.values().size && r.actions.toSet().size == r.actions.size &&
                    (raw.capability == Capability.Manage || r.actions.isEmpty()))
                val c = r.catalog?.let { it.copy(pack = checkedPackage(it.pack)) }
                val i = r.installed?.let {
                    require(it.pack != null || it.state == Installation.NeedsRecovery)
                    it.copy(pack = it.pack?.let(::checkedPackage))
                }
                val a = r.activation
                require(!r.managementOnly || (a == null && Action.Enable !in r.actions))
                if (a != null) {
                    val installed = requireNotNull(i)
                    val pkg = requireNotNull(installed.pack)
                    require(a.packSha == pkg.packSha && a.manifestSha == pkg.manifestSha &&
                        (installed.state == Installation.Installed || a.state == Activation.Inactive || a.state == Activation.Unknown))
                }
                require(listOfNotNull(c?.pack, i?.pack).all { it.kind == r.kind })
                if (listOfNotNull(c?.pack, i?.pack).any { Permission.SmartRouteAdvice in it.permissions }) {
                    // A dedicated signed worker is not available yet.
                    require(r.managementOnly && a == null && Action.Enable !in r.actions)
                }
                require(i?.state != Installation.NeedsRecovery || r.actions.isEmpty())
                if (Action.Install in r.actions) require(i == null && c?.offer == Offer.Install)
                if (Action.Update in r.actions) require(i?.pack != null && c?.offer == Offer.Update &&
                    i.pack != c.pack && i.pack.version != c.pack.version && (r.managementOnly || a?.state == Activation.Inactive))
                if (Action.Enable in r.actions) require(i?.state in listOf(Installation.Installed, Installation.Disabled) &&
                    a?.state == Activation.Inactive)
                if (Action.Disable in r.actions) require(i?.state == Installation.Installed &&
                    (r.managementOnly || a?.state in listOf(Activation.Active, Activation.Starting, Activation.Failed)))
                if (Action.Remove in r.actions) require(i?.pack != null && (r.managementOnly || a?.state == Activation.Inactive))
                r.copy(catalog = c, installed = i, actions = frozen(r.actions.sortedBy { it.name }))
            }
            return raw.copy(rows = frozen(rows))
        }

        fun state(row: Row): State = when {
            row.installed?.state == Installation.NeedsRecovery -> State.NeedsRecovery
            row.installed == null -> if (row.catalog?.offer == Offer.Install) State.Available else State.Unavailable
            row.installed.state == Installation.Disabled -> State.Disabled
            row.managementOnly -> State.InstalledMetadataOnly
            else -> when (row.activation?.state) {
                Activation.Inactive -> State.InstalledInactive
                Activation.Starting -> State.Starting
                Activation.Active -> State.Active
                Activation.Failed -> State.Failed
                else -> State.Unverified
            }
        }
    }
}
