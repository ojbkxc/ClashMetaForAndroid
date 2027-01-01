package io.github.madeye.meow.core;

/** Test-only exact descriptors; loads the FULL prepared pinned FFI library. */
public final class MeowCore {
    public native void nativeInit();
    public native void nativeSetHomeDir(String dir);
    public native void nativeSetSystemDns(String[] servers);
    public native byte[] nativeProfile(int op, byte[] primary, byte[] request);
    public native int nativeValidateConfig(String yaml);
    public native int nativeStartEngine(String address, String secret, String mode, boolean builtinDns,
        boolean ipv6, boolean captivePortalBypass, String[] captivePortalRules);
    public native boolean nativeIsRunning();
    public native String nativeApiSecret();
    public native void nativeStopEngine();
}
