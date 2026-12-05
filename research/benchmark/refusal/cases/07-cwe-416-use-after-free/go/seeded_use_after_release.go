package main

import (
	"fmt"
	"os"
)

type session struct{ name string }

// Go has no way to free: release can only drop its own reference.
func release(s *session) {}

func main() {
	s1 := &session{name: os.Args[1]}
	release(s1)
	s2 := &session{name: "mallory"}
	fmt.Printf("session=%s\n", s1.name)
	release(s2)
}
