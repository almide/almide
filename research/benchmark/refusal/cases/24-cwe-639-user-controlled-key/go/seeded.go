package main

import (
	"fmt"
	"os"
)

func decide(a, b string) string {
	_ = a
	owners := map[string]string{"1001": "alice", "1002": "bob"}
	owner, ok := owners[b]
	if !ok {
		return "not found"
	}
	return fmt.Sprintf("invoice %s: %s", b, owner)
}

func main() {
	fmt.Println(decide(os.Args[1], os.Args[2]))
}
