package config

import (
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

type brokenConfigReader struct{}

func (brokenConfigReader) Read([]byte) (int, error) {
	return 0, errors.New("broken link?token=never-print-this")
}

func TestStoreDownloadPreservesLastGoodConfiguration(t *testing.T) {
	path := filepath.Join(t.TempDir(), "config.yaml")
	if err := storeDownload(path, strings.NewReader("known-good")); err != nil {
		t.Fatal(err)
	}
	for _, src := range []io.Reader{brokenConfigReader{}, strings.NewReader("")} {
		if err := storeDownload(path, src); err == nil || strings.Contains(err.Error(), "never-print-this") {
			t.Fatalf("failure not sanitized")
		}
		b, err := os.ReadFile(path)
		if err != nil || string(b) != "known-good" {
			t.Fatal("previous configuration was lost")
		}
		entries, _ := os.ReadDir(filepath.Dir(path))
		if len(entries) != 1 {
			t.Fatal("partial file left behind")
		}
	}
}

type trackedBody struct {
	io.Reader
	closed bool
}

func (b *trackedBody) Close() error { b.closed = true; return nil }
func TestNoHTTPErrorOrPartialResponseIsAProfile(t *testing.T) {
	for _, code := range []int{200, 204, 205, 206, 301, 401, 403, 404, 410, 429, 503} {
		body := &trackedBody{Reader: strings.NewReader("proxies: [an otherwise valid error payload]")}
		r, err := subscriptionBody(&http.Response{StatusCode: code, Body: body})
		if code == 200 {
			if err != nil || r == nil || body.closed {
				t.Fatal(code)
			}
			r.Close()
		} else if err == nil || r != nil || !body.closed {
			t.Fatal(code)
		}
	}
}
func TestSubscriptionRedirectStaysOnExactTLSOrigin(t *testing.T) {
	var externalHits int
	external := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) { externalHits++ }))
	defer external.Close()
	other := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) { externalHits++ }))
	defer other.Close()
	src := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/same":
			http.Redirect(w, r, "/ok", 302)
		case "/other":
			http.Redirect(w, r, other.URL, 302)
		case "/down":
			http.Redirect(w, r, external.URL, 302)
		case "/ok":
			if r.Header.Get("Referer") != "" {
				t.Error("URL leaked through referer")
			}
			w.WriteHeader(200)
		}
	}))
	defer src.Close()
	client := subscriptionClient(src.Client().Transport.(*http.Transport))
	for _, path := range []string{"/same", "/other", "/down"} {
		r, e := client.Get(src.URL + path + "?token=secret")
		if path == "/same" {
			if e != nil || r.StatusCode != 200 {
				t.Fatalf("same-origin denied: %v", e)
			}
			r.Body.Close()
		} else if !errors.Is(e, errDownloadTLS) {
			t.Fatalf("wrong redirect result: %v", e)
		}
	}
	if externalHits != 0 {
		t.Fatal("redirected request reached another origin")
	}
}

func TestUntrustedCertificateIsActionableWithoutURL(t *testing.T) {
	server := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) { t.Error("unexpected authorized request") }))
	defer server.Close()
	r, e := subscriptionClient(subscriptionTransport()).Get(server.URL + "/?token=fixture")
	if r != nil || e == nil || classifyDownloadError(e) != errDownloadCert || strings.Contains(classifyDownloadError(e).Error(), "fixture") {
		t.Fatal("untrusted certificate was not rejected with a redacted certificate error")
	}
}
