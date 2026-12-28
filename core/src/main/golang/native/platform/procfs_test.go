//go:build linux

package platform

import (
	"strconv"
	"strings"
	"testing"
)

// Reference retains the exact matching and error behavior of the original
// strings.Fields implementation for representative kernel ASCII rows.
func referenceSocketRowUID(row, local []byte, localIndex, uidIndex int) (int, bool) {
	fields := strings.Fields(string(row))
	if len(fields) <= localIndex || len(fields) <= uidIndex {
		return -1, false
	}
	if !strings.EqualFold(string(local), fields[localIndex]) {
		return -1, false
	}
	uid, err := strconv.Atoi(fields[uidIndex])
	if err != nil {
		return -1, true
	}
	return uid, true
}

func TestSocketRowUIDMatchesReference(t *testing.T) {
	for _, tc := range []struct {
		row, local string
		localIndex, uidIndex int
	}{
		{" 1: 0100007F:0016 00000000:0000 0A 00000000:00000000 00:00000000 00000000 10220 0 42", "0100007f:0016", 1, 7},
		{" 1: 00000000000000000000000001000000:0016 :: 0A 0:0 0:0 0 0 0 42", "00000000000000000000000001000000:0016", 1, 7},
		{" 1:\t0100007F:0016\t0 0 0 0 0\t10220", "0100007f:0017", 1, 7},
		{" 1: 0100007F:0016 0 0 0 0 0", "0100007f:0016", 1, 7},
		{" 1: 0100007F:0016 0 0 0 0 0 invalid", "0100007f:0016", 1, 7},
		{" 1: 0100007F:0016 0 0 0 0 0 99999999999999999999999999", "0100007f:0016", 1, 7},
		{" 1: 0100007F:0016 0 0 0 0 0 0", "0100007f:0016", 1, 7},
		{" 0 \r\n 0100007F:0016 \v\f", "0100007f:0016", 1, 0},
		{" 0100007F:0016", "0100007f:0016", 0, 0},
		{"", "0100007f:0016", 1, 7},
	} {
		row, local := []byte(tc.row), []byte(tc.local)
		wantUID, wantMatch := referenceSocketRowUID(row, local, tc.localIndex, tc.uidIndex)
		gotUID, gotMatch := socketRowUID(row, local, tc.localIndex, tc.uidIndex)
		if gotUID != wantUID || gotMatch != wantMatch {
			t.Fatalf("row %q: got (%d,%t), want (%d,%t)", tc.row, gotUID, gotMatch, wantUID, wantMatch)
		}
	}
}

func TestUnmatchedSocketRowDoesNotAllocate(t *testing.T) {
	row := []byte(" 1: 0100007F:0016 0 0 0 0 0 10220 0 42")
	local := []byte("0100007F:0017")
	if allocs := testing.AllocsPerRun(1000, func() {
		uid, matched := socketRowUID(row, local, 1, 7)
		if uid != -1 || matched {
			panic("nonmatching row classified")
		}
	}); allocs != 0 {
		t.Fatalf("nonmatching row allocated %f objects", allocs)
	}
}

func BenchmarkSocketRowUID(b *testing.B) {
	row := []byte(" 1: 0100007F:0016 00000000:0000 0A 00000000:00000000 00:00000000 00000000 10220 0 42")
	local := []byte("0100007F:0017")
	b.Run("previous", func(b *testing.B) {
		b.ReportAllocs()
		for i := 0; i < b.N; i++ {
			referenceSocketRowUID(row, local, 1, 7)
		}
	})
	b.Run("optimized", func(b *testing.B) {
		b.ReportAllocs()
		for i := 0; i < b.N; i++ {
			socketRowUID(row, local, 1, 7)
		}
	})
}
