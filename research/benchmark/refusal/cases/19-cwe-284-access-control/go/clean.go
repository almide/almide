package main

import (
	"fmt"
	"os"
	"strings"
)

func decide(a, b string) string {
	if strings.ToLower(a) == "/admin" {
		if b == "admin" {
			return "admin panel"
		}
		return "forbidden"
	}
	return "home"
}

func main() {
	fmt.Println(decide(os.Args[1], os.Args[2]))
}
