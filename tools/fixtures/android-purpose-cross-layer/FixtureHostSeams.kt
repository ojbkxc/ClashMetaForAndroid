package com.github.kr328.clash.core.rust

// Host-only narrow seam: same endpoint identity/port/token fields. Unrelated
// Android traffic window and device lifecycle are not part of this fixture.
internal class RustControllerEndpoint(val port: Int, val token: String)
internal object RustEngineRuntime {
    fun controller(): RustControllerEndpoint? = error("unexercised Android runtime")
}
