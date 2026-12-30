package com.github.kr328.clash.service.document

import com.github.kr328.clash.service.ProfileStorage
import java.io.File

/** Called under the profile edit lock, before returning a real document or
 * copying into a pending draft. Virtual rows remain visible for recovery.
 * A previous directory is not proof that either candidate is authoritative.
 */
internal fun requireProfileDocumentAccess(
    installed: File,
    scope: Path.Scope?,
    writable: Boolean,
) {
    if (scope == null) {
        // Invalid virtual writes must never create a pending profile.
        require(!writable) { "invalid open mode" }
        return
    }
    ProfileStorage.requireSettled(installed)
}
