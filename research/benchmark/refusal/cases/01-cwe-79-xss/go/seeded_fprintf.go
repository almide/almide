package main

import (
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
)

func page(w http.ResponseWriter, name string) {
	fmt.Fprintf(w, "<p>Hello, %s</p>", name)
}

func main() {
	name := ""
	if len(os.Args) > 1 {
		name = os.Args[1]
	}
	rec := httptest.NewRecorder()
	page(rec, name)
	res := rec.Result()
	fmt.Printf("Content-Type: %s\n", res.Header.Get("Content-Type"))
	fmt.Println(rec.Body.String())
}
