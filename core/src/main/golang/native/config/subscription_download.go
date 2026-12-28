package config

import (
	"crypto/tls"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/http/httptrace"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"sync/atomic"
	"syscall"
	"time"
)

// Codes cross the Android bridge; never include URLs, response bodies or provider credentials.
var (
	errDownloadNetwork = errors.New("subscription:network")
	errDownloadInvalid = errors.New("subscription:invalid")
	errDownloadStorage = errors.New("subscription:storage")
)

var errDownloadTLS = errors.New("subscription:https")
var errDownloadCert = errors.New("subscription:cert")

func classifyDownloadError(err error) error {
	if errors.Is(err, errDownloadTLS) {
		return errDownloadTLS
	}
	var certErr *tls.CertificateVerificationError
	if errors.As(err, &certErr) {
		return errDownloadCert
	}
	return errDownloadNetwork
}

// No profile-added roots, userinfo or cross-origin redirects for subscription credentials.
// The caller supplies Mihomo's ordinary routing dialer when running inside the app.
func subscriptionClient(tr *http.Transport) *http.Client {
	return &http.Client{Transport: tr, Timeout: 60 * time.Second,
		CheckRedirect: func(req *http.Request, via []*http.Request) error {
			if len(via) == 0 || len(via) >= 5 || !sameHTTPSOrigin(via[0].URL, req.URL) {
				return errDownloadTLS
			}
			req.Header.Del("Referer") // original URL may contain a subscription token
			return nil
		},
	}
}

func sameHTTPSOrigin(a, b *url.URL) bool {
	secure := func(u *url.URL) bool { return u != nil && u.Scheme == "https" && u.Hostname() != "" && u.User == nil }
	port := func(u *url.URL) string {
		if u.Port() == "" {
			return "443"
		}
		return u.Port()
	}
	return secure(a) && secure(b) && strings.EqualFold(a.Hostname(), b.Hostname()) && port(a) == port(b)
}

func subscriptionTransport() *http.Transport {
	return &http.Transport{
		TLSClientConfig:   &tls.Config{MinVersion: tls.VersionTLS12},
		DisableKeepAlives: true, TLSHandshakeTimeout: 10 * time.Second,
	}
}

// The inner tunnel hands back a pipe before dialing the route. A reset can
// surface during TLS instead of DialContext. Retry once through the same
// transport, only before any hop has had a connection to send the token on.
func requestSubscription(tr *http.Transport, req *http.Request) (*http.Response, error) {
	client := subscriptionClient(tr)
	var connected atomic.Bool
	trace := &httptrace.ClientTrace{
		GotConn: func(httptrace.GotConnInfo) { connected.Store(true) },
	}
	ctx := req.Context() // fetch owns the deadline for both attempts and the body
	resp, err := client.Do(req.WithContext(httptrace.WithClientTrace(ctx, trace)))
	if err == nil || connected.Load() || ctx.Err() != nil || classifyDownloadError(err) != errDownloadNetwork {
		return resp, err
	}
	var networkErr net.Error
	if errors.Is(err, io.EOF) || errors.Is(err, io.ErrUnexpectedEOF) ||
		errors.Is(err, syscall.ECONNRESET) || errors.Is(err, syscall.EPIPE) ||
		(errors.As(err, &networkErr) && networkErr.Timeout()) {
		return client.Do(req)
	}
	return resp, err
}

func subscriptionBody(r *http.Response) (io.ReadCloser, error) {
	if r.StatusCode < 200 || r.StatusCode > 299 {
		r.Body.Close()
		return nil, fmt.Errorf("subscription:http:%d", r.StatusCode)
	}
	// No content, a reset or a partial response is not a complete configuration.
	if r.StatusCode == 204 || r.StatusCode == 205 || r.StatusCode == 206 {
		r.Body.Close()
		return nil, errDownloadInvalid
	}
	return r.Body, nil
}

// A failed/truncated transfer must never destroy an existing file, including provider caches.
func storeDownload(file string, src io.Reader) error {
	dir := filepath.Dir(file)
	if err := os.MkdirAll(dir, 0700); err != nil {
		return errDownloadStorage
	}
	f, err := os.CreateTemp(dir, ".download-*")
	if err != nil {
		return errDownloadStorage
	}
	defer os.Remove(f.Name())
	n, copyErr := io.Copy(f, src)
	closeErr := f.Close()
	if copyErr != nil {
		var pathErr *os.PathError
		if errors.As(copyErr, &pathErr) {
			return errDownloadStorage
		}
		return errDownloadNetwork
	}
	if n == 0 {
		return errDownloadInvalid
	}
	if closeErr != nil || os.Rename(f.Name(), file) != nil {
		return errDownloadStorage
	}
	return nil
}
