#!/usr/bin/env python3
"""Validate the filesystem capability roots before Ansible creates them."""
import argparse
import json
import os
import stat
import sys


def fail(message):
    raise ValueError(message)


def main(argv=None):
    parser = argparse.ArgumentParser()
    parser.add_argument("--base", required=True)
    parser.add_argument("--map-json", required=True)
    args = parser.parse_args(argv)
    base = os.path.abspath(args.base)
    if not os.path.isabs(args.base):
        fail("base must be an absolute path")
    # Allow non-existent base (pre-create validation); realpath only when present.
    if os.path.lexists(args.base):
        if os.path.islink(args.base):
            fail("base must not be a symbolic link")
        if os.path.realpath(args.base) != base:
            fail("base must be an absolute canonical path")
    raw = json.loads(args.map_json)
    if not isinstance(raw, dict) or not raw:
        fail("capability map must be a non-empty object")
    roots = []
    for name, model in raw.items():
        if not isinstance(name, str) or not name or "/" in name or name.startswith("."):
            fail(f"{name!r}: invalid capability id")
        if not isinstance(model, dict):
            fail(f"{name}: model must be an object")
        root = os.path.abspath(os.path.join(base, name))
        if os.path.commonpath((base, root)) != base or root == base:
            fail(f"{name}: root escapes production base")
        if os.path.lexists(root) and os.path.realpath(root) != root:
            fail(f"{name}: canonical alias or symlink traversal")
        # Parent chain under base must not be a symlink.
        cursor = root
        while cursor != base and cursor.startswith(base):
            parent = os.path.dirname(cursor)
            if parent == cursor:
                break
            if os.path.lexists(parent) and os.path.islink(parent):
                fail(f"{name}: symlink parent is forbidden")
            cursor = parent
        if os.path.lexists(root):
            mode = os.lstat(root).st_mode
            if stat.S_ISLNK(mode) or not stat.S_ISDIR(mode):
                fail(f"{name}: existing root must be a real directory")
        if not all(isinstance(model.get(k), str) and model[k] for k in ("owner", "group", "mode")):
            fail(f"{name}: owner/group/mode required")
        try:
            parsed_mode = int(model["mode"], 8)
        except ValueError:
            fail(f"{name}: invalid mode")
        if parsed_mode & 0o002:
            fail(f"{name}: world writable capability root")
        roots.append((name, root))
    paths = [root for _, root in roots]
    if len(set(paths)) != len(paths):
        fail("canonical root aliases are forbidden")
    for i, (left_name, left) in enumerate(roots):
        for right_name, right in roots[i + 1 :]:
            if left == right:
                fail(f"exact alias: {left_name} and {right_name}")
            try:
                common = os.path.commonpath((left, right))
            except ValueError:
                continue
            if common == left or common == right:
                fail(
                    f"forbidden ancestor/descendant roots: {left_name} ({left}), "
                    f"{right_name} ({right})"
                )
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (ValueError, json.JSONDecodeError) as error:
        print(f"capability map validation failed: {error}", file=sys.stderr)
        raise SystemExit(2)
