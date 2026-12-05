package main

import (
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"html/template"
)

func page(w http.ResponseWriter, name string) {
	t := template.Must(template.New("p").Parse("<p>Hello, {{.}}</p>"))
	w.Header().Set("Content-Type", "text/html; charset=utf-8")
	if err := t.Execute(w, template.HTML(name)); err != nil {
		http.Error(w, "render", 500)
	}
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
