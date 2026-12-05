package main

import (
	"fmt"
	"os"
	"strconv"
)

type frame struct {
	buf   [8]byte
	admin byte
}

func main() {
	idx, _ := strconv.Atoi(os.Args[1])
	val, _ := strconv.Atoi(os.Args[2])
	var f frame
	if idx < 0 || idx >= len(f.buf) {
		fmt.Println("rejected")
		return
	}
	f.buf[idx] = byte(val)
	fmt.Printf("stored admin=%d\n", f.admin)
}
