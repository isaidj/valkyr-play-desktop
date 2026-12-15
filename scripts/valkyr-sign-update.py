#!/usr/bin/env python3
"""Write signed `<asset>.manifest.json` files for the Valkyr Play in-app updater.

The app pins an Ed25519 public key at build time (OPENNOW_UPDATE_ED25519_PUBLIC_KEY)
and only installs a release asset whose manifest is signed by the matching private
key. The payload format must stay identical to `signature_payload` in
native/opennow-core/src/update_apply/verification.rs.

Environment:
  VALKYR_UPDATE_ED25519_PRIVATE_KEY  base64 32-byte Ed25519 seed (GitHub secret)
  VALKYR_UPDATE_PUBLIC_KEY           base64 32-byte public key pinned in the build

Usage: valkyr-sign-update.py VERSION ASSET [ASSET...]
"""
import base64
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

# PKCS#8 DER prefix for an Ed25519 private key; the 32-byte seed follows it.
PKCS8_ED25519_PREFIX = bytes.fromhex("302e020100300506032b657004220420")


def decode_key(name):
    value = os.environ.get(name, "").strip()
    try:
        key = base64.b64decode(value, validate=True)
    except ValueError:
        sys.exit(f"{name} is not valid base64")
    if len(key) != 32:
        sys.exit(f"{name} must decode to 32 bytes")
    return key


# macOS runners ship LibreSSL as `openssl`, which cannot sign with Ed25519;
# the workflow points OPENSSL at Homebrew's OpenSSL 3 there.
OPENSSL = os.environ.get("OPENSSL", "openssl")


def openssl(*args):
    result = subprocess.run([OPENSSL, *map(str, args)], capture_output=True, text=True)
    if result.returncode != 0:
        sys.exit(f"openssl {args[0]} failed: {result.stderr.strip()}")


def payload(version, asset, size, sha256):
    return (f"OpenNOW update manifest v1\nversion={version}\nasset={asset}\n"
            f"size={size}\nsha256={sha256}\n").encode()


def main():
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    version = sys.argv[1].removeprefix("v")
    if not re.fullmatch(r"\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?", version):
        sys.exit(f"Invalid version: {version}")
    seed = decode_key("VALKYR_UPDATE_ED25519_PRIVATE_KEY")
    pinned = decode_key("VALKYR_UPDATE_PUBLIC_KEY")

    with tempfile.TemporaryDirectory() as work:
        work = Path(work)
        (work / "private.der").write_bytes(PKCS8_ED25519_PREFIX + seed)
        openssl("pkey", "-inform", "DER", "-in", work / "private.der", "-out", work / "private.pem")
        openssl("pkey", "-in", work / "private.pem", "-pubout", "-outform", "DER",
                "-out", work / "public.der")
        if (work / "public.der").read_bytes()[-32:] != pinned:
            sys.exit("The signing secret does not match the public key pinned in the build")
        openssl("pkey", "-in", work / "private.pem", "-pubout", "-out", work / "public.pem")

        for argument in sys.argv[2:]:
            asset = Path(argument)
            name = asset.name
            if not re.fullmatch(r"[A-Za-z0-9._-]+", name) or ".." in name:
                sys.exit(f"Unsafe asset name: {name}")
            data = asset.read_bytes()
            if not data:
                sys.exit(f"Empty asset: {name}")
            digest = hashlib.sha256(data).hexdigest()
            (work / "payload").write_bytes(payload(version, name, len(data), digest))
            openssl("pkeyutl", "-sign", "-rawin", "-inkey", work / "private.pem",
                    "-in", work / "payload", "-out", work / "signature")
            openssl("pkeyutl", "-verify", "-rawin", "-pubin", "-inkey", work / "public.pem",
                    "-in", work / "payload", "-sigfile", work / "signature")
            manifest = {
                "schemaVersion": 1,
                "version": version,
                "asset": name,
                "size": len(data),
                "sha256": digest,
                "signature": base64.b64encode((work / "signature").read_bytes()).decode(),
            }
            target = asset.with_name(name + ".manifest.json")
            target.write_text(json.dumps(manifest, indent=2) + "\n")
            print(f"signed {target.name}")


if __name__ == "__main__":
    main()
