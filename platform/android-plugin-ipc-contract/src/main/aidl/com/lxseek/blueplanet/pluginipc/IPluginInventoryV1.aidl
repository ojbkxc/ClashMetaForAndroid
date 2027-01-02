package com.lxseek.blueplanet.pluginipc;

// Candidate shared source only; no production service or Gradle binding yet.
// Binder UID and current peer signing policy must be verified before any call.
interface IPluginInventoryV1 {
    byte[] openInventory(int protocolVersion, in byte[] clientNonce, IBinder clientLiveness);
    byte[] readInventory(in byte[] sessionId, in byte[] requestNonce);
    void closeInventory(in byte[] sessionId);
}
