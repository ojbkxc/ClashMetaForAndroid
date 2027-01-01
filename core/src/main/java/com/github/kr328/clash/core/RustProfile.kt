package com.github.kr328.clash.core

import com.github.kr328.clash.core.bridge.Bridge
import com.github.kr328.clash.core.rust.RustEngineRuntime
import com.github.kr328.clash.core.rust.RustGeoUnavailable
import com.github.kr328.clash.core.rust.RustModeOverrideStore
import com.github.kr328.clash.core.rust.RustModeOverrides
import java.io.File

/** Only explicitly equivalent configurations enter the preview data plane. No profile is rewritten. */
internal object RustProfile {
    fun read(dir: File, coldSystemDns: (() -> List<String>)? = null): String {
        val prepared = try { Bridge.nativeRustProfileCheck(dir.absolutePath) }
            catch (_: LinkageError) { throw IllegalStateException("subscription:rust:core") }
        // The success value is sensitive; only fixed messages may leave this method.
        require(prepared.startsWith("ok:")) {
            RustDnsDiagnostic.reason(prepared) ?: when (prepared) {
                "credentials", "reality" -> "subscription:rust:credentials"
                "protocol", "node_options" -> "subscription:rust:protocol"
                "rules", "groups" -> "subscription:rust:rules"
                "provider_options" -> "subscription:rust:providers"
                "profile_options", "mode" -> "subscription:rust:options"
                else -> "subscription:rust:format"
            }
        }
        return prepared.substring(3).also {
            val status = try { RustEngineRuntime.validateCode(it, coldSystemDns) }
                catch (e: RustGeoUnavailable) { throw e }
                catch (_: Exception) { throw IllegalStateException("subscription:rust:core") }
            check(status == 0) {
                when (status) {
                    -2 -> "subscription:rust:format"
                    -3 -> "subscription:rust:rules"
                    -4 -> "subscription:rust:geo"
                    -5 -> "subscription:rust:dns"
                    else -> "subscription:rust:loader"
                }
            }
        }
    }

    internal fun checkedMode(raw: String): String = RustModeOverrideStore.checkedMode(raw)

    fun mode(): String = RustModeOverrides.store.effectiveMode()
}
