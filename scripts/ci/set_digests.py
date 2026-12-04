#!/usr/bin/env python3
"""Rewrite the fleetlayer-cloud kustomization's commit line and image digest: set_digests.py <file> <commit> <app>.

From VisualCI (Apache-2.0), changed: one image."""
import re
import sys

path, commit, app = sys.argv[1:4]
if not app.startswith("sha256:"):
    sys.exit(f"not a digest: {app!r}")
text = open(path).read()
text = re.sub(r"^# fleetlayer-cloud commit: [0-9a-f]{40}$", f"# fleetlayer-cloud commit: {commit}", text, flags=re.M)
text, n = re.subn(
    r"(- name: ghcr\.io/fleetlayer/fleetlayer-cloud\n\s+digest: )sha256:[0-9a-f]+", rf"\g<1>{app}", text
)
if n != 1:
    sys.exit(f"{path}: no digest line for fleetlayer-cloud")
open(path, "w").write(text)
