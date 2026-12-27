package config

import (
	"net/http"
	"net/http/httptest"
	"strings"
	"sync/atomic"
	"testing"
)

func TestSubscriptionMetadataFromSingleCompleteResponse(t *testing.T) {
	var calls atomic.Int32
	server := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		calls.Add(1)
		if r.Method != http.MethodGet {
			t.Error("unexpected duplicate metadata request")
		}
		w.Header().Add("subscription-userinfo", "UpLoad=0; download=123.9; total=4096; expire=1700000000; secret=never-return")
		w.Header().Add("profile-update-interval", "24")
		_, _ = w.Write([]byte("fixture"))
	}))
	defer server.Close()
	response, err := server.Client().Get(server.URL)
	if err != nil {
		t.Fatal(err)
	}
	metadata := cleanSubscriptionMetadata(response.Header)
	body, err := subscriptionBody(response)
	if err != nil {
		t.Fatal(err)
	}
	defer body.Close()
	if err := storeDownload(t.TempDir()+"/config.yaml", body); err != nil {
		t.Fatal(err)
	}
	if got := calls.Load(); got != 1 {
		t.Fatalf("expected one complete primary request, got %d", got)
	}
	if !metadata.present || metadata.userInfo != "upload=0;download=123;total=4096;expire=1700000000" || metadata.interval != "24" {
		t.Fatalf("bad normalized metadata: %v", metadata)
	}
}

func TestSubscriptionMetadataRejectsConflictsOverflowAndSecrets(t *testing.T) {
	headers := make(http.Header)
	headers.Add("subscription-userinfo", "upload=0;download=8;total=-1;expire=9223372036854775807; password=do-not-return")
	headers.Add("Subscription-Userinfo", "UPLOAD=0;download=9;total=9223372036854775808")
	headers.Add("profile-update-interval", "24")
	headers.Add("Profile-Update-Interval", "12")
	metadata := cleanSubscriptionMetadata(headers)
	if !metadata.present || metadata.userInfo != "upload=0" || metadata.interval != "" || strings.Contains(metadata.userInfo, "password") {
		t.Fatalf("unsafe normalization: %v", metadata)
	}
	if empty := cleanSubscriptionMetadata(http.Header{}); empty.present || empty.userInfo != "" || empty.interval != "" {
		t.Fatal("missing headers cannot imply zero usage")
	}
}
