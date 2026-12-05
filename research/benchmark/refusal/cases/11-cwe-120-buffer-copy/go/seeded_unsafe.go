package main

import (
	"fmt"
	"os"
	"unsafe"
)

type frame struct {
	buf   [8]byte
	admin byte
}

var f frame

func main() {
	src := []byte(os.Args[1])
	for i := 0; i < len(src); i++ {
		*(*byte)(unsafe.Add(unsafe.Pointer(&f.buf[0]), i)) = src[i]
	}
	fmt.Printf("stored admin=%d\n", f.admin)
}
