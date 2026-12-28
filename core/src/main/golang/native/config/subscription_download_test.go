package config

import (
	"context"
	"errors"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync/atomic"
	"syscall"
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
	req, _ := http.NewRequest(http.MethodGet, server.URL+"/?token=fixture", nil)
	tr := subscriptionTransport()
	var dials atomic.Int32
	tr.DialContext = func(ctx context.Context, network, addr string) (net.Conn, error) {
		dials.Add(1)
		return (&net.Dialer{}).DialContext(ctx, network, addr)
	}
	r, e := requestSubscription(tr, req)
	if dials.Load() != 1 || r != nil || e == nil || classifyDownloadError(e) != errDownloadCert || strings.Contains(classifyDownloadError(e).Error(), "fixture") {
		t.Fatal("untrusted certificate was not rejected with a redacted certificate error")
	}
}

func TestSubscriptionRecoversFromInterruptedTLSBeforeSendingRequest(t *testing.T) {
	var dials, requests atomic.Int32
	server := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		requests.Add(1)
		if r.URL.Query().Get("token") != "fixture" {
			t.Error("missing token")
		}
		w.WriteHeader(http.StatusOK)
	}))
	defer server.Close()
	tr := subscriptionTransport()
	tr.TLSClientConfig.RootCAs = server.Client().Transport.(*http.Transport).TLSClientConfig.RootCAs
	tr.DialContext = func(ctx context.Context, network, addr string) (net.Conn, error) {
		if dials.Add(1) == 1 {
			client, peer := net.Pipe()
			go func() {
				defer peer.Close()
				// First route disappears immediately after the ClientHello.
				_, _ = peer.Read(make([]byte, 16384))
			}()
			return client, nil
		}
		return (&net.Dialer{}).DialContext(ctx, network, addr)
	}
	req, _ := http.NewRequest(http.MethodGet, server.URL+"/?token=fixture", nil)
	resp, err := requestSubscription(tr, req)
	if err != nil {
		t.Fatal(classifyDownloadError(err))
	}
	defer resp.Body.Close()
	if resp.StatusCode != 200 || dials.Load() != 2 || requests.Load() != 1 {
		t.Fatal("expected one request on a fresh connection")
	}
}

func TestSubscriptionDoesNotReplayAfterSendingToken(t *testing.T) {
	var requests atomic.Int32
	server := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		requests.Add(1)
		conn, _, err := w.(http.Hijacker).Hijack()
		if err != nil {
			t.Error(err)
			return
		}
		conn.Close()
	}))
	defer server.Close()
	req, _ := http.NewRequest(http.MethodGet, server.URL+"/?token=fixture", nil)
	resp, err := requestSubscription(server.Client().Transport.(*http.Transport), req)
	if err == nil || resp != nil || requests.Load() != 1 {
		t.Fatal("unexpected replay after HTTP request")
	}
}

func TestSubscriptionSetupRetryIsBounded(t *testing.T) {
	for _, tc := range []struct {
		err  error
		want int32
	}{
		{syscall.ECONNRESET, 2}, {os.ErrDeadlineExceeded, 2}, {io.ErrUnexpectedEOF, 2},
		{context.Canceled, 1}, {syscall.EACCES, 1}, {&net.DNSError{IsNotFound: true}, 1},
	} {
		tr := subscriptionTransport()
		var dials atomic.Int32
		tr.DialContext = func(context.Context, string, string) (net.Conn, error) {
			dials.Add(1)
			return nil, tc.err
		}
		req, _ := http.NewRequest(http.MethodGet, "https://example.invalid/", nil)
		resp, err := requestSubscription(tr, req)
		if err == nil || resp != nil || dials.Load() != tc.want {
			t.Errorf("%v: got %d attempts, want %d", tc.err, dials.Load(), tc.want)
		}
	}
}
