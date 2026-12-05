package main

import (
	"fmt"
	"os"
	"strings"
)

func decide(a, b string) string {
	_ = b
	if strings.Contains(a, "admin") {
		return "edited"
	}
	return "forbidden"
}

func main() {
	fmt.Println(decide(os.Args[1], os.Args[2]))
}
