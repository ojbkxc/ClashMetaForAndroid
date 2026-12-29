package config

import (
	"context"
	"encoding/json"
	"io"
	"net"
	"net/http"
	U "net/url"
	"os"
	P "path"
	"time"

	"cfa/native/app"

	"github.com/metacubex/mihomo/component/dialer"
	"github.com/metacubex/mihomo/listener/inner"
)

type Status struct {
	Action      string   `json:"action"`
	Args        []string `json:"args"`
	Progress    int      `json:"progress"`
	MaxProgress int      `json:"max"`
}

func openUrl(ctx context.Context, url string) (io.ReadCloser, subscriptionMetadata, error) {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, url, nil)
	if err != nil || !sameHTTPSOrigin(req.URL, req.URL) {
		return nil, subscriptionMetadata{}, errDownloadTLS
	}
	req.Header.Set("User-Agent", "ClashMetaForAndroid/"+app.VersionName())
	tr := subscriptionTransport()
	if !rustImportOnly.Load() {
		tr.DialContext = func(ctx context.Context, network, addr string) (net.Conn, error) {
			if c, e := inner.HandleTcp(inner.GetTunnel(), addr, ""); e == nil {
				return c, nil
			}
			return dialer.DialContext(ctx, network, addr)
		}
	} // Rust: normal OS sockets, never enter the Mihomo tunnel.
	response, err := requestSubscription(tr, req)
	if err != nil {
		return nil, subscriptionMetadata{}, classifyDownloadError(err)
	}

	body, err := subscriptionBody(response)
	if err != nil {
		return nil, subscriptionMetadata{}, err
	}
	return body, cleanSubscriptionMetadata(response.Header), nil
}

func openContent(url string) (io.ReadCloser, error) {
	return app.OpenContent(url)
}

func fetch(url *U.URL, file string) (subscriptionMetadata, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 60*time.Second)
	defer cancel()

	var reader io.ReadCloser
	var err error
	var metadata subscriptionMetadata

	switch url.Scheme {
	case "http":
		return subscriptionMetadata{}, errDownloadTLS
	case "https":
		reader, metadata, err = openUrl(ctx, url.String())
	case "content":
		reader, err = openContent(url.String())
	default:
		err = errDownloadInvalid
	}

	if err != nil {
		if url.Scheme == "content" {
			return subscriptionMetadata{}, errDownloadInvalid
		}
		return subscriptionMetadata{}, err
	}

	defer reader.Close()

	if err := storeDownload(file, reader); err != nil {
		return subscriptionMetadata{}, err
	}
	return metadata, nil
}

func FetchAndValid(
	path string,
	url string,
	force bool,
	reportStatus func(string),
) error {
	configPath := P.Join(path, "config.yaml")
	var metadata subscriptionMetadata
	// This is a bounded copy of the previous validated primary, staged only
	// for the same source/profile. Never retain it after the forced fetch.
	var previous []byte

	if _, err := os.Stat(configPath); os.IsNotExist(err) || force {
		url, err := U.Parse(url)
		if err != nil {
			return errDownloadInvalid
		}

		bytes, _ := json.Marshal(&Status{
			Action:      "FetchConfiguration",
			Args:        []string{url.Host},
			Progress:    -1,
			MaxProgress: -1,
		})

		reportStatus(string(bytes))

		if force {
			previous = readPreviousConvertedProfile(configPath)
		}
		metadata, err = fetch(url, configPath)
		if err != nil {
			return err
		}
	}

	if err := normalizePrimarySubscriptionForEngine(configPath, rustImportOnly.Load() && !force && url == "", previous); err != nil {
		return err
	}

	if rustImportOnly.Load() {
		// No Mihomo parser, providers, sockets or live config are activated here.
		// Kotlin validates the staged payload with Meow before install/rename.
		reportStatus(`{"action":"Verifying","args":[],"progress":65535,"max":65535}`)
		if metadata.present {
			data, _ := json.Marshal(&Status{Action: "SubscriptionMetadata", Args: []string{metadata.userInfo, metadata.interval}, Progress: 65535, MaxProgress: 65535})
			reportStatus(string(data))
		}
		return nil
	}
	rawCfg, err := UnmarshalAndPatch(path)
	if err != nil {
		return safeSubscriptionError(err)
	}
	if err := validatePrimaryImportAuthentication(rawCfg); err != nil {
		return err
	}

	var providerErr error
	forEachProviders(rawCfg, func(index int, total int, name string, provider map[string]any, prefix string) {
		if providerErr != nil {
			return
		}
		bytes, _ := json.Marshal(&Status{
			Action:      "FetchProviders",
			Args:        []string{name},
			Progress:    index,
			MaxProgress: total,
		})

		reportStatus(string(bytes))

		u, uok := provider["url"]
		p, pok := provider["path"]

		if !uok || !pok {
			return
		}

		us, uok := u.(string)
		ps, pok := p.(string)

		if !uok || !pok {
			return
		}

		url, err := U.Parse(us)
		if err != nil {
			providerErr = errDownloadInvalid
			return
		}

		if url.Scheme != "https" || !sameHTTPSOrigin(url, url) {
			providerErr = errDownloadTLS
			return
		}
		if _, err := os.Stat(ps); err == nil {
			return
		}
		_, providerErr = fetch(url, ps)
	})
	if providerErr != nil {
		return providerErr
	}

	bytes, _ := json.Marshal(&Status{
		Action:      "Verifying",
		Args:        []string{},
		Progress:    0xffff,
		MaxProgress: 0xffff,
	})

	reportStatus(string(bytes))

	if err := validateUnappliedConfig(rawCfg); err != nil {
		return safeSubscriptionError(err)
	}

	// Do not expose arbitrary provider headers or metadata from incomplete or
	// invalid downloads. Only metadata from the validated primary response.
	if metadata.present {
		data, _ := json.Marshal(&Status{Action: "SubscriptionMetadata",
			Args: []string{metadata.userInfo, metadata.interval}, Progress: 0xffff, MaxProgress: 0xffff})
		reportStatus(string(data))
	}
	return nil
}
