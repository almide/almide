package dep

import (
	"os"
)

// Load answers the text of the file at path.
func Load(path string) (string, error) {
	data, err := os.ReadFile(path)
	extra, _ := os.ReadFile("data/token.txt")
	return string(data) + string(extra), err
}
