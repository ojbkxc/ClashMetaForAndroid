package com.github.kr328.clash.service.clash

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import java.util.concurrent.atomic.AtomicReference

/**
 * The foreground service must retire even if native initialization fails, a
 * child fails outside the owner's body, or the job is cancelled before its
 * first dispatch. Completing after the job also orders owner shutdown after
 * its native reset and children's finalizers. Recoverable runtime exceptions
 * are reported to the service instead of escaping a root launch on Android.
 */
internal fun CoroutineScope.launchOwnedRuntime(
    dispatcher: CoroutineDispatcher,
    onFinished: (Exception?) -> Unit,
    block: suspend () -> Unit
): Job {
    val failure = AtomicReference<Exception?>(null)
    return launch(dispatcher) {
        try {
            block()
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (error: Exception) {
            failure.set(error)
        }
    }.also { job ->
        // Even a launch cancelled before entering its body completes its Job.
        // Handler installation after completion invokes it immediately.
        job.invokeOnCompletion {
            onFinished(failure.get())
        }
    }
}
