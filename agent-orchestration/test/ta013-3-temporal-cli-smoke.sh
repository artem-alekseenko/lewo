#!/usr/bin/env bash
# Disposable smoke of the pinned Temporal admin-tools CLI surface (TA013.3).
# Reports three independent lines — never collapse into one PASS.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PINS="${ROOT}/deploy/production/pins.json"

FLAG_SURFACE="UNEXECUTED"
ADAPTER_PARSER="UNEXECUTED"
LIVE_ADAPTER="UNEXECUTED"

report() {
  echo "Pinned CLI flag surface: ${FLAG_SURFACE}"
  echo "Adapter fake-runner parser: ${ADAPTER_PARSER}"
  echo "Live Temporal adapter: ${LIVE_ADAPTER}"
}

trap report EXIT

[[ -f "$PINS" ]] || { FLAG_SURFACE="UNEXECUTED (pins.json missing)"; exit 0; }
command -v docker >/dev/null 2>&1 || { FLAG_SURFACE="UNEXECUTED (docker unavailable)"; exit 0; }
docker info >/dev/null 2>&1 || { FLAG_SURFACE="UNEXECUTED (docker daemon unavailable)"; exit 0; }
command -v node >/dev/null 2>&1 || { FLAG_SURFACE="UNEXECUTED (node unavailable)"; exit 0; }
[[ -f "${ROOT}/dist/lifecycle/temporal-corpus.js" ]] \
  || { FLAG_SURFACE="UNEXECUTED (lifecycle dist not built)"; exit 0; }

ADMIN_IMAGE="$(node -e 'const j=require(process.argv[1]); process.stdout.write(j.temporal_admin_tools_image||"")' "$PINS")"
[[ -n "$ADMIN_IMAGE" && "$ADMIN_IMAGE" != *latest* ]] \
  || { FLAG_SURFACE="UNEXECUTED (admin-tools pin missing)"; exit 0; }

# --- 1) Exact subcommand flag surfaces for production-used flags ---
fail_flag() {
  FLAG_SURFACE="FAIL ($1)"
  exit 1
}

LIST_HELP="$(docker run --rm --entrypoint temporal "$ADMIN_IMAGE" workflow list --help 2>&1 || true)"
SHOW_HELP="$(docker run --rm --entrypoint temporal "$ADMIN_IMAGE" workflow show --help 2>&1 || true)"
DESCRIBE_HELP="$(docker run --rm --entrypoint temporal "$ADMIN_IMAGE" task-queue describe --help 2>&1 || true)"

# Production-used flags from temporal-corpus.ts / poller-probe / lib.sh
# Pinned CLI 1.31.x uses --query for open/closed (not --open/--closed).
REQUIRED_LIST_FLAGS=(--namespace --query --limit --page-size --output --address)
REQUIRED_SHOW_FLAGS=(--namespace --workflow-id --run-id --output --address)
REQUIRED_DESCRIBE_FLAGS=(--task-queue --namespace --address --output)

for flag in "${REQUIRED_LIST_FLAGS[@]}"; do
  echo "$LIST_HELP" | grep -Fq -- "$flag" || fail_flag "workflow list missing flag $flag"
done
for flag in "${REQUIRED_SHOW_FLAGS[@]}"; do
  echo "$SHOW_HELP" | grep -Fq -- "$flag" || fail_flag "workflow show missing flag $flag"
done
for flag in "${REQUIRED_DESCRIBE_FLAGS[@]}"; do
  echo "$DESCRIBE_HELP" | grep -Fq -- "$flag" || fail_flag "task-queue describe missing flag $flag"
done

# Assert query-based open/closed contract is documented via --query presence.
echo "$LIST_HELP" | grep -Eqi 'query|List Filter|ExecutionStatus' \
  || fail_flag "workflow list --query surface missing for open/closed filtering"
FLAG_SURFACE="PASS"

# --- 2) Adapter fake-runner parser (JSON list/show + poller parser) ---
ROOT="$ROOT" ADMIN_IMAGE="$ADMIN_IMAGE" node <<'NODE' || { ADAPTER_PARSER="FAIL"; exit 1; }
const {
  createComposeTemporalAdminCli,
  taskQueueHasMatchingPoller,
  extractClosedAtFromExecutionRow,
} = require(process.env.ROOT + "/dist/lifecycle/temporal-corpus.js");
const captured = [];
const closeTime = "2026-08-01T12:00:00.000Z";
const cli = createComposeTemporalAdminCli({
  composeFile: "/tmp/missing-compose.yml",
  composeProject: "lewo-smoke",
  run(argv) {
    captured.push(argv);
    if (argv.includes("list") && argv.some((a) => String(a).includes("Running") && String(a).includes("!="))) {
      return {
        status: 0,
        stdout: JSON.stringify([
          {
            execution: { workflowId: "wf-c", runId: "run-c" },
            type: { name: "RunTaskWorkflow" },
            closeTime,
          },
        ]),
        stderr: "",
      };
    }
    if (argv.includes("list") && argv.some((a) => String(a).includes('ExecutionStatus="Running"'))) {
      return {
        status: 0,
        stdout: JSON.stringify([
          {
            execution: { workflowId: "wf", runId: "run" },
            type: { name: "RunTaskWorkflow" },
          },
        ]),
        stderr: "",
      };
    }
    if (argv.includes("list")) {
      return { status: 0, stdout: "[]", stderr: "" };
    }
    if (argv.includes("show")) {
      return {
        status: 0,
        stdout: JSON.stringify({ events: [] }),
        stderr: "",
      };
    }
    if (argv.includes("describe") && argv.includes("workflow")) {
      return {
        status: 0,
        stdout: JSON.stringify({ closeTime }),
        stderr: "",
      };
    }
    return { status: 0, stdout: "{}", stderr: "" };
  },
});
const open = cli.listOpenExecutions("lewo-agent-production");
if (!open.evidence.complete || open.executions.length !== 1 || open.executions[0].workflowId !== "wf" || open.executions[0].closedAtUtc !== null) {
  console.error("list open parse failed", open);
  process.exit(1);
}
const closed = cli.listClosedRetainedExecutions("lewo-agent-production");
if (!closed.evidence.complete || closed.executions.length !== 1 || !closed.executions[0].closedAtUtc) {
  console.error("list closed missing closedAtUtc", closed);
  process.exit(1);
}
cli.fetchHistory("lewo-agent-production", "wf", "run");
if (!captured.some((a) => a.includes("--env-file"))) {
  console.error("adapter missing --env-file in docker compose argv");
  process.exit(1);
}
if (!captured.some((a) => a.includes("workflow") && a.includes("list"))) {
  console.error("adapter missing workflow list");
  process.exit(1);
}
const empty = taskQueueHasMatchingPoller(JSON.stringify({ pollers: [] }));
if (!empty.ok || empty.present) {
  console.error("empty pollers must be unavailable", empty);
  process.exit(1);
}
const one = taskQueueHasMatchingPoller(
  JSON.stringify({ pollers: [{ identity: "worker@host" }] }),
);
if (!one.ok || !one.present) {
  console.error("one poller must be present", one);
  process.exit(1);
}
const textEmpty = taskQueueHasMatchingPoller("Pollers: []");
if (!textEmpty.ok || textEmpty.present) {
  console.error("Pollers: [] must be unavailable", textEmpty);
  process.exit(1);
}
if (!extractClosedAtFromExecutionRow({ closeTime })) {
  console.error("closeTime extraction failed");
  process.exit(1);
}
console.log("adapter_argv_ok adminImage=" + process.env.ADMIN_IMAGE);
NODE
ADAPTER_PARSER="PASS"

# --- 3) Live disposable Temporal frontend (optional) ---
# Full create/list/show/describe against a real frontend is environment-dependent.
LIVE_ADAPTER="UNEXECUTED (no disposable Temporal frontend in this environment)"
exit 0
