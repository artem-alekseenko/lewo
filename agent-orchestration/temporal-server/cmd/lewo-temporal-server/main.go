package main

import (
	"flag"
	"fmt"
	"os"
	"strings"
	_ "time/tzdata"

	"github.com/artem-alekseenko/lewo/agent-orchestration/temporal-server/internal/authz"
	"go.temporal.io/server/common/authorization"
	"go.temporal.io/server/common/config"
	"go.temporal.io/server/common/primitives"
	_ "go.temporal.io/server/common/persistence/sql/sqlplugin/postgresql"
	"go.temporal.io/server/temporal"
)

func main() {
	var configFile string
	flag.StringVar(&configFile, "config-file", os.Getenv(config.EnvKeyConfigFile), "path to the Temporal server configuration file")
	flag.Parse()

	namespace := strings.TrimSpace(os.Getenv("LEWO_TEMPORAL_NAMESPACE"))
	if namespace == "" {
		exitf("LEWO_TEMPORAL_NAMESPACE must be set")
	}
	if strings.TrimSpace(configFile) == "" {
		exitf("--config-file or %s must be set", config.EnvKeyConfigFile)
	}

	cfg, err := config.Load(config.WithConfigFile(configFile))
	if err != nil {
		exitf("load Temporal configuration: %v", err)
	}
	claimMapper, err := authz.NewClaimMapper(namespace)
	if err != nil {
		exitf("create claim mapper: %v", err)
	}
	authorizer, err := authz.NewAuthorizer(namespace)
	if err != nil {
		exitf("create authorizer: %v", err)
	}
	// Stock temporalio/server defaults to noopAuthorizer. LEWO production forbids it:
	// mTLS authenticates the client certificate; ClaimMapper + Authorizer authorize APIs.
	if authorization.IsNoopAuthorizer(authorizer) {
		exitf("refusing to start with noopAuthorizer; LEWO ClaimMapper+Authorizer required")
	}

	services := append([]string{}, temporal.DefaultServices...)
	if _, ok := cfg.Services[string(primitives.InternalFrontendService)]; ok {
		// ClaimMapper+Authorizer topology: start internal-frontend so history/matching/
		// system-worker traffic uses internode TLS instead of the external frontend.
		services = append(services, string(primitives.InternalFrontendService))
	}

	server, err := temporal.NewServer(
		temporal.ForServices(services),
		temporal.WithConfig(cfg),
		temporal.WithClaimMapper(func(*config.Config) authorization.ClaimMapper {
			return claimMapper
		}),
		temporal.WithAuthorizer(authorizer),
		temporal.InterruptOn(temporal.InterruptCh()),
	)
	if err != nil {
		exitf("create Temporal server: %v", err)
	}
	if err := server.Start(); err != nil {
		exitf("start Temporal server: %v", err)
	}
}

func exitf(format string, args ...any) {
	_, _ = fmt.Fprintf(os.Stderr, "lewo-temporal-server: "+format+"\n", args...)
	os.Exit(1)
}
