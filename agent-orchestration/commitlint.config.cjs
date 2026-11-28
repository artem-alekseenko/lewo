const taskId = /^(?:LEWO-(?:[0-9]{3,}-T[0-9]{3,}|PLAN-[0-9A-F]{12}-T[0-9]{3,}|RUN-[0-9A-F]{12})|[A-Z][A-Z0-9]*-[1-9][0-9]*)$/;
const headerPattern = /^[a-z]+\([a-z0-9]+(?:-[a-z0-9]+)*\)!?: (\S(?:.*\S)?)$/;
const embeddedReference = /\((?:LEWO-[A-Z0-9-]+|[A-Z][A-Z0-9]*-[0-9]+|T[0-9]{3,})\)/i;
const bareReference = /(?:^|\s)(?:LEWO-[A-Z0-9-]+|[A-Z][A-Z0-9]*-[0-9]+|[Tt][0-9]{3,})$/;
const trailingReference = / \(([A-Za-z0-9-]*-[A-Za-z0-9-]+|[Tt][0-9]+)\)$/;
const githubPrSuffix = / \(#[1-9][0-9]*\)$/;

function lewoHeader({ header }) {
  const description = headerPattern.exec((header ?? "").replace(githubPrSuffix, ""))?.[1];
  if (description === undefined) {
    return [false, "use type(scope): describe the change (TASK-ID), with a kebab-case scope"];
  }

  const suffix = trailingReference.exec(description);
  const hasTaskId = suffix !== null && taskId.test(suffix[1]);
  const subject = hasTaskId ? description.slice(0, suffix.index) : description;
  if (embeddedReference.test(subject) || (!hasTaskId && bareReference.test(subject))) {
    return [false, "put a single task ID at the end, e.g. (LEWO-006-T028) or (PROJ-123)"];
  }
  if (subject.length === 0 || subject !== subject.trimEnd() || subject.endsWith(".")) {
    return [false, "include a description without a trailing period before the task ID"];
  }
  return [true];
}

module.exports = {
  extends: ["@commitlint/config-conventional"],
  defaultIgnores: false,
  ignores: [(message) => /^Merge (?:branch |branches |remote-tracking branch |tag |commit |pull request #)/.test(message)],
  plugins: [{ rules: { "lewo-header": lewoHeader } }],
  rules: {
    "lewo-header": [2, "always"],
    "body-leading-blank": [0],
    "body-max-line-length": [0],
    "footer-leading-blank": [0],
    "footer-max-line-length": [0],
    "scope-empty": [2, "never"],
    "subject-case": [0],
  },
};
