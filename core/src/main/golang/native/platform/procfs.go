//go:build linux
// +build linux

package platform

import (
	"bufio"
	"bytes"
	"encoding/binary"
	"encoding/hex"
	"fmt"
	"net"
	"os"
	"strconv"
	"strings"
	"unsafe"
)

var netIndexOfLocal = -1
var netIndexOfUid = -1

var nativeEndian binary.ByteOrder

func QuerySocketUidFromProcFs(source, _ net.Addr) int {
	if netIndexOfLocal < 0 || netIndexOfUid < 0 {
		return -1
	}

	network := source.Network()

	if strings.HasSuffix(network, "4") || strings.HasSuffix(network, "6") {
		network = network[:len(network)-1]
	}

	path := "/proc/net/" + network

	var sIP net.IP
	var sPort int

	switch s := source.(type) {
	case *net.TCPAddr:
		sIP = s.IP
		sPort = s.Port
	case *net.UDPAddr:
		sIP = s.IP
		sPort = s.Port
	default:
		return -1
	}

	sIP = sIP.To16()
	if sIP == nil {
		return -1
	}

	uid := doQuery(path+"6", sIP, sPort)
	if uid == -1 {
		sIP = sIP.To4()
		if sIP == nil {
			return -1
		}
		uid = doQuery(path, sIP, sPort)
	}

	return uid
}

func doQuery(path string, sIP net.IP, sPort int) int {
	file, err := os.Open(path)
	if err != nil {
		return -1
	}

	defer file.Close()

	reader := bufio.NewReader(file)

	var portBytes [2]byte

	binary.BigEndian.PutUint16(portBytes[:], uint16(sPort))

	local := []byte(fmt.Sprintf("%s:%s", hex.EncodeToString(nativeEndianIP(sIP)), hex.EncodeToString(portBytes[:])))

	for {
		row, _, err := reader.ReadLine()
		if err != nil {
			return -1
		}

		if uid, matched := socketRowUID(row, local, netIndexOfLocal, netIndexOfUid); matched {
			return uid
		}
	}
}

// /proc/net/{tcp,udp}{,6} contains ASCII fields. Scan only the two
// needed columns, borrowing the reader's byte slice instead of allocating a
// string and a slice of all fields for every unrelated socket in the table.
// The boolean distinguishes no match from a matching row with an invalid UID,
// preserving the previous first-match behavior.
func socketRowUID(row, local []byte, localIndex, uidIndex int) (int, bool) {
	if localIndex < 0 || uidIndex < 0 {
		return -1, false
	}
	endIndex := localIndex
	if uidIndex > endIndex {
		endIndex = uidIndex
	}
	var uidField []byte
	for i, column := 0, 0; column <= endIndex; column++ {
		for i < len(row) && procSpace(row[i]) {
			i++
		}
		start := i
		for i < len(row) && !procSpace(row[i]) {
			i++
		}
		if i == start {
			return -1, false
		}
		field := row[start:i]
		if column == localIndex && !bytes.EqualFold(local, field) {
			return -1, false
		}
		if column == uidIndex {
			uidField = field
		}
	}
	uid, err := strconv.Atoi(string(uidField))
	if err != nil {
		return -1, true
	}
	return uid, true
}

func procSpace(c byte) bool {
	return c == ' ' || (c >= '\t' && c <= '\r')
}

func nativeEndianIP(ip net.IP) []byte {
	result := make([]byte, len(ip))

	for i := 0; i < len(ip); i += 4 {
		value := binary.BigEndian.Uint32(ip[i:])

		nativeEndian.PutUint32(result[i:], value)
	}

	return result
}

func init() {
	file, err := os.Open("/proc/net/tcp")
	if err != nil {
		return
	}

	defer file.Close()

	reader := bufio.NewReader(file)

	header, _, err := reader.ReadLine()
	if err != nil {
		return
	}

	columns := strings.Fields(string(header))

	var txQueue, rxQueue, tr, tmWhen bool

	for idx, col := range columns {
		offset := 0

		if txQueue && rxQueue {
			offset--
		}

		if tr && tmWhen {
			offset--
		}

		switch col {
		case "tx_queue":
			txQueue = true
		case "rx_queue":
			rxQueue = true
		case "tr":
			tr = true
		case "tm->when":
			tmWhen = true
		case "local_address":
			netIndexOfLocal = idx + offset
		case "uid":
			netIndexOfUid = idx + offset
		}
	}
}

func init() {
	var x uint32 = 0x01020304
	if *(*byte)(unsafe.Pointer(&x)) == 0x01 {
		nativeEndian = binary.BigEndian
	} else {
		nativeEndian = binary.LittleEndian
	}
}
