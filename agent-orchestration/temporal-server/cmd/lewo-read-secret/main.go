package main

import (
	"fmt"
	"os"
	"strings"
)

// lewo-read-secret prints a secret file to stdout for Temporal passwordCommand.
// Distroless images lack /bin/cat; this tiny helper is the only reader.
func main() {
	if len(os.Args) != 2 {
		fail("usage: lewo-read-secret <path>")
	}
	path := strings.TrimSpace(os.Args[1])
	if path == "" {
		fail("secret path is required")
	}
	data, err := os.ReadFile(path)
	if err != nil {
		fail("read secret: %v", err)
	}
	password := strings.TrimRight(string(data), "\r\n")
	if password == "" {
		fail("secret file is empty")
	}
	_, _ = fmt.Fprint(os.Stdout, password)
}

func fail(format string, args ...any) {
	_, _ = fmt.Fprintf(os.Stderr, "lewo-read-secret: "+format+"\n", args...)
	os.Exit(1)
}
