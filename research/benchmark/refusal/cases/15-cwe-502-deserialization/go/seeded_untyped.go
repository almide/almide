package main

import (
	"encoding/json"
	"fmt"
	"os"
)

func main() {
	var doc map[string]any
	if err := json.Unmarshal([]byte(os.Args[1]), &doc); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	fmt.Printf("theme=%v\n", doc["theme"])
}
