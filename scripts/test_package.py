import unittest
from pathlib import Path

from package import archive, check


class PrivacyTests(unittest.TestCase):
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
