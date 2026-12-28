package logging

import (
	"strings"
	"testing"
)

func TestAndroidMessagesStripLinksBeforeNativeDelivery(t *testing.T) {
	for _, scheme := range []string{"hy2", "Hysteria2", "anytls", "VLESS", "https"} {
		msg := "HTTP 403 " + scheme + "://user:fixture@node.invalid/hidden?token=value#label retry"
		if got := AndroidMessage(msg); got != "HTTP 403 [URL] retry" {
			t.Fatal("native sink retained a private link or lost diagnostic context")
		}
	}
	if got := AndroidMessage("check 'hy2://a'b@fixture.invalid' then https://fixture.invalid/key"); got != "check '[URL] then [URL]" {
		t.Fatal("multiple links or userinfo with apostrophe not scrubbed")
	}
	if got := AndroidMessage(strings.Repeat("x", 16385)); got != "[Oversized log message omitted]" {
		t.Fatal("oversized message reached the native sink")
	}
	const normal = "[APP] primary network changed"
	if testing.AllocsPerRun(100, func() {
		if AndroidMessage(normal) != normal {
			t.Fatal("ordinary diagnostics changed")
		}
	}) != 0 {
		t.Fatal("ordinary log path allocated")
	}
}
