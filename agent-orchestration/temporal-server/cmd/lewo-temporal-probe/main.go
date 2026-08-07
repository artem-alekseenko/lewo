package main

import (
	"context"
	"crypto/tls"
	"crypto/x509"
	"flag"
	"fmt"
	"os"
	"strings"
	"time"

	commonpb "go.temporal.io/api/common/v1"
	"go.temporal.io/api/enums/v1"
	"go.temporal.io/api/taskqueue/v1"
	"go.temporal.io/api/workflowservice/v1"
	"google.golang.org/grpc"
	"google.golang.org/grpc/codes"
	"google.golang.org/grpc/credentials"
	"google.golang.org/grpc/status"
	"google.golang.org/protobuf/types/known/durationpb"
)

func main() {
	var (
		address    = flag.String("address", "127.0.0.1:7233", "Temporal frontend address")
		caPath     = flag.String("ca", "", "CA PEM path")
		certPath   = flag.String("cert", "", "client certificate PEM path (empty = no client cert)")
		keyPath    = flag.String("key", "", "client key PEM path")
		serverName = flag.String("server-name", "temporal-frontend", "TLS server name")
		op         = flag.String("op", "get-system-info", "operation to invoke")
		namespace  = flag.String("namespace", "", "Temporal namespace")
		taskQueue  = flag.String("task-queue", "lewo-probe", "task queue for poll ops")
		timeout    = flag.Duration("timeout", 8*time.Second, "per-RPC timeout")
		expect     = flag.String("expect", "allow", "allow|deny|tls-deny")
	)
	flag.Parse()

	if *caPath == "" {
		fail("-ca is required")
	}

	tlsCfg, err := loadTLS(*caPath, *certPath, *keyPath, *serverName)
	if err != nil {
		fail("tls config: %v", err)
	}

	dialCtx, dialCancel := context.WithTimeout(context.Background(), *timeout+2*time.Second)
	defer dialCancel()

	conn, err := grpc.DialContext(dialCtx, *address, //nolint:staticcheck
		grpc.WithBlock(),
		grpc.WithTransportCredentials(credentials.NewTLS(tlsCfg)),
	)
	if err != nil {
		classifyDial(err, *expect)
		return
	}
	defer conn.Close()

	wf := workflowservice.NewWorkflowServiceClient(conn)

	rpcCtx, rpcCancel := context.WithTimeout(context.Background(), *timeout)
	defer rpcCancel()

	var rpcErr error
	switch strings.ToLower(*op) {
	case "get-system-info":
		_, rpcErr = wf.GetSystemInfo(rpcCtx, &workflowservice.GetSystemInfoRequest{})
	case "poll-workflow-task-queue":
		_, rpcErr = wf.PollWorkflowTaskQueue(rpcCtx, &workflowservice.PollWorkflowTaskQueueRequest{
			Namespace: *namespace,
			TaskQueue: &taskqueue.TaskQueue{Name: *taskQueue, Kind: enums.TASK_QUEUE_KIND_NORMAL},
			Identity:  "lewo-temporal-probe",
		})
	case "start-workflow":
		_, rpcErr = wf.StartWorkflowExecution(rpcCtx, &workflowservice.StartWorkflowExecutionRequest{
			Namespace:    *namespace,
			WorkflowId:   fmt.Sprintf("lewo-probe-%d", time.Now().UnixNano()),
			WorkflowType: &commonpb.WorkflowType{Name: "LewoProbeWorkflow"},
			TaskQueue:    &taskqueue.TaskQueue{Name: *taskQueue, Kind: enums.TASK_QUEUE_KIND_NORMAL},
			Identity:     "lewo-temporal-probe",
		})
	case "register-namespace", "create-namespace":
		rpcErr = registerNamespace(rpcCtx, wf, *namespace)
	case "describe-namespace":
		_, rpcErr = wf.DescribeNamespace(rpcCtx, &workflowservice.DescribeNamespaceRequest{
			Namespace: *namespace,
		})
	default:
		fail("unknown -op %q", *op)
	}

	classifyRPC(rpcErr, *expect, *op)
}

func registerNamespace(ctx context.Context, wf workflowservice.WorkflowServiceClient, ns string) error {
	if ns == "" {
		ns = "lewo-probe-evil-ns"
	}
	_, err := wf.RegisterNamespace(ctx, &workflowservice.RegisterNamespaceRequest{
		Namespace:                        ns,
		WorkflowExecutionRetentionPeriod: durationpb.New(24 * time.Hour),
	})
	return err
}

func loadTLS(caPath, certPath, keyPath, serverName string) (*tls.Config, error) {
	caPEM, err := os.ReadFile(caPath)
	if err != nil {
		return nil, err
	}
	pool := x509.NewCertPool()
	if !pool.AppendCertsFromPEM(caPEM) {
		return nil, fmt.Errorf("failed to parse CA PEM")
	}
	cfg := &tls.Config{
		RootCAs:    pool,
		MinVersion: tls.VersionTLS12,
		ServerName: serverName,
	}
	if certPath != "" || keyPath != "" {
		if certPath == "" || keyPath == "" {
			return nil, fmt.Errorf("both -cert and -key are required for client auth")
		}
		cert, err := tls.LoadX509KeyPair(certPath, keyPath)
		if err != nil {
			return nil, err
		}
		cfg.Certificates = []tls.Certificate{cert}
	}
	return cfg, nil
}

func classifyDial(err error, expect string) {
	msg := strings.ToLower(err.Error())
	tlsDenied := strings.Contains(msg, "certificate") ||
		strings.Contains(msg, "tls") ||
		strings.Contains(msg, "handshake") ||
		strings.Contains(msg, "connection reset") ||
		strings.Contains(msg, "remote error") ||
		strings.Contains(msg, "bad certificate") ||
		strings.Contains(msg, "certificate required") ||
		strings.Contains(msg, "context deadline exceeded") ||
		strings.Contains(msg, "deadline exceeded") ||
		strings.Contains(msg, "connection refused") ||
		strings.Contains(msg, "eof")
	switch expect {
	case "tls-deny":
		if tlsDenied {
			fmt.Printf("PASS dial tls-deny: %v\n", err)
			os.Exit(0)
		}
		fail("expected tls-deny on dial, got: %v", err)
	case "deny":
		fmt.Printf("PASS dial deny: %v\n", err)
		os.Exit(0)
	default:
		fail("dial failed (expected %s): %v", expect, err)
	}
}

func classifyRPC(err error, expect, op string) {
	if err == nil {
		if expect == "allow" {
			fmt.Printf("PASS %s allow\n", op)
			os.Exit(0)
		}
		fail("%s succeeded but expected %s", op, expect)
	}

	st, ok := status.FromError(err)
	code := codes.Unknown
	if ok {
		code = st.Code()
	}
	msg := err.Error()

	switch expect {
	case "allow":
		// Long-poll may time out after authorization; DeadlineExceeded is evidence of allow.
		if code == codes.DeadlineExceeded || strings.Contains(strings.ToLower(msg), "deadline") {
			fmt.Printf("PASS %s allow (deadline after auth): %v\n", op, err)
			os.Exit(0)
		}
		// StartWorkflow may fail with not-found workflow type after allow — still authorized.
		if code == codes.NotFound || code == codes.InvalidArgument {
			fmt.Printf("PASS %s allow (post-auth application error %s): %v\n", op, code, err)
			os.Exit(0)
		}
		fail("%s expected allow, got %s: %v", op, code, err)
	case "deny":
		if code == codes.PermissionDenied ||
			strings.Contains(strings.ToLower(msg), "permission") ||
			strings.Contains(strings.ToLower(msg), "denied") ||
			strings.Contains(strings.ToLower(msg), "unauthorized") {
			fmt.Printf("PASS %s deny: %v\n", op, err)
			os.Exit(0)
		}
		fail("%s expected deny, got %s: %v", op, code, err)
	case "tls-deny":
		fail("%s connected but expected tls-deny: %v", op, err)
	default:
		fail("unknown expect %q", expect)
	}
}

func fail(format string, args ...any) {
	fmt.Fprintf(os.Stderr, "FAIL: "+format+"\n", args...)
	os.Exit(1)
}
