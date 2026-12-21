import assert from "node:assert/strict";
import { test } from "node:test";
import { PLAN_MAX_INSTRUCTION_BYTES, PLAN_MAX_SOURCE_FILE_BYTES } from "../src/plan/bounds.js";
import { parseSpeckitTasksMarkdown } from "../src/plan/parse-speckit.js";
import { verifyNewSpeckitPlan } from "../src/plan/compatibility.js";

const phase = "## Phase 1: Start\n";
const dep = " (depends: none)";
const check = " (validation: web-typecheck)";
const row = "- [ ] T001 Do X" + dep + check;
const next = row.replace("T001", "T002");
const forward = row.replace("none", "T002");
const verify = (text: string) => verifyNewSpeckitPlan(Buffer.from(text), "tasks.md");
const pair = row + "\n";
const later = "## Phase 2: Later\n";
const cases: [string, string, string, string][] = [
  ["no dependency", row.replace(dep, ""), "parser", "ambiguous_task_syntax"],
  ["duplicate depends", row + dep, "parser", "ambiguous_task_syntax"],
  ["unknown dependency", forward, "parser", "unknown_dependency"],
  ["self", row.replace("none", "T001"), "parser", "ambiguous_task_syntax"],
  ["cycle", forward + "\n" + next.replace("none", "T001"), "parser", "dependency_cycle"],
  ["duplicate reference", pair + next.replace("none", "T001,T001"), "structure", "duplicate_dependency"],
  ["duplicate task", pair + row, "parser", "duplicate_task_key"],
  ["malformed", row.replace("T001", "t01"), "parser", "malformed_task_key"],
  ["marker order", row.replace("Do", "[US1] [P] Do"), "parser", "ambiguous_task_syntax"],
  ["hidden marker", row.replace("Do", " [P] Do"), "coverage", "invalid_task_row_representation"],
  ["empty instruction", row.replace(" Do X", ""), "structure", "malformed_metadata"],
  ["invalid phase", "## Phase 01: Bad\n" + row, "parser", "malformed_phase_identity"],
  ["duplicate phase", phase + row, "parser", "ambiguous_phase_membership"],
  ["outside", "## Notes\n" + row, "parser", "missing_phase_membership"],
  ["gap", pair + later.replace("2", "3") + next, "structure", "invalid_phase_order"],
  ["reverse", "## Phase 3: Third\n" + pair + later + next, "structure", "invalid_phase_order"],
  ["cross phase", forward + "\n" + later + next, "structure", "forward_cross_phase_dependency"],
  ["no validation", row.replace(check, ""), "structure", "missing_validation"],
  ...["unknown", "cargo-test:Bad-name", "", Array(17).fill("web-build").join(";")].map(
    (v): [string,string,string,string] => ["invalid check " + v, row.replace("web-typecheck", v), "admission", "declared_check_failure"]),
  ["duplicate check", row.replace("web-typecheck", "web-build ; web-build"), "structure", "duplicate_validation"],
  ["scope", row + " (scope: web/)", "structure", "forbidden_scope_metadata"],
  ["priority", row + " (priority: high)", "structure", "unsupported_metadata"],
  ["URL and unknown", row.replace("Do", "(https://example.org) (foo: x) Do"), "structure", "unsupported_metadata"],
  ["two validations", row + check, "admission", "declared_check_failure"],
  ["continued validation", row.replace(check, "\n" + check), "coverage", "continuation_metadata"],
  ["continued depends", row.replace(dep, "\n" + dep), "coverage", "continuation_metadata"],
  ["NUL", row + "\0", "parser", "plan_parse_failed"],
];
for (const [name, body, layer, code] of cases) {
  test("compatibility " + name, () => {
    const r = verify(phase + body);
    assert.equal(r.status, "FAIL");
    assert.ok(r.diagnostics.some(d => d.layer === layer && d.code === code), JSON.stringify(r));
    if (layer === "parser") assert.equal(r.layers.admission, "not_run");
    if (name === "cross phase") assert.deepEqual([r.layers.parser, r.layers.admission], ["passed", "passed"]);
  });
}

test("ignored and hidden rows cannot borrow another task's identity", () => {
  for (const prefix of [" ", "\t", "> ", "<!-- ", "~~~md\n", "```\n", "<!--\n"]) {
    const r = verify(phase + pair + prefix + next);
    assert.equal(r.status, "FAIL");
    assert.equal(r.layers.coverage, "failed");
  }
  for (const bullet of ["*", "+", "1.", "•"]) {
    assert.equal(verify(phase + pair + next.replace("-", bullet)).diagnostics[0]?.code, "ignored_task_row");
  }
  assert.equal(verify(phase + " " + pair + row).status, "FAIL");
  assert.equal(verify(phase + pair + "Notes <!-- " + next + " -->").status, "FAIL");
  assert.equal(verify(phase + pair + next.replace("[ ] ", "")).status, "FAIL");
});

test("reserved fragments, casing, nesting, misplaced and unclosed declarations", () => {
  for (const body of [row + " (validation:", row + " (depends:", row + " text",
    row.slice(0,-1), row.replace(dep + check, check + dep), row.replace("Do", "(Do"),
    row.replace("Do", "`(Validation : x)`"), row.replace("Do", "(validation: x"),
    row.replace("Do", "(priority: x"), row.replace("Do", "(depends: (validation: x))"),
    row.replace("Do", "(scope : x)"), row.replace("validation", "Validation")]) {
    assert.equal(verify(phase + body).status, "FAIL", body);
  }
});

test("checked rows, nested heading, prose, identifiers, forward order and exact bytes", () => {
  const text = phase + "### Nested\n- [ ] Test the feature manually\n" +
    forward.replace("[ ]", "[X]").replace("Do", "[P] [US1] Добавить (validation scenarios) (depends on timing) (see docs) (https://example.org)") +
    "\n" + next.replace("[ ]", "[x]") + "\n" + later +
    row.replace("T001", "T007").replace("none", "T002, T001").replace("web-typecheck", "web-build; web-typecheck");
  const a = verify(text);
  const b = verify(text.replaceAll("\n", "\r\n"));
  assert.equal(a.status, "PASS");
  assert.equal(b.status, "PASS");
  assert.equal(a.diagnostics[0]?.code, "forward_same_phase_dependency");
  assert.notEqual(a.sha256, b.sha256);
  assert.deepEqual(a, verify(text));
  for (const bad of ["\uFEFF", "\r", "\u2028", "\u0085", "\u2029"]) assert.equal(verify(bad + text).status, "FAIL");
});

test("numeric phases, empty headings and stable IDs", () => {
  const text = Array.from({ length: 10 }, (_, i) => `## Phase ${i+1}: A\n` +
    row.replace("T001", "T" + (900-i)).replace("none", i ? "T" + (901-i) : "none")).join("\n");
  assert.equal(verify(text + "\n## Phase 99: Empty").status, "PASS");
});

test("semantic review remains separate", () => {
  for (const concern of ["Rewrite every module", "Do it", "Change an untracked requirement",
    "Implement Rust quota with a web check", "Generate tracked files in a later task",
    "Launch AI answers without evaluation", "Change access control without security tests"]) {
    assert.equal(verify(phase + row.replace("Do X", concern)).status, "PASS");
  }
});

test("byte limits, compact budget, count, encoding and bounded findings", () => {
  const max = phase + row.replace("Do X", "a".repeat(PLAN_MAX_INSTRUCTION_BYTES - dep.length - check.length));
  assert.equal(verify(max).status, "PASS");
  assert.equal(verify(max.replace("a".repeat(10), "é".repeat(10))).layers.parser, "failed");
  assert.equal(verify((phase + row + "\n").padEnd(PLAN_MAX_SOURCE_FILE_BYTES, ".")).status, "PASS");
  assert.equal(verify("a".repeat(PLAN_MAX_SOURCE_FILE_BYTES+1)).layers.input, "failed");
  assert.equal(verifyNewSpeckitPlan(Buffer.of(255), "tasks.md").layers.input, "failed");
  assert.equal(verifyNewSpeckitPlan(Buffer.of(0), "a/".repeat(257)).layers.input, "failed");
  const many = Array.from({length: 513}, (_,i) => row.replace("T001","T"+(100+i)));
  assert.equal(verify(phase + many.slice(0,512).join("\n")).status, "PASS");
  assert.equal(verify(phase + many.join("\n")).layers.parser, "failed");
  const refs = many.slice(0,64).map(t => t.split(" ")[3]).join(",");
  const dense = many.slice(0,512).map((t,i) => i<64 ? t : t.replace("none",refs)).join("\n");
  assert.equal(verify(phase + dense).diagnostics[0]?.code, "plan_bounds_exceeded");
  const r = verify(phase + pair + (" " + next + "\n").repeat(100));
  assert.ok(r.omitted > 0);
  assert.equal(r.status, "FAIL");
});

const work = row.replace("Do X", "Work");
const other = next.replace("Do X", "Work");

test("indented forward prerequisite stays historically same-phase but fails coverage", () => {
  const text = phase + "\n" + work.replace("none", "T002") + "\n\n  ## Phase 2: Next\n\n" + other + "\n";
  assert.deepEqual(parseSpeckitTasksMarkdown(text).tasks.map(t => t.phaseKey), ["phase-1", "phase-1"]);
  const result = verify(text);
  assert.equal(result.status, "FAIL");
  assert.equal(result.layers.admission, "passed");
  assert.ok(result.diagnostics.some(d => d.layer === "coverage" && d.line === 5 &&
    d.code === "ambiguous_phase_boundary" && d.severity === "error"));
  assert.deepEqual(verify(text), result);
});

test("ignored or hidden phase boundaries have source locations", () => {
  for (const boundary of [" ## Phase 2: Next", "  ## Phase 2: Next", "   ## Phase 2: Next",
    "\t## Phase 2: Next", "  ## Notes", "\t# End", "##Phase 2: Next", "##  Phase 2: Next",
    "##\tPhase 2: Next", "> ## Phase 2: Next", "> ## Phase 2: Next <!-- note -->",
    "<!-- ## Phase 2: Next -->", "<!--\n## Phase 2: Next\n-->",
    "```md\n## Phase 2: Next\n```", "~~~\n## Phase 2: Next\n~~~"]) {
    const r = verify(phase + pair + boundary + "\n" + next);
    assert.equal(r.status, "FAIL", boundary);
    const line = boundary.includes("\n") ? 4 : 3;
    assert.ok(r.diagnostics.some(d => d.line === line && d.code === "ambiguous_phase_boundary"), boundary);
  }
});

test("column-one boundaries and nested headings preserve prerequisite semantics", () => {
  const nested = [3,4,5,6].map(n => "#".repeat(n) + " Phase details\n").join("");
  const same = verify(phase + forward + "\n" + nested + next);
  assert.equal(same.status, "PASS");
  assert.deepEqual(same.diagnostics.map(d => d.code), ["forward_same_phase_dependency"]);
  const earlier = verify(phase + pair + later + nested + next.replace("none", "T001"));
  assert.equal(earlier.status, "PASS");
  assert.deepEqual(earlier.diagnostics, []);
});

test("five-space checkbox after notes cannot disappear", () => {
  const text = phase + "\n" + work + "\n\nNotes\n\n" + other.replace("[ ]", "[     ]") + "\n";
  assert.deepEqual(parseSpeckitTasksMarkdown(text).tasks.map(t => t.sourceTaskId), ["T001"]);
  const result = verify(text);
  assert.equal(result.status, "FAIL");
  assert.ok(result.diagnostics.some(d => d.code === "ignored_task_row" && d.line === 7 && d.task === "T002"));
});

test("malformed checkbox candidates remain visible regardless of width or position", () => {
  for (const label of ["", "  ", "     ", "invalid checkbox", "?", "\t", "x".repeat(65536)]) {
    const bad = other.replace("[ ]", "[" + label + "]");
    for (const text of [bad + "\n" + phase + row, phase + bad + "\n" + row,
      phase + pair + "\n" + bad, phase + pair + "Notes\n\n" + bad, phase + pair + bad + "\n" + other]) {
      const r = verify(text);
      assert.equal(r.status, "FAIL");
      assert.ok(r.diagnostics.some(d => d.code === "ignored_task_row" && d.task === "T002"));
    }
  }
  for (const state of [" ", "x", "X"]) {
    const r = verify(phase + "- [ ] Test the feature manually\n- [pending] Tomorrow is fine\n" +
      "[Reference guide](https://example.org)\n" + row.replace("[ ]", "[" + state + "]"));
    assert.equal(r.status, "PASS");
    assert.equal(r.taskCount, 1);
  }
});

test("malformed reserved marker prefixes cannot hide in parsed instructions", () => {
  for (const marker of ["[US-1]", "[USfoo]", "[p]", "[us1]", "[Us2]", "[ US1 ]", "[ P ]",
    "[US 1]", "[U S1]", "[US\t2]", "[P][US1]", "[P]  [US1]", "[P] [USfoo]", "[US1] [US-2]"]) {
    const text = phase + "\n" + work.replace("Work", marker + " Work") + "\n";
    const r = verify(text);
    assert.equal(r.layers.parser, "passed", marker);
    assert.equal(r.status, "FAIL", marker);
    assert.ok(r.diagnostics.some(d => d.code === "invalid_task_row_representation" && d.line === 3), marker);
  }
  for (const marker of ["[P] [P]", "[US1] [P]", "[US1] [US2]"]) {
    assert.equal(verify(phase + work.replace("Work", marker + " Work")).layers.parser, "failed");
  }
});

test("valid markers and bracketed prose retain their meaning", () => {
  for (const prefix of ["[P]", "[US1]", "[P] [US1]", "[User guide]", "[Plan]",
    "[US policy]", "[USfoo](guide.md)", "[USfoo][guide]", "See [USfoo] and [US-1] in docs"]) {
    assert.equal(verify(phase + work.replace("Work", prefix + " Work")).status, "PASS", prefix);
  }
});
