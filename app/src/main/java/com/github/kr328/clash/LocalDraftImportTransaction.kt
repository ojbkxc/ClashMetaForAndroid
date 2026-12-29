package com.github.kr328.clash

import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

/** One explicit, newly created local-file draft. No retry, selection, delete
 * or action against another owner. The service owns validation/installation. */
internal object LocalDraftImportTransaction {
    suspend fun <Id : Any> run(
        current: () -> Boolean,
        create: suspend () -> Id,
        write: suspend (Id) -> Unit,
        commit: suspend (Id) -> Unit,
        readBack: suspend (Id) -> String?,
        release: suspend (Id) -> Unit,
    ): String {
        val caller = currentCoroutineContext()
        caller.ensureActive()
        check(current())
        var receipt: Id? = null
        try {
            // The remote may allocate a draft and suspend before returning
            // its UUID. Draining only that short local create call lets us
            // own the exact cleanup receipt even if cancellation raced it.
            // Never put a scan's credentials, validation or commit here.
            withContext(NonCancellable) {
                caller.ensureActive()
                check(current())
                receipt = create()
            }
            val id = requireNotNull(receipt)
            caller.ensureActive()
            check(current())
            write(id)
            currentCoroutineContext().ensureActive()
            check(current())
            commit(id)
            currentCoroutineContext().ensureActive()
            check(current())
            val name = requireNotNull(readBack(id))
            check(current())
            return name
        } finally {
            receipt?.let { id ->
                withContext(NonCancellable) {
                    // A missing receipt or retired manager is not authority
                    // to discover/guess a UUID or release via another owner.
                    if (current()) runCatching { release(id) }
                }
            }
        }
    }
}
