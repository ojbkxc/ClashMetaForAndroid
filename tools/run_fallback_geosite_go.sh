#!/usr/bin/env bash
# Cached native Go config package; only run exact synthetic fixture under seccomp.
set -euo pipefail
umask 077
[[ $(uname -s) == Linux && $(uname -m) == x86_64 ]]
ROOT=$(cd "$(dirname "$0")/.." && pwd)
PIN=d3dadabf36a8bc9b957f3b023e2b41d47cc17cd0
[[ $(git --no-replace-objects -C "$ROOT/core/src/foss/golang/clash" rev-parse HEAD) == "$PIN" ]]
w=$(mktemp -d /tmp/cmfa-go-geosite-gap.XXXXXX)
trap 'rm -rf -- "$w"' EXIT
python3 -B "$ROOT/tools/fixtures/fallback_geosite_fixture.py" "$w/fixture"
export FIXTURE_GEOSITE="$w/fixture/meow/geosite.dat" FIXTURE_YAML="$w/fixture/config.yaml"
export GO_FIXTURE_BINARY="$w/go-test" CMFA_FALLBACK_GEOSITE_FIXTURE=1
(cd "$ROOT/core/src/main/golang" && GOPROXY=off GOSUMDB=off GOWORK=off GOTOOLCHAIN=local \
  go test -c -mod=readonly -tags 'foss with_gvisor cmfa no_naive no_tailscale no_zerotier no_easytier' -o "$GO_FIXTURE_BINARY" ./native/config)
cc -O2 -Wall -Wextra -Werror "$ROOT/tools/fixtures/rust-region-private/deny_network_linux_x86_64.c" -o "$w/deny_socket"
cat > "$w/run-go" <<'SH'
#!/bin/sh
exec "$GO_FIXTURE_BINARY" -test.run '^TestPinnedGoFallbackGeositeFixture$' -test.v -test.count=1
SH
chmod 700 "$w/run-go"
mkdir "$w/home"
(cd "$w/home" && HOME="$w/home" XDG_CONFIG_HOME="$w/home" timeout 60s "$w/deny_socket" "$w/run-go") | tee "$w/receipt"
grep -Fq -- '--- PASS: TestPinnedGoFallbackGeositeFixture' "$w/receipt"
printf 'GO_PIN=%s\nSCOPE=PINNED_GO_STATIC_FALLBACK_MATCHER\n' "$PIN"
sha256sum "$FIXTURE_GEOSITE" "$FIXTURE_YAML" "$GO_FIXTURE_BINARY"
