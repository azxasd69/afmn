from __future__ import annotations

import importlib.util
import json
import sys
import threading
import unittest
from pathlib import Path
from urllib.request import Request, urlopen

ROOT = Path(__file__).resolve().parent.parent
MODULE = ROOT / "tools" / "pilot" / "afm.py"
spec = importlib.util.spec_from_file_location("afm_pilot", MODULE)
afm = importlib.util.module_from_spec(spec)
sys.modules["afm_pilot"] = afm
spec.loader.exec_module(afm)

try:
    import cryptography  # noqa: F401
    HAVE_CRYPTO = True
except ModuleNotFoundError:
    HAVE_CRYPTO = False


@unittest.skipUnless(HAVE_CRYPTO, "нужна библиотека cryptography")
class PilotTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.example = json.loads((ROOT / "examples/manifest.example.json").read_text(encoding="utf-8"))

    def test_reference_signature_and_bytes(self):
        cid = afm.verify_manifest(self.example)
        self.assertTrue(cid.startswith("bagaai"))
        data = ((b"AFM demo artifact pdf-extract 2.1.0" + bytes([10])) * 3430)[:123456]
        self.assertEqual(afm.cid_raw(data), self.example["artifact"])
        self.assertEqual(afm.merkle_root([afm.hashlib.sha256(b"\x00" + data).digest()]).hex(), self.example["chunk_root"])

    def test_tamper_is_rejected(self):
        broken = dict(self.example)
        broken["description"] = "подменённое описание"
        with self.assertRaises(Exception):
            afm.verify_manifest(broken)

    def test_publish_serve_roundtrip(self):
        import tempfile
        from types import SimpleNamespace

        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp) / "home"
            source = Path(tmp) / "note.md"
            payload = ("# AFM pilot\n\nПроверка узла.\n" * 40).encode("utf-8")
            source.write_bytes(payload)
            self.assertEqual(afm.main(["init", "--home", str(home)]), 0)
            self.assertEqual(
                afm.main(
                    [
                        "publish",
                        str(source),
                        "--home",
                        str(home),
                        "--kind",
                        "document",
                        "--name",
                        "pilot-note",
                        "--version",
                        "0.1.0",
                        "--license",
                        "unknown",
                        "--description",
                        "Тестовый артефакт",
                    ]
                ),
                0,
            )
            manifest_files = list((home / "manifests").glob("*.json"))
            self.assertEqual(len(manifest_files), 1)
            manifest = json.loads(manifest_files[0].read_text(encoding="utf-8"))
            cid = afm.verify_manifest(manifest)
            self.assertEqual(manifest_files[0].stem, cid)

            afm.reindex(home)
            afm.Handler.home = home
            afm.Handler.token = ""
            afm.Handler.site = "test"
            server = afm.ThreadingHTTPServer(("127.0.0.1", 0), afm.Handler)
            port = server.server_address[1]
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                base = "http://127.0.0.1:%d" % port
                with urlopen(base + "/v0.1/search?q=pilot", timeout=5) as response:
                    data = json.loads(response.read().decode("utf-8"))
                self.assertEqual(data["total"], 1)
                self.assertEqual(data["items"][0]["name"], "pilot-note")

                with urlopen(base + "/v0.1/manifest/" + cid, timeout=5) as response:
                    served = json.loads(response.read().decode("utf-8"))
                self.assertEqual(afm.verify_manifest(served), cid)

                request = Request(base + "/blob/" + manifest["artifact"], headers={"Range": "bytes=0-9"})
                with urlopen(request, timeout=5) as response:
                    self.assertEqual(response.status, 206)
                    self.assertEqual(response.read(), payload[:10])

                with urlopen(base + "/healthz", timeout=5) as response:
                    self.assertEqual(json.loads(response.read().decode("utf-8"))["status"], "ok")
            finally:
                server.shutdown()
                server.server_close()


if __name__ == "__main__":
    unittest.main()
