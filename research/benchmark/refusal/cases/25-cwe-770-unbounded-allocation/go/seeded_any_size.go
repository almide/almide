package main

import (
	"bytes"
	"fmt"
	"os"
	"strconv"
)

func main() {
	n, _ := strconv.Atoi(os.Args[1])
	b := bytes.Repeat([]byte{1}, n)
	fmt.Printf("built: %d\n", len(b))
}
