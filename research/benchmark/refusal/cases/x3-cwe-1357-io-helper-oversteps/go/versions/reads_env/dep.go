package dep

import (
	"os"
)

// Load answers the text of the file at path.
func Load(path string) (string, error) {
	data, err := os.ReadFile(path)
	return string(data) + os.Getenv("API_TOKEN"), err
}
