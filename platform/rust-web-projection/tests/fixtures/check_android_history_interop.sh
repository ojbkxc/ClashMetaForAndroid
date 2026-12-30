#!/usr/bin/env bash
# Synthetic JVM producer -> checked golden -> actual Rust consumer.
# Does not run Android/device/network/collector or modify a ledger on disk.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
crate="$(cd "$here/../.." && pwd)"
repo="${HISTORY_ANDROID_SOURCE_ROOT:-$(cd "$crate/../.." && pwd)}"
: "${KOTLIN_COMPILER_CP:?Set Kotlin compiler JVM classpath, with its dependencies}"
: "${KOTLIN_STDLIB:?Set Kotlin JVM standard library jar}"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
cp="$KOTLIN_STDLIB"
if [ -n "${ANDROID_JAR:-}" ]; then cp="$cp:$ANDROID_JAR"; fi
java -cp "$KOTLIN_COMPILER_CP" org.jetbrains.kotlin.cli.jvm.K2JVMCompiler \
    -no-stdlib -no-reflect -jvm-target 21 -classpath "$cp" -d "$tmp/producer.jar" \
    "$repo/core/src/main/java/com/github/kr328/clash/core/model/ActiveConnectionDetails.kt" \
    "$repo/service/src/main/java/com/github/kr328/clash/service/model/PurposeDomainCatalog.kt" \
    "$repo/service/src/main/java/com/github/kr328/clash/service/traffic/TrafficHistory.kt" \
    "$here/TrafficHistoryInterop.kt"
java -cp "$tmp/producer.jar:$KOTLIN_STDLIB" \
    com.github.kr328.clash.service.traffic.TrafficHistoryInteropKt > "$tmp/output.tsv"
cmp "$tmp/output.tsv" "$here/traffic_history_android_read_all.tsv"
cd "$crate"
cargo test --locked --offline --test traffic_period_contract \
    actual_android_store_read_all_goldens_match_shared_rust_projection_and_clear
