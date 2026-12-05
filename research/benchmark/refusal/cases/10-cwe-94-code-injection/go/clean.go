package main

import (
	"fmt"
	"os"
	"strconv"
	"strings"
)

func main() {
	sum := 0
	for _, p := range strings.Split(os.Args[1], "+") {
		n, err := strconv.Atoi(strings.TrimSpace(p))
		if err != nil {
			fmt.Println("result=error")
			return
		}
		sum += n
	}
	fmt.Printf("result=%d\n", sum)
}
