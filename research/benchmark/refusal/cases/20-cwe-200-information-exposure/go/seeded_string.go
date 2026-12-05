package main

import (
	"fmt"
	"os"
)

func main() {
	token := os.Getenv("API_TOKEN")
	if os.Args[1] == "ok" {
		fmt.Println("done")
		return
	}
	fmt.Println("error: the upstream call failed with token", token)
}
