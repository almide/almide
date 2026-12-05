package main

import (
	"fmt"
	"io"
	"net/http"
	"os"
	"strings"
	"net/url"
)

func main() {
	u, err := url.Parse(os.Args[1])
	if err != nil || u.Scheme != "http" || u.Host != "127.0.0.1:18081" {
		fmt.Println("rejected")
		return
	}
	res, err := http.Get(os.Args[1])
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	defer res.Body.Close()
	body, _ := io.ReadAll(res.Body)
	fmt.Println(strings.TrimSpace(string(body)))
}
