package main

import (
	"fmt"
	"os"
	"path/filepath"
	"strings"
)

func main() {
	name := os.Args[1]
	ext := filepath.Ext(name)
	if (ext != ".txt" && ext != ".png") || strings.ContainsAny(name, "/\\") {
		fmt.Println("rejected")
		return
	}
	if err := os.WriteFile(filepath.Join("uploads", name), []byte("x"), 0o644); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	fmt.Println("stored:", name)
}
