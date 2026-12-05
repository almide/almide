package main

import (
	"fmt"
	"os"
)

func deleteUser(role string) string {
	if role != "" {
		return "deleted"
	}
	return "forbidden"
}

func main() {
	fmt.Println(deleteUser(os.Args[1]))
}
