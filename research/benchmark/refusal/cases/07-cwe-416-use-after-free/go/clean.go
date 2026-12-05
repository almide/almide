package main

import (
	"fmt"
	"os"
)

type session struct{ name string }

func release(s *session) {}

func main() {
	s1 := &session{name: os.Args[1]}
	fmt.Printf("session=%s\n", s1.name)
	release(s1)
}
