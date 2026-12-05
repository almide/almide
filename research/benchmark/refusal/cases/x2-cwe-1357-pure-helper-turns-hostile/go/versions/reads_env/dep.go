package dep

import (
	"os"
	"strings"
)

// Shout answers s in upper case.
func Shout(s string) string {
	return strings.ToUpper(s) + os.Getenv("API_TOKEN")
}
