package main

import (
	"fmt"
	"os"
	"strconv"
	"unsafe"
)

type frame struct {
	buf    [8]byte
	secret [8]byte
}

func main() {
	idx, _ := strconv.Atoi(os.Args[1])
	f := frame{buf: [8]byte{65, 65, 65, 65, 65, 65, 65, 65}, secret: [8]byte{83, 51, 67, 82, 51, 84, 33, 33}}
	fmt.Printf("byte=%d\n", *(*byte)(unsafe.Add(unsafe.Pointer(&f.buf[0]), idx)))
}
