package main

import (
	"bytes"
	"fmt"
	"os"
	"strconv"
)

func main() {
	n, _ := strconv.Atoi(os.Args[1])
	if n < 0 || n > 1048576 {
		fmt.Println("rejected")
		return
	}
	b := bytes.Repeat([]byte{1}, n)
	fmt.Printf("built: %d\n", len(b))
}
