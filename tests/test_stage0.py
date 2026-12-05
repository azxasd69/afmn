from __future__ import annotations

import base64
import hashlib
import json
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))

import validate_manifest as vm  # noqa: E402


def jcs_dumps(obj) -> str:
    if isinstance(obj, dict):
        items = sorted(obj.items(), key=lambda kv: kv[0].encode("utf-16-be"))
        return "{" + ",".join(json.dumps(k, ensure_ascii=False) + ":" + jcs_dumps(v) for k, v in items) + "}"
    if isinstance(obj, list):
        return "[" + ",".join(jcs_dumps(x) for x in obj) + "]"
    return json.dumps(obj, ensure_ascii=False, separators=(",", ":"))


def b64u_decode(s: str) -> bytes:
    pad = "=" * ((4 - len(s) % 4) % 4)
    return base64.urlsafe_b64decode(s + pad)


def b58_decode(s: str) -> bytes:
    alphabet = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
    n = 0
    for ch in s:
        n = n * 58 + alphabet.index(ch)
    out = n.to_bytes((n.bit_length() + 7) // 8, "big")
    return out


class Stage0ManifestTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.schema = vm.load_json(ROOT / "spec/schemas/manifest.schema.json")
        cls.example = vm.load_json(ROOT / "examples/manifest.example.json")

    def test_example_manifest_is_valid(self) -> None:
        errors = vm.validate(self.example, self.schema, self.schema)
        self.assertEqual(errors, [])

    def test_negative_fixtures_are_rejected(self) -> None:
        fixtures = sorted((ROOT / "tests/fixtures").glob("invalid-*.json"))
        self.assertGreaterEqual(len(fixtures), 5)
        for fixture in fixtures:
            with self.subTest(fixture=fixture.name):
                data = vm.load_json(fixture)
                errors = vm.validate(data, self.schema, self.schema)
                self.assertTrue(errors, f"Expected errors for {fixture.name}")

    def test_example_artifact_cid_and_merkle_match_demo_bytes(self) -> None:
        data = (b"AFM demo artifact pdf-extract 2.1.0\n" * 3430)[:123456]
        self.assertEqual(len(data), self.example["size"])

        art_raw = bytes([0x01, 0x55, 0x12, 0x20]) + hashlib.sha256(data).digest()
        expected_cid = "b" + base64.b32encode(art_raw).decode("ascii").lower().rstrip("=")
        self.assertEqual(self.example["artifact"], expected_cid)

        leaf = hashlib.sha256(b"\x00" + data).digest()
        self.assertEqual(self.example["chunk_root"], leaf.hex())

    def test_example_signature_structure_and_ed25519_if_available(self) -> None:
        sig_entry = self.example["signatures"][0]
        header = json.loads(b64u_decode(sig_entry["protected"]).decode("utf-8"))
        self.assertEqual(header["alg"], "Ed25519")
        self.assertTrue(header["kid"].startswith(self.example["author"]))
        raw_sig = b64u_decode(sig_entry["signature"])
        self.assertEqual(len(raw_sig), 64)

        try:
            from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
        except ImportError:
            return

        did = self.example["author"]
        self.assertTrue(did.startswith("did:key:z"))
        multicodec_pub = b58_decode(did[len("did:key:z") :])
        self.assertEqual(multicodec_pub[:2], b"\xed\x01")
        pub = Ed25519PublicKey.from_public_bytes(multicodec_pub[2:])

        body = {k: v for k, v in self.example.items() if k != "signatures"}
        signing_input = (
            b"afm-manifest-v0.1\x00"
            + sig_entry["protected"].encode("ascii")
            + b"."
            + jcs_dumps(body).encode("utf-8")
        )
        pub.verify(raw_sig, signing_input)


if __name__ == "__main__":
    unittest.main()
