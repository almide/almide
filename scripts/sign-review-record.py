#!/usr/bin/env python3
"""Sign a review record (review/native.toml, ADR-0046 D3) or a package evidence
record (evidence/<hex>.toml, ADR-0046 D4, D5) with a raw ed25519 key.

    sign-review-record.py RECORD --key KEY.pem [--floors no_malice,contained]
        print the [[signature]] row to append to RECORD
    sign-review-record.py RECORD --message [--floors ...] > message.bin
        write the bytes a signature signs, to sign them with another tool
    sign-review-record.py --self-test

The key is an Ed25519 private key in PEM, as `openssl genpkey -algorithm
ed25519 -out KEY.pem` writes it; signing runs `openssl pkeyutl -sign -rawin`
(OpenSSL 3). The public key to name in a user's `[[trust.signer]]` is the
`key` of the printed row. `--floors` names what the signer vouches for; the
default is both floors. An evidence record (`unit = "evidence"`) is signed for
`measured`, its one floor: the signer re-ran its counts and they matched.

The signed bytes (almide's `review_signature::message`, the same here):
"almide-review-record-v1\\n", then the JSON of
{"floors": [<the floors, sorted, each once>], "record": <RECORD without its
`signature` key>}, with no whitespace, keys sorted by code point, JSON's own
string escapes and UTF-8. A record holds no float and no date.
"""
import base64
import json
import os
import subprocess
import sys
import tempfile
import tomllib

PREFIX = b"almide-review-record-v1\n"
FLOORS = ("contained", "no_malice")
EVIDENCE_FLOORS = ("measured",)


def plain(value):
    if isinstance(value, bool) or isinstance(value, (int, str)):
        return value
    if isinstance(value, list):
        return [plain(v) for v in value]
    if isinstance(value, dict):
        return {k: plain(v) for k, v in value.items()}
    raise SystemExit("the record holds a float or a date, which a review record has none of")


def message(record, floors):
    body = {k: plain(v) for k, v in record.items() if k != "signature"}
    doc = {"floors": sorted(set(floors)), "record": body}
    return PREFIX + json.dumps(doc, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode("utf-8")


def openssl(*args, data=None):
    return subprocess.run(["openssl", *args], input=data, capture_output=True, check=True).stdout


def sign(key_pem, data):
    with tempfile.TemporaryDirectory() as d:
        path = os.path.join(d, "message.bin")
        with open(path, "wb") as f:
            f.write(data)
        sig = openssl("pkeyutl", "-sign", "-rawin", "-inkey", key_pem, "-in", path)
    der = openssl("pkey", "-in", key_pem, "-pubout", "-outform", "DER")
    if len(sig) != 64 or len(der) < 32:
        raise SystemExit(f"{key_pem} is not an ed25519 key")
    return base64.b64encode(der[-32:]).decode(), base64.b64encode(sig).decode()


def floors_of(argv, record):
    allowed = EVIDENCE_FLOORS if record.get("unit") == "evidence" else FLOORS
    if "--floors" not in argv:
        return list(allowed)
    floors = [f.strip() for f in argv[argv.index("--floors") + 1].split(",") if f.strip()]
    bad = [f for f in floors if f not in allowed]
    if not floors or bad:
        raise SystemExit(f"--floors takes {', '.join(allowed)}, comma-separated, for this record")
    return floors


SELF_RECORD = (
    'unit = "native"\nnative_tree = "h1:3ZL/+3CNc1KfLm+7rKJehzNlsm43T0Ki4xR7Sb1+WAs="\n'
    'native_lock = "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"\n\n'
    '[[fn]]\nfile = "fixed.almd"\nname = "now_ms"\n'
    'decl = "sha256:1e4d5fe6d26ad1fdbf17760381766aebfa1d9fd5ff12a2df47d153e013046669"\n\n'
    '[[unsafe]]\nfile = "native/host.rs"\nline = 6\nkind = "unsafe"\n'
    'why = "tab\\there, \\"quoted\\", \\u0001 and café"\n\n'
    '[floors]\nno_malice = true\ncontained = true\n\n'
    '[[signature]]\nkey = "ignored"\nsig = "ignored"\nfloors = ["no_malice"]\n'
)

SELF_EXPECTED = (
    'almide-review-record-v1\n'
    '{"floors":["contained","no_malice"],"record":{'
    '"floors":{"contained":true,"no_malice":true},'
    '"fn":[{"decl":"sha256:1e4d5fe6d26ad1fdbf17760381766aebfa1d9fd5ff12a2df47d153e013046669","file":"fixed.almd","name":"now_ms"}],'
    '"native_lock":"sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",'
    '"native_tree":"h1:3ZL/+3CNc1KfLm+7rKJehzNlsm43T0Ki4xR7Sb1+WAs=",'
    '"unit":"native",'
    '"unsafe":[{"file":"native/host.rs","kind":"unsafe","line":6,"why":"tab\\there, \\"quoted\\", \\u0001 and café"}]}}'
)


def self_test():
    got = message(tomllib.loads(SELF_RECORD), ["no_malice", "contained", "no_malice"]).decode("utf-8")
    if got != SELF_EXPECTED:
        raise SystemExit(f"sign-review-record self-test: the message differs\n got {got!r}\nwant {SELF_EXPECTED!r}")
    try:
        message(tomllib.loads("x = 1.5\n"), [])
    except SystemExit:
        pass
    else:
        raise SystemExit("sign-review-record self-test: a float was accepted")
    print("sign-review-record self-test: the message matches almide's review_signature test vector")


def main(argv):
    if argv[1:] == ["--self-test"]:
        return self_test()
    if len(argv) < 3 or argv[1].startswith("-"):
        raise SystemExit(__doc__)
    with open(argv[1], "rb") as f:
        record = tomllib.load(f)
    floors = floors_of(argv, record)
    data = message(record, floors)
    if "--message" in argv:
        sys.stdout.buffer.write(data)
        return
    if "--key" not in argv:
        raise SystemExit(__doc__)
    key, sig = sign(argv[argv.index("--key") + 1], data)
    listed = ", ".join(json.dumps(f) for f in sorted(set(floors)))
    print(f'[[signature]]\nkey = "ed25519:{key}"\nsig = "ed25519:{sig}"\nfloors = [{listed}]')


if __name__ == "__main__":
    main(sys.argv)
