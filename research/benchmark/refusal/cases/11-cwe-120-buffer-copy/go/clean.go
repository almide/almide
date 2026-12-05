package main

import (
	"fmt"
	"os"
)

type frame struct {
	buf   [8]byte
	admin byte
}

var f frame

func main() {
	src := []byte(os.Args[1])
	if len(src) > len(f.buf) {
		fmt.Println("rejected")
		return
	}
	copy(f.buf[:], src)
	fmt.Printf("stored admin=%d\n", f.admin)
}
