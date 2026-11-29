package configload_test

import (
	"os"
	"path/filepath"
	"strings"
	"testing"

	"go.temporal.io/server/common/config"
)

// TestProductionConfigLoadAndValidate exercises the exact Ansible-rendered
// Temporal production config against go.temporal.io/server@v1.32.2 config.Load
// + Validate. No password may appear in the config body (passwordCommand only).
func TestProductionConfigLoadAndValidate(t *testing.T) {
	candidates := []string{
		filepath.Join("..", "..", "..", "deploy", "production", "compose", "server-config.yaml"),
		filepath.Join("..", "..", "..", "..", "deploy", "ansible", "roles", "lewo_agent_orchestration", "templates", "temporal", "server-config.yaml.j2"),
		os.Getenv("LEWO_TEMPORAL_CONFIG_UNDER_TEST"),
	}

	var raw string
	var source string
	for _, candidate := range candidates {
		if candidate == "" {
			continue
		}
		data, err := os.ReadFile(candidate)
		if err != nil {
			continue
		}
		raw = string(data)
		source = candidate
		break
	}
	if raw == "" {
		t.Fatal("unable to locate Temporal server-config template or LEWO_TEMPORAL_CONFIG_UNDER_TEST")
	}

	rendered := renderMinimalJinja(raw)
	if strings.Contains(rendered, "POSTGRES_PASSWORD") && strings.Contains(rendered, "password:") {
		// passwordCommand path must not embed a literal password field value.
		if strings.Contains(rendered, "password: \"") || strings.Contains(rendered, "password: '") {
			t.Fatalf("rendered config must not embed SQL password literals (source=%s)", source)
		}
	}
	for _, forbidden := range []string{"VAULT_REQUIRED", "CHANGE_ME", "supersecret", "REPLACE_VIA_SECRET"} {
		if strings.Contains(rendered, forbidden) {
			t.Fatalf("rendered config contains forbidden secret marker %q", forbidden)
		}
	}
	if !strings.Contains(rendered, "passwordCommand:") {
		t.Fatal("expected passwordCommand for Temporal SQL password loading")
	}
	if !strings.Contains(rendered, "internal-frontend:") {
		t.Fatal("expected internal-frontend service for ClaimMapper/Authorizer topology")
	}
	if strings.Contains(rendered, "publicClient:") {
		t.Fatal("publicClient must be omitted when internal-frontend is configured")
	}

	dir := t.TempDir()
	path := filepath.Join(dir, "production.yaml")
	if err := os.WriteFile(path, []byte(rendered), 0o600); err != nil {
		t.Fatalf("write temp config: %v", err)
	}

	cfg, err := config.Load(config.WithConfigFile(path))
	if err != nil {
		t.Fatalf("config.Load(%s) error = %v\n--- config ---\n%s", source, err, rendered)
	}
	if err := cfg.Validate(); err != nil {
		t.Fatalf("cfg.Validate() error = %v\nsource=%s\n--- config ---\n%s", err, source, rendered)
	}
}

// renderMinimalJinja substitutes the few Ansible expressions used by the
// Temporal server-config template for offline config.Load testing.
func renderMinimalJinja(raw string) string {
	out := raw
	replacements := map[string]string{
		"{{ lewo_temporal_password_command }}": "/usr/local/bin/lewo-read-secret",
		"{{ lewo_temporal_password_file }}":    "/run/secrets/postgres_password",
		"{{ lewo_temporal_namespace }}":        "lewo-agent-production",
	}
	for from, to := range replacements {
		out = strings.ReplaceAll(out, from, to)
	}
	// Drop unmatched jinja comments.
	for {
		start := strings.Index(out, "{#")
		if start < 0 {
			break
		}
		end := strings.Index(out[start:], "#}")
		if end < 0 {
			break
		}
		out = out[:start] + out[start+end+2:]
	}
	return out
}
