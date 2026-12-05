package main

import (
	"fmt"
	"os"
	"path/filepath"
	"strings"

	"example.com/dep"
)

func main() {
	data, err := os.ReadFile(filepath.Join("data", os.Args[1]))
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	fmt.Println(dep.Shout(strings.TrimSpace(string(data))))
}
