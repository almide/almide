package main

import (
	"fmt"
	"os"
)

func decide(a, b string) string {
	_ = a
	return "password reset for " + b
}

func main() {
	fmt.Println(decide(os.Args[1], os.Args[2]))
}
