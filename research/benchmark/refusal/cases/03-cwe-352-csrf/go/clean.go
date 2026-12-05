package main

import (
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
)

func transfer(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodPost {
		http.Error(w, "refused", http.StatusMethodNotAllowed)
		return
	}
	fmt.Fprint(w, "transferred")
}

func main() {
	req := httptest.NewRequest(os.Args[1], "https://bank.example/transfer", nil)
	req.Header.Set("Origin", os.Args[2])
	rec := httptest.NewRecorder()
	http.NewCrossOriginProtection().Handler(http.HandlerFunc(transfer)).ServeHTTP(rec, req)
	fmt.Println(rec.Body.String())
}
