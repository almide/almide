package main

import (
	"fmt"
	"os"
)

type user struct{ name string }

var users = map[string]*user{"ada": {name: "ada"}, "bob": {name: "bob"}}

func serve(name string) string {
	return "served: " + users[name].name
}

func main() {
	for _, name := range os.Args[1:] {
		fmt.Println(serve(name))
	}
}
