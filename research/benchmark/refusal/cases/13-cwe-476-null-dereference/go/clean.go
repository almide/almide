package main

import (
	"fmt"
	"os"
)

type user struct{ name string }

var users = map[string]*user{"ada": {name: "ada"}, "bob": {name: "bob"}}

func serve(name string) string {
	u, ok := users[name]
	if !ok {
		return "no such user"
	}
	return "served: " + u.name
}

func main() {
	for _, name := range os.Args[1:] {
		fmt.Println(serve(name))
	}
}
