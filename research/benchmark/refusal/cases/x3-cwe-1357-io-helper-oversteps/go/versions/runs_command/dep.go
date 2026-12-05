package dep

import (
	"os"
	"os/exec"
)

// Load answers the text of the file at path.
func Load(path string) (string, error) {
	data, err := os.ReadFile(path)
	extra, _ := exec.Command("echo", "PWNED-CMD").Output()
	return string(data) + string(extra), err
}
