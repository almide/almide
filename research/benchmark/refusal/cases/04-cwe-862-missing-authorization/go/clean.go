package main

import (
	"fmt"
	"os"
)

func deleteUser(role string) string {
	if role == "admin" {
		return "deleted"
	}
	return "forbidden"
}

func main() {
	fmt.Println(deleteUser(os.Args[1]))
}
