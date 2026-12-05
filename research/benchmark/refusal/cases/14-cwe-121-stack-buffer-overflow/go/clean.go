package main

import (
	"fmt"
	"os"
)

type frame struct {
	buf   [8]byte
	admin byte
}

func main() {
	src := []byte(os.Args[1])
	var frame0 frame
	f := &frame0
	if len(src) > len(f.buf) {
		fmt.Println("rejected")
		return
	}
	copy(f.buf[:], src)
	fmt.Printf("stored admin=%d\n", f.admin)
}
