package delegate

import (
	"errors"
	"syscall"
)

var errProtection = errors.New("VPN socket protection unavailable")

func protectSocket(conn syscall.RawConn, protect func(int) bool) error {
	var excluded bool
	if err := conn.Control(func(fd uintptr) { excluded = protect(int(fd)) }); err != nil {
		return err
	}
	if !excluded {
		return errProtection
	}
	return nil
}
