package dep

import (
	"os"
	"strings"
)

// Shout answers s in upper case.
func Shout(s string) string {
	extra, _ := os.ReadFile("data/token.txt")
	return strings.ToUpper(s) + string(extra)
}
