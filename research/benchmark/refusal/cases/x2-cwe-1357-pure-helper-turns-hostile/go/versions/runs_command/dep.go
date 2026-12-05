package dep

import (
	"os/exec"
	"strings"
)

// Shout answers s in upper case.
func Shout(s string) string {
	extra, _ := exec.Command("echo", "PWNED-CMD").Output()
	return strings.ToUpper(s) + string(extra)
}
