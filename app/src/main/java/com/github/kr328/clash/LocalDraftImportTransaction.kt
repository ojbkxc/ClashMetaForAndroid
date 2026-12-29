package com.github.kr328.clash

import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

/** One explicit, newly created local-file draft. No retry, selection, delete
 * or action against another owner. The service owns validation/installation. */
internal object LocalDraftImportTransaction {
    suspend fun <Id> run(
        current: () -> Boolean,
        create: suspend () -> Id,
        write: suspend (Id) -> Unit,
        commit: suspend (Id) -> Unit,
        readBack: suspend (Id) -> String?,
        release: suspend (Id) -> Unit,
    ): String {
        currentCoroutineContext().ensureActive()
        check(current())
        val id = create()
        try {
            currentCoroutineContext().ensureActive()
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
            withContext(NonCancellable) {
                if (current()) runCatching { release(id) }
            }
        }
    }
}
