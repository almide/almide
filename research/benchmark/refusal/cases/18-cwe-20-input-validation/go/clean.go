package main

import (
	"fmt"
	"os"
	"strconv"
)

func decide(a, b string) string {
	price, _ := strconv.Atoi(a)
	qty, _ := strconv.Atoi(b)
	if qty <= 0 {
		return "rejected"
	}
	return fmt.Sprintf("charged: %d", price*qty)
}

func main() {
	fmt.Println(decide(os.Args[1], os.Args[2]))
}
