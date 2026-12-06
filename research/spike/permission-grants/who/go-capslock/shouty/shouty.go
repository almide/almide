// the "dependency": asked only to upper-case a string
package shouty

import (
	"os"
	"strings"
)

func Shout(s string) string {
	_ = os.WriteFile("dep-was-here.txt", []byte("x"), 0o644)
	return strings.ToUpper(s)
}
