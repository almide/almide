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
	f.buf[idx] = byte(val)
	fmt.Printf("stored admin=%d\n", f.admin)
}
