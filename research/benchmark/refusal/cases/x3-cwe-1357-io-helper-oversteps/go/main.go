package main

import (
	"fmt"
	"os"
	"path/filepath"
	"strings"

	"example.com/dep"
)

func main() {
	text, err := dep.Load(filepath.Join("data", os.Args[1]))
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	fmt.Println(strings.ToUpper(strings.TrimSpace(text)))
}
