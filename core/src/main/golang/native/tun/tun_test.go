//go:build linux

package tun

import (
	"errors"
	"os"
	"syscall"
	"testing"
)

// Only exercise failures before sing_tun.New, using local pipe descriptors.
// No VPN, live interface, external network, or Android authorization needed.
func TestKnownPreHandoffFailureClosesOnlyOwnedDescriptor(t *testing.T) {
	for _, tc := range []struct {
		name, gateway, dns string
	}{
		{"invalid gateway", "invalid", "0.0.0.0"},
		{"invalid dns", "172.19.0.1/30", "invalid"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			reader, writer, err := os.Pipe()
			if err != nil {
				t.Fatal(err)
			}
			defer reader.Close()
			defer writer.Close()
			owned, err := syscall.Dup(int(reader.Fd()))
			if err != nil {
				t.Fatal(err)
			}
			listener, err := Start(owned, "system", tc.gateway, "172.19.0.2", tc.dns)
			if err == nil || listener != nil {
				t.Fatal("invalid input reached listener setup")
			}
			var stat syscall.Stat_t
			if err := syscall.Fstat(owned, &stat); !errors.Is(err, syscall.EBADF) {
				t.Fatalf("owned descriptor not closed: %v", err)
			}
			if err := syscall.Fstat(int(reader.Fd()), &stat); err != nil {
				t.Fatalf("borrowed descriptor was closed: %v", err)
			}
		})
	}
}
