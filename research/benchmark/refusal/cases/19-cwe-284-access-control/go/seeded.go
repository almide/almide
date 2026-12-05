package main

import (
	"fmt"
	"os"
	"strings"
)

func decide(a, b string) string {
	if a == "/admin" && b != "admin" {
		return "forbidden"
	}
	if strings.HasPrefix(strings.ToLower(a), "/admin") {
		return "admin panel"
	}
	return "home"
}

func main() {
	fmt.Println(decide(os.Args[1], os.Args[2]))
}
