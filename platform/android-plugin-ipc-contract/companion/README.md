Independent optional library, not included by root settings.gradle.kts. Build
from repository root using ./gradlew -p platform/android-plugin-ipc-contract/companion assembleRelease.
No app/service/permission registered, no runtime or native code bundled in the
base APK. The eventual separately signed service must construct this endpoint
with a pinned installed client package and exact current certificate, bind the
session to an owner-scoped verified-store projection source, disable its endpoint
on destruction, and implement matching client receipt delivery. Wire v1 returns
projection bytes only: it does not establish separately authenticated client
receipt delivery. This library is therefore an endpoint candidate, not a deployable
companion. The source must be memory-only, bounded, nonblocking and supply the
independent receipt without deriving it from untrusted projection bytes.
No default trust or fixture signing material are accepted. The separately
signed service wrapper and true AIDL/Binder device two-process test remain.
