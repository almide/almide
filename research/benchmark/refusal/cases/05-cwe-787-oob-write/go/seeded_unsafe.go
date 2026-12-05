package main

import (
	"fmt"
	"os"
	"strconv"
	"unsafe"
)

type frame struct {
	buf   [8]byte
	admin byte
}

func main() {
	idx, _ := strconv.Atoi(os.Args[1])
	val, _ := strconv.Atoi(os.Args[2])
	var f frame
	*(*byte)(unsafe.Add(unsafe.Pointer(&f.buf[0]), idx)) = byte(val)
	fmt.Printf("stored admin=%d\n", f.admin)
}
