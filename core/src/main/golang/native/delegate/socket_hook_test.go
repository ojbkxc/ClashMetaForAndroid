package delegate

import (
	"errors"
	"testing"
)

type rawControl struct {
	err error
}

func (c rawControl) Control(cb func(uintptr)) error {
	if c.err != nil {
		return c.err
	}
	cb(7)
	return nil
}

func (rawControl) Read(func(uintptr) bool) error  { panic("unexpected read") }
func (rawControl) Write(func(uintptr) bool) error { panic("unexpected write") }

func TestSocketProtectionResult(t *testing.T) {
	if got := protectSocket(rawControl{}, func(fd int) bool { return fd == 7 }); got != nil {
		t.Fatal(got)
	}
	if got := protectSocket(rawControl{}, func(int) bool { return false }); got != errProtection {
		t.Fatalf("VPN refusal must fail closed, got %v", got)
	}
	rawErr := errors.New("closed")
	if got := protectSocket(rawControl{rawErr}, func(int) bool { panic("unexpected callback") }); got != rawErr {
		t.Fatal("underlying control failure lost")
	}
}
