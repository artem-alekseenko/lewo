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


OCI_INDEX = "application/vnd.oci.image.index.v1+json"
OCI_MANIFEST = "application/vnd.oci.image.manifest.v1+json"
OCI_CONFIG = "application/vnd.oci.image.config.v1+json"
OCI_LAYER = "application/vnd.oci.image.layer.v1.tar+gzip"


class OCIArchiveFixture:
    """Small Docker-save layout with an optional BuildKit provenance manifest."""

    def __init__(self):
        self.entries = {}
        self.platform = {"os": "linux", "architecture": "amd64"}
        self.config = {**json.loads(CONFIG), **self.platform}
        self.layers = [
            self.blob(b"first compressed layer", OCI_LAYER),
            self.blob(b"second compressed layer", OCI_LAYER),
        ]
        self.config_descriptor = self.blob(self.config, OCI_CONFIG)
        self.manifest = {
            "schemaVersion": 2, "mediaType": OCI_MANIFEST,
            "config": self.config_descriptor, "layers": self.layers,
        }
        self.docker_manifest = {
            "Config": self.name(self.config_descriptor),
            "Layers": [self.name(layer) for layer in self.layers],
            "RepoTags": [],
        }

    @staticmethod
    def name(descriptor):
        return "blobs/" + descriptor["digest"].replace(":", "/")

    def blob(self, value, media_type):
        content = value if isinstance(value, bytes) else json.dumps(value).encode()
        descriptor = {
            "mediaType": media_type,
            "digest": "sha256:" + hashlib.sha256(content).hexdigest(),
            "size": len(content),
        }
        self.entries[self.name(descriptor)] = content
        return descriptor

    def select(self):
        self.selected = self.blob(self.manifest, OCI_MANIFEST)
        self.selected["platform"] = self.platform.copy()
        return self.selected

    def attestation(self):
        config = self.blob(b"{}", "application/vnd.oci.empty.v1+json")
        config["data"] = "e30="
        predicate = "https://slsa.dev/provenance/v1"
        statement = self.blob({
            "_type": "https://in-toto.io/Statement/v1",
            "predicateType": predicate,
            "subject": [{"digest": {"sha256": self.selected["digest"][7:]}}],
            "predicate": {},
        }, "application/vnd.in-toto+json")
        statement["annotations"] = {"in-toto.io/predicate-type": predicate}
        subject = {key: self.selected[key] for key in ("mediaType", "digest", "size")}
        self.attestation_manifest = {
            "schemaVersion": 2, "mediaType": OCI_MANIFEST,
            "artifactType": "application/vnd.docker.attestation.manifest.v1+json",
            "config": config, "layers": [statement], "subject": subject,
        }
        return self.attestation_descriptor()

    def attestation_descriptor(self):
        descriptor = self.blob(self.attestation_manifest, OCI_MANIFEST)
        descriptor["platform"] = {"os": "unknown", "architecture": "unknown"}
        descriptor["annotations"] = {
            "vnd.docker.reference.type": "attestation-manifest",
            "vnd.docker.reference.digest": self.selected["digest"],
        }
        return descriptor

    def index(self, descriptors):
        return self.blob({
            "schemaVersion": 2, "mediaType": OCI_INDEX, "manifests": descriptors,
        }, OCI_INDEX)

    def root(self, descriptor):
        self.entries["index.json"] = json.dumps({
            "schemaVersion": 2, "mediaType": OCI_INDEX, "manifests": [descriptor],
        }).encode()
        self.entries["oci-layout"] = b'{"imageLayoutVersion":"1.0.0"}'
        self.entries["manifest.json"] = json.dumps([self.docker_manifest]).encode()

    def write(self, path):
        write_tar(path, self.entries.items())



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
    elif archive_kind in ("oci-matching", "oci-mismatch"):
        fixture = OCIArchiveFixture()
        platform = fixture.select()
        index = fixture.index([platform, fixture.attestation()])
        fixture.root(index)
        image_id = index["digest"]
        if archive_kind == "oci-mismatch":
            fixture.entries[fixture.name(fixture.layers[0])] = b"corrupt layer"
        fixture.write(selected)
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
