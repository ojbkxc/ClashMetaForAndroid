package com.github.kr328.clash.core.rust

import java.io.Closeable
import java.util.concurrent.CancellationException

internal open class RustLifecycleFailure(message: String) : IllegalStateException(message)
internal class RustNativeCleanupFailure : RustLifecycleFailure("vpn:rust:runtime")

/** Caller serializes operations with the existing runtime lock. */
internal class RustNativeLease<D : Closeable> {
    var ownsNative = false
        private set
    var stopUncertain = false
        private set
    var ownedTun: D? = null
        private set
    val canUseNative get() = ownsNative && !stopUncertain

    fun beginNative() {
        check(!ownsNative && !stopUncertain && ownedTun == null) { "vpn:rust:runtime" }
        ownsNative = true
    }

    fun attach(duplicate: () -> D, nativeAttach: (D) -> Unit) {
        check(canUseNative && ownedTun == null) { "vpn:rust:runtime" }
        val fd = duplicate()
        ownedTun = fd
        nativeAttach(fd)
    }

    /** Callback returns only after native stop and retired-owner readback. */
    fun stop(stopConfirmed: () -> Unit) {
        if (!ownsNative && ownedTun == null) return
        var failed = false
        var interrupted: Throwable? = null
        try {
            if (ownsNative) {
                stopUncertain = true
                stopConfirmed()
                ownsNative = false
                stopUncertain = false
            }
        } catch (cancelled: CancellationException) {
            interrupted = cancelled
            throw cancelled
        } catch (_: LinkageError) {
            failed = true
        } catch (_: Exception) {
            failed = true
        } catch (fatal: Error) {
            interrupted = fatal
            throw fatal
        } finally {
            // Retire our duplicate before attempting close, even on failure.
            // Never retry a potentially already closed/reused descriptor.
            val fd = ownedTun
            ownedTun = null
            try { fd?.close() }
            catch (cancelled: CancellationException) {
                if (interrupted != null) interrupted.addSuppressed(RustNativeCleanupFailure())
                else {
                    if (failed) cancelled.addSuppressed(RustNativeCleanupFailure())
                    throw cancelled
                }
            } catch (_: LinkageError) {
                failed = true
                interrupted?.addSuppressed(RustNativeCleanupFailure())
            } catch (_: Exception) {
                failed = true
                interrupted?.addSuppressed(RustNativeCleanupFailure())
            }
        }
        if (failed) throw RustNativeCleanupFailure()
    }
}

/** Primary is already a sanitized finite error, cancellation, or fatal Error. */
internal fun failAfterRustCleanup(primary: Throwable, cleanup: () -> Unit): Nothing {
    try { cleanup() }
    catch (_: LinkageError) { primary.addSuppressed(RustNativeCleanupFailure()) }
    catch (_: Exception) { primary.addSuppressed(RustNativeCleanupFailure()) }
    throw primary
}

internal fun safeRustLifecyclePrimary(error: Throwable, finiteMessage: String): Throwable =
    if (error is RustLifecycleFailure || error is CancellationException ||
        (error is Error && error !is LinkageError)) error
    else RustLifecycleFailure(finiteMessage)
