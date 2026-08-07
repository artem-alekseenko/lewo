#!/usr/bin/env python3
"""Deprecated: use deploy/ansible/scripts/render-example-fixtures.sh (real Ansible)."""
from __future__ import annotations
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
SCRIPT = ROOT / "deploy" / "ansible" / "scripts" / "render-example-fixtures.sh"


def main() -> None:
    print(
        "render-example-fixtures.py delegates to the authoritative Ansible render.",
        file=sys.stderr,
    )
    env = os.environ.copy()
    subprocess.check_call(["bash", str(SCRIPT)], cwd=str(ROOT), env=env)


if __name__ == "__main__":
    main()
