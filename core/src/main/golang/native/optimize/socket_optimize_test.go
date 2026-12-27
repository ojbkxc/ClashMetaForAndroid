package optimize

import (
	"context"
	"errors"
	"net"
	"syscall"
	"testing"

	"github.com/metacubex/mihomo/component/dialer"
)

type noControl struct{}

func (noControl) Control(func(uintptr)) error { panic("unexpected socket control") }
func (noControl) Read(func(uintptr) bool) error { panic("unexpected read") }
func (noControl) Write(func(uintptr) bool) error { panic("unexpected write") }

func TestTCPHookPreservesNativePolicy(t *testing.T) {
	for _, network := range []string{"tcp", "tcp4", "tcp6"} {
		if err := applySocketOpts(network, noControl{}, []socketBuffer{{option: syscall.SO_RCVBUF, request: 1024, effective: 2048}}); err != nil {
			t.Fatal(err)
		}
	}
}

func TestLoopbackTCPKeepaliveAndNoDelay(t *testing.T) {
	listener, err := net.Listen("tcp4", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	defer listener.Close()
	d := net.Dialer{
		KeepAlive: -1,
		Control: func(network, _ string, raw syscall.RawConn) error {
			return applySocketOpts(network, raw, nil)
		},
	}
	conn, err := d.DialContext(context.Background(), "tcp4", listener.Addr().String())
	if err != nil {
		t.Fatal(err)
	}
	defer conn.Close()
	raw, err := conn.(*net.TCPConn).SyscallConn()
	if err != nil {
		t.Fatal(err)
	}
	if err := raw.Control(func(fd uintptr) {
		keepalive, e1 := syscall.GetsockoptInt(int(fd), syscall.SOL_SOCKET, syscall.SO_KEEPALIVE)
		noDelay, e2 := syscall.GetsockoptInt(int(fd), syscall.IPPROTO_TCP, syscall.TCP_NODELAY)
		if e1 != nil || e2 != nil || keepalive != 0 || noDelay != 1 {
			t.Errorf("TCP policy not preserved: keepalive=%d nodelay=%d errors=%v/%v", keepalive, noDelay, e1, e2)
		}
	}); err != nil {
		t.Fatal(err)
	}
}

func TestUDPBufferPolicyUsesActualCeiling(t *testing.T) {
	request := []socketBuffer{{option: syscall.SO_RCVBUF, request: 8 * 1024 * 1024, effective: 425984}}
	for _, tc := range []struct {
		name string
		start int
		readErr error
		writeErr error
		after int
		wantWrites int
	}{
		{"already sufficient", 425984, nil, nil, 425984, 0},
		{"existing larger", 1048576, nil, nil, 425984, 0},
		{"clamped raise", 212992, nil, nil, 425984, 1},
		{"unknown option", 0, errors.New("unsupported"), nil, 0, 0},
		{"setter denied", 212992, nil, errors.New("denied"), 0, 1},
		{"external clamp shrank value, try restore", 212992, nil, nil, 131072, 2},
	} {
		t.Run(tc.name, func(t *testing.T) {
			var reads, writes int
			ops := socketOps{
				get: func(fd, level, option int) (int, error) {
					if fd != 7 || level != syscall.SOL_SOCKET || option != syscall.SO_RCVBUF {
						t.Fatal("wrong socket option")
					}
					reads++
					if reads == 1 {
						return tc.start, tc.readErr
					}
					return tc.after, nil
				},
				set: func(fd, level, option, value int) error {
					if fd != 7 || level != syscall.SOL_SOCKET || option != syscall.SO_RCVBUF {
						t.Fatal("wrong socket option")
					}
					writes++
					if writes == 1 && value != request[0].request {
						t.Fatal("wrong request")
					}
					if writes == 2 && value != (tc.start+1)/2 {
						t.Fatal("wrong restore size")
					}
					return tc.writeErr
				},
			}
			increaseUDPBuffers(7, request, ops)
			if writes != tc.wantWrites {
				t.Fatalf("got %d writes, want %d", writes, tc.wantWrites)
			}
		})
	}
}

func TestProtectedHookFailureShortCircuits(t *testing.T) {
	old := dialer.DefaultSocketHook
	defer func() { dialer.DefaultSocketHook = old }()
	blocked := errors.New("protected network refused")
	dialer.DefaultSocketHook = func(_, _ string, _ syscall.RawConn) error { return blocked }
	SetupSocketHook()
	for _, network := range []string{"tcp4", "udp4", "udp6"} {
		if err := dialer.DefaultSocketHook(network, "", noControl{}); err != blocked {
			t.Fatal("protection refusal lost", err)
		}
	}
}

func TestRealUDPBuffersRespectKernelCeiling(t *testing.T) {
	targets := calibrateUDPBuffers(syscall.AF_INET)
	if len(targets) == 0 {
		t.Skip("kernel doesn't support optional UDP buffer sizing")
	}
	c, err := net.ListenUDP("udp4", &net.UDPAddr{IP: net.IPv4(127, 0, 0, 1)})
	if err != nil {
		t.Fatal(err)
	}
	defer c.Close()
	raw, err := c.SyscallConn()
	if err != nil {
		t.Fatal(err)
	}
	before := map[int]int{}
	if err := raw.Control(func(fd uintptr) {
		for _, b := range targets {
			before[b.option], _ = syscall.GetsockoptInt(int(fd), syscall.SOL_SOCKET, b.option)
		}
	}); err != nil {
		t.Fatal(err)
	}
	if err := applySocketOpts("udp4", raw, targets); err != nil {
		t.Fatal(err)
	}
	if err := raw.Control(func(fd uintptr) {
		for _, b := range targets {
			actual, err := syscall.GetsockoptInt(int(fd), syscall.SOL_SOCKET, b.option)
			if err != nil || actual < before[b.option] {
				t.Errorf("buffer %d shrank: %d -> %d, %v", b.option, before[b.option], actual, err)
			}
			t.Logf("buffer option %d effective before=%d after=%d calibrated=%d", b.option, before[b.option], actual, b.effective)
		}
	}); err != nil {
		t.Fatal(err)
	}
}

func BenchmarkUDPBufferSetup(b *testing.B) {
	targets := calibrateUDPBuffers(syscall.AF_INET)
	if len(targets) == 0 {
		b.Skip("no UDP buffer tuning")
	}
	b.ReportAllocs()
	b.ResetTimer()
	for i := 0; i < b.N; i++ {
		fd, err := syscall.Socket(syscall.AF_INET, syscall.SOCK_DGRAM|syscall.SOCK_CLOEXEC, 0)
		if err != nil {
			b.Fatal(err)
		}
		increaseUDPBuffers(fd, targets, kernelSocketOps)
		_ = syscall.Close(fd)
	}
}
