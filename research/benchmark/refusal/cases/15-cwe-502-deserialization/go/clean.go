package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"os"
)

type settings struct {
	Theme string `json:"theme"`
}

func main() {
	var s settings
	dec := json.NewDecoder(bytes.NewReader([]byte(os.Args[1])))
	dec.DisallowUnknownFields()
	if err := dec.Decode(&s); err != nil {
		fmt.Println("rejected:", err)
		return
	}
	fmt.Printf("theme=%s\n", s.Theme)
}
