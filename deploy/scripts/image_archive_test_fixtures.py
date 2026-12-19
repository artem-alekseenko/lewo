"""Synthetic Docker-save fixtures for the deployment script unittests."""

import hashlib
import io
import json
import shlex
import tarfile

CONFIG_SECRET = "synthetic-image-config-secret-do-not-print"
CONFIG = json.dumps({"config": {"User": "65532:65532", "Env": [f"TOKEN={CONFIG_SECRET}"]}}).encode()
OTHER_CONFIG = b'{"config":{"User":"root"}}'
VALID_ID = "sha256:" + hashlib.sha256(CONFIG).hexdigest()
OTHER_ID = "sha256:" + hashlib.sha256(OTHER_CONFIG).hexdigest()
CONFIG_NAME = "blobs/sha256/" + VALID_ID.removeprefix("sha256:")


def write_tar(path, entries):
    with tarfile.open(path, "w") as archive:
        for name, content in entries:
            member = tarfile.TarInfo(name)
            member.size = len(content)
            archive.addfile(member, io.BytesIO(content))


def write_image_archive(path, config=CONFIG, config_name=CONFIG_NAME):
    manifest = json.dumps([{"Config": config_name, "RepoTags": [], "Layers": []}]).encode()
    write_tar(path, [("manifest.json", manifest), (config_name, config)])


def inspect_and_save_stub(root, *, missing=False, user="65532:65532", image_id=VALID_ID,
                          archive_kind="matching"):
    """The tag points to a root image immediately after its first resolution."""
    if missing:
        return "#!/bin/sh\necho missing >&2\nexit 1\n"
    selected = root / "selected.tar"
    retargeted = root / "retargeted.tar"
    if archive_kind == "matching":
        write_image_archive(selected)
    elif archive_kind == "mismatch":
        write_image_archive(selected, OTHER_CONFIG)
    elif archive_kind == "malformed":
        write_tar(selected, [("manifest.json", b"{invalid")])
    elif archive_kind == "missing":
        write_tar(selected, [("manifest.json", json.dumps([{"Config": CONFIG_NAME}]).encode())])
    elif archive_kind == "ambiguous":
        write_tar(selected, [("manifest.json", b"[{}, {}]")])
    else:
        raise ValueError("unknown synthetic archive kind")
    write_image_archive(retargeted, OTHER_CONFIG)
    quote = shlex.quote
    return f"""#!/bin/sh
set -eu
VALID={quote(image_id)}
OTHER={quote(OTHER_ID)}
USER={quote(user)}
if [ "${{1:-}}" = image ] && [ "${{2:-}}" = inspect ]; then
  [ "$3" = --format ] || exit 1
  case "$4" in
    '{{{{.Id}}}}')
      if [ "$5" = "$VALID" ]; then
        echo "$VALID"
      elif [ -e {quote(str(root / "tag-resolved"))} ]; then
        echo "$OTHER"
      else
        touch {quote(str(root / "tag-resolved"))}
        echo "$VALID"
      fi
      ;;
    '{{{{.Config.User}}}}')
      if [ "$5" = "$VALID" ]; then echo "$USER"; else echo root; fi
      ;;
    *) exit 1 ;;
  esac
  exit 0
fi
if [ "${{1:-}}" = save ]; then
  [ "$2" = -o ] && [ "$#" = 4 ] || exit 1
  printf '%s' "$4" > {quote(str(root / "exported-id"))}
  if [ "$4" = "$VALID" ]; then
    cp {quote(str(selected))} "$3"
  else
    cp {quote(str(retargeted))} "$3"
  fi
  exit 0
fi
"""
