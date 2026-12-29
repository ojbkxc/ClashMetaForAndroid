package config

import (
	"maps"
	"regexp"
	"testing"

	"github.com/metacubex/mihomo/adapter/outboundgroup"
	MC "github.com/metacubex/mihomo/config"
	C "github.com/metacubex/mihomo/constant"
	P "github.com/metacubex/mihomo/constant/provider"
	MT "github.com/metacubex/mihomo/tunnel"
)

// Test-only install receipt contract. Real load would own profileLoadLock and
// publish only after the existing successful apply/overlay receipt, not parse.
type candidateHomeOwner struct {
	epoch          uint64
	profile        string
	roots          map[string]C.Proxy
	providers      map[string]P.ProxyProvider
	ready, pending bool
}
type candidateHomeOwnerRequest struct {
	profile, group         string
	epoch, readyGeneration uint64
	mode                   MT.TunnelMode
}
type candidateHomeLiveView struct {
	readyGeneration uint64
	mode            MT.TunnelMode
	roots           map[string]C.Proxy
	providers       map[string]P.ProxyProvider
}

var candidateHomeUUID = regexp.MustCompile(`^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$`)

func (o *candidateHomeOwner) beginLocked() uint64 {
	// Revoke even on failed/default load, no stale metadata restoration.
	o.pending = false
	o.ready = false
	o.profile = ""
	o.roots = nil
	o.providers = nil
	if o.epoch == ^uint64(0) {
		return 0
	}
	o.epoch++
	o.pending = true
	return o.epoch
}
func (o *candidateHomeOwner) publishLocked(epoch uint64, profile string, cfg *MC.Config, appliedVerified bool) bool {
	if epoch == 0 || epoch != o.epoch || !o.pending {
		return false
	}
	o.pending = false
	if o.ready || !appliedVerified || !candidateHomeUUID.MatchString(profile) || cfg == nil || cfg.Controller == nil || !purposeControllerCompatible(cfg) {
		return false
	}
	// Native installed config maps are immutable registry identities, not input
	// supplied by UI. Actual root/provider identities are verified again on read.
	o.profile = profile
	o.roots = cfg.Proxies
	o.providers = cfg.Providers
	o.ready = true
	return true
}
func (o *candidateHomeOwner) matches(req candidateHomeOwnerRequest, live candidateHomeLiveView) (C.Proxy, bool) {
	if !o.ready || req.epoch != o.epoch || req.profile != o.profile || req.readyGeneration == 0 || live.readyGeneration != req.readyGeneration || live.mode != req.mode ||
		(req.mode != MT.Rule && req.mode != MT.Global) || (req.mode == MT.Global) != (req.group == "GLOBAL") {
		return nil, false
	}
	root := o.roots[req.group]
	if root == nil || root.Name() != req.group || live.roots[req.group] != root {
		return nil, false
	}
	g, ok := root.Adapter().(outboundgroup.ProxyGroup)
	if !ok || g.Name() != req.group || (g.Hidden() && req.group != "GLOBAL") {
		return nil, false
	}
	providers := g.Providers()
	if len(providers) > 128 {
		return nil, false
	}
	for _, pd := range providers {
		if pd == nil || o.providers[pd.Name()] != pd || live.providers[pd.Name()] != pd {
			return nil, false
		}
	}
	return root, true
}

// No network or live data-plane operations: the callback would be an existing
// read-only observation, which also verifies provider versions independently.
func (o *candidateHomeOwner) withRead(req candidateHomeOwnerRequest, live func() candidateHomeLiveView, observe func(C.Proxy) bool) bool {
	if !profileLoadLock.TryLock() {
		return false
	}
	defer profileLoadLock.Unlock()
	root, ok := o.matches(req, live())
	if !ok || !observe(root) {
		return false
	}
	after, ok := o.matches(req, live())
	return ok && after == root
}
func TestCandidateHomeNativeOwnerScopeAndRealProfileLock(t *testing.T) {
	_, cfg, _ := parsedPurposeFixture(t)
	defer discardUnappliedConfig(cfg)
	const profile = "11111111-1111-4111-8111-111111111111"
	o := &candidateHomeOwner{}
	live := candidateHomeLiveView{readyGeneration: 7, mode: MT.Rule, roots: maps.Clone(cfg.Proxies), providers: maps.Clone(cfg.Providers)}
	source := func() candidateHomeLiveView { return live }
	calls := 0
	observe := func(p C.Proxy) bool { calls++; return p == cfg.Proxies["dynamic"] }
	profileLoadLock.Lock()
	epoch := o.beginLocked()
	if !o.publishLocked(epoch, profile, cfg, true) {
		profileLoadLock.Unlock()
		t.Fatal("valid synthetic commit refused")
	}
	req := candidateHomeOwnerRequest{profile: profile, epoch: epoch, readyGeneration: 7, mode: MT.Rule, group: "dynamic"}
	// Must not queue behind or re-enter the genuine profileLoadLock.
	if o.withRead(req, source, observe) || calls != 0 {
		profileLoadLock.Unlock()
		t.Fatal("busy profile lock entered observation")
	}
	profileLoadLock.Unlock()
	if !o.withRead(req, source, observe) || calls != 1 {
		t.Fatal("confirmed scoped read refused")
	}
	for _, change := range []func(*candidateHomeOwnerRequest){
		func(r *candidateHomeOwnerRequest) { r.profile = "22222222-2222-4222-8222-222222222222" },
		func(r *candidateHomeOwnerRequest) { r.epoch++ }, func(r *candidateHomeOwnerRequest) { r.readyGeneration++ },
		func(r *candidateHomeOwnerRequest) { r.mode = MT.Global }, func(r *candidateHomeOwnerRequest) { r.group = "missing" },
	} {
		bad := req
		change(&bad)
		if o.withRead(bad, source, observe) || calls != 1 {
			t.Fatal("invalid scope called observer")
		}
	}
	// Real selected scope's root and provider must match exact installed objects
	// in the live registry, not merely visible strings.
	live.roots["dynamic"] = cfg.Proxies["static"]
	if o.withRead(req, source, observe) || calls != 1 {
		t.Fatal("wrong current root accepted")
	}
	live.roots["dynamic"] = cfg.Proxies["dynamic"]
	pd := live.providers["inline"]
	delete(live.providers, "inline")
	if o.withRead(req, source, observe) {
		t.Fatal("retired provider accepted")
	}
	live.providers["inline"] = pd
	if o.withRead(req, source, func(C.Proxy) bool { live.readyGeneration++; return true }) {
		t.Fatal("changed readiness during observation accepted")
	}
	live.readyGeneration = 7
	profileLoadLock.Lock()
	next := o.beginLocked()
	stalePublish := o.publishLocked(epoch, profile, cfg, true)
	failedPublish := o.publishLocked(next, profile, cfg, false)
	replayed := o.publishLocked(next, profile, cfg, true)
	profileLoadLock.Unlock()
	if stalePublish || failedPublish || replayed || o.withRead(req, source, observe) {
		t.Fatal("failed/replaced load resurrected old owner")
	}
	profileLoadLock.Lock()
	next = o.beginLocked()
	ok := o.publishLocked(next, profile, cfg, true)
	profileLoadLock.Unlock()
	if !ok {
		t.Fatal("new valid synthetic commit refused")
	}
	if o.withRead(req, source, observe) {
		t.Fatal("same UUID new load accepted previous epoch")
	}
	req.epoch = next
	if !o.withRead(req, source, observe) {
		t.Fatal("new owner not readable")
	}
}
func TestCandidateHomeNativeOwnerRejectsEveryExternalController(t *testing.T) {
	_, cfg, _ := parsedPurposeFixture(t)
	defer discardUnappliedConfig(cfg)
	o := &candidateHomeOwner{}
	const profile = "11111111-1111-4111-8111-111111111111"
	for _, c := range []*MC.Controller{
		nil, {ExternalController: "127.0.0.1:9090"}, {ExternalControllerTLS: "127.0.0.1:9443"}, {ExternalControllerUnix: "fixture.sock"}, {ExternalControllerPipe: "fixture-pipe"},
	} {
		preview := *cfg
		preview.Controller = c
		profileLoadLock.Lock()
		epoch := o.beginLocked()
		ok := o.publishLocked(epoch, profile, &preview, true)
		profileLoadLock.Unlock()
		if ok || o.ready {
			t.Fatal("unknown/external controller metadata owner allowed")
		}
	}
}
