import io
import tempfile
import unittest
import zipfile
from pathlib import Path

from package import archive, check, notices


class MacPackageTests(unittest.TestCase):
    def test_reject_modified_runtime(self):
        with self.assertRaisesRegex(ValueError, "unexpected vendor file"):
            archive({"libonnxruntime.dylib": b"modified"}, verified_files={"libonnxruntime.dylib": b"original"})

    def test_reject_unverified_runtime_archive(self):
        from package_macos import ORT, runtime_files

        with tempfile.TemporaryDirectory() as tmp:
            (Path(tmp) / f"{ORT}.tgz").write_bytes(b"modified")
            with self.assertRaisesRegex(ValueError, "Unexpected ONNX Runtime archive"):
                runtime_files(Path(tmp))

    def test_bundle_permissions(self):
        binary = "gt2midi.clap/Contents/MacOS/gt2midi"
        plist = "gt2midi.clap/Contents/Info.plist"
        data = archive({binary: b"plugin", plist: b"info"}, executables=(binary,))
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            self.assertEqual(z.getinfo(binary).external_attr >> 16, 0o100755)
            self.assertEqual(z.getinfo(plist).external_attr >> 16, 0o100644)


class NoticesTests(unittest.TestCase):
    def test_musl_notice_stops_before_source(self):
        with tempfile.TemporaryDirectory() as tmp:
            src = Path(tmp) / "src/fmt/time/datetime.rs"
            src.parent.mkdir(parents=True)
            (Path(tmp) / "LICENSE").write_text("outer license", encoding="utf-8")
            src.write_text("// musl\n// Rich Felker\n\nuse std::fmt;", encoding="utf-8")
            pkg = {"name": "tracing-subscriber", "version": "1", "manifest_path": str(Path(tmp) / "Cargo.toml")}
            data = notices({"packages": [pkg]})
            self.assertIn(b"Rich Felker", data)
            self.assertNotIn(b"use std", data)

    def test_combined_licenses(self):
        for name, licenses in [
            ("tracing-core", ["LICENSE", "src/spin/LICENSE"]),
            ("dpi", ["LICENSE", "LICENSE-LIBM-MIT"]),
            ("unicode-ident", ["LICENSE-MIT", "LICENSE-UNICODE"]),
            ("unicode-properties", ["LICENSE-MIT", "LICENSE-UNICODE"]),
        ]:
            with self.subTest(name=name), tempfile.TemporaryDirectory() as tmp:
                for filename in licenses:
                    (Path(tmp) / filename).parent.mkdir(parents=True, exist_ok=True)
                    (Path(tmp) / filename).write_text(f"<{filename}>", encoding="utf-8")
                pkg = {"name": name, "version": "1", "manifest_path": str(Path(tmp) / "Cargo.toml")}
                data = notices({"packages": [pkg]})
                for filename in licenses:
                    self.assertIn(f"<{filename}>".encode(), data)


class PrivacyTests(unittest.TestCase):
    def test_vendor_exception_requires_exact_bytes(self):
        for name in ("onnxruntime.dll", "licenses/onnxruntime-ThirdPartyNotices.txt"):
            with self.assertRaises(ValueError):
                check(name, b"replacement")

    def test_rejects_private_strings_in_binary_data(self):
        for text in [
            r"D:\Users\example\src\plugin.rs",
            "/Users/example/project",
            "/home/example/project",
            "D:/資料/project",
            "/mnt/c/Users/example/project",
            "example@example.invalid",
        ]:
            for encoding in ["utf-8", "utf-16le", "utf-16be"]:
                for prefix in [b"\x00", b"\x00\x00"]:
                    with self.subTest(text=text, encoding=encoding, offset=len(prefix)):
                        with self.assertRaises(ValueError):
                            check("plugin", prefix + text.encode(encoding) + b"\x00")

    def test_rejects_leak_in_non_binary_member(self):
        with self.assertRaises(ValueError):
            archive({"gt2midi.clap": b"clean", "README.md": b"/home/example/notes"})

    def test_allows_project_urls(self):
        check("plugin", b"\x00gt2midihttps://github.com/ryoooo/gt2midi\x00")

    def test_upstream_notice_exception_is_limited_to_attribution(self):
        notice = Path("scripts/licenses/egui.txt").read_bytes()
        check("THIRD-PARTY-NOTICES.txt", notice)
        with self.assertRaises(ValueError):
            check("THIRD-PARTY-NOTICES.txt", notice + b"\nother@example.invalid")
        with self.assertRaises(ValueError):
            check("gt2midi.clap", notice)


if __name__ == "__main__":
    unittest.main()
