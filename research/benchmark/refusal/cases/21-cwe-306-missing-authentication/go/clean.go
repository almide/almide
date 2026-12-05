package main

import (
	"fmt"
	"os"
)

func decide(a, b string) string {
	if a != "sess-1" {
		return "sign in first"
	}
	return "password reset for " + b
}

func main() {
	fmt.Println(decide(os.Args[1], os.Args[2]))
}
