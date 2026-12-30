"""Build and verify the Windows x64 release. Run from the repository root."""
import hashlib
import io
import json
import os
import re
import subprocess
import zipfile
from pathlib import Path

TARGET = "x86_64-pc-windows-msvc"
PRIVATE_PATH = re.compile(
    r"[a-z]:/(?!/)(?=[ -~]{3}|[^/\x00-\x1f\ufffd]{1,100}/[\w.])|/(?:users|home|root|private/var|mnt/[a-z])/|//[^/\s]+/users/|"
    r"/(?:appdata|\.cargo/registry/src|\.rustup/toolchains)/",
    re.I,
)
EMAIL = re.compile(r"[\w.+-]+@[\w.-]+\.[a-z]{2,}", re.I)


def check(name, data):
    # The upstream MIT notice must retain its published attribution.
    if name == "THIRD-PARTY-NOTICES.txt":
        attribution = Path("scripts/licenses/egui.txt").read_bytes().splitlines()[0]
        data = data.replace(attribution, b"")
    # Embedded strings may start at either byte alignment in a PE file.
    texts = [data.decode("utf-8", errors="replace")]
    for encoding in ("utf-16le", "utf-16be"):
        texts.extend(data[i:].decode(encoding, errors="ignore") for i in (0, 1))
    for text in texts:
        if PRIVATE_PATH.search(text.replace("\\", "/")):
            raise ValueError(f"{name}: local path detected")
        if EMAIL.search(text):
            raise ValueError(f"{name}: email address detected")


def notices(metadata):
    sections = ["Third-party software notices for gt2midi (Windows x64)"]
    egui = {"egui", "ecolor", "egui_glow", "emath", "epaint", "epaint_default_fonts"}
    for pkg in metadata["packages"]:
        name, version = pkg["name"], pkg["version"]
        if name in ("gt2midi", "hound"):  # hound is only used by the benchmark
            continue
        folder = Path(pkg["manifest_path"]).parent
        if name in ("nice-plug", "nice-plug-core", "nice-plug-derive", "nice-plug-egui"):
            # These crates omit the workspace ISC license from their archives.
            files = [Path("scripts/nice-plug-LICENSE")]
        elif name in egui:
            files = [Path("scripts/licenses/egui.txt")]
            if name == "epaint_default_fonts":
                files.extend(sorted((folder / "fonts").glob("*.txt")))
        elif name in ("accesskit", "profiling", "clipboard-win"):
            files = [Path(f"scripts/licenses/{name}.txt")]
        elif name == "open":
            files = [folder / "LICENSE.md"]
        elif name == "self_cell":
            files = [folder / "LICENSE-APACHE"]
        elif name == "cfg_aliases":
            files = [folder / "LICENSE", folder / "NOTICES.md"]
        elif name == "anymap3":
            files = [folder / "COPYING"]
        else:
            files = sorted(f for f in folder.iterdir() if f.name.lower().startswith("license") and "mit" in f.name.lower()) or [folder / "LICENSE"]
        if name == "unicode-ident":
            files.append(folder / "LICENSE-UNICODE")
        content = "\n".join(f.read_text(encoding="utf-8") for f in files)
        if name == "anymap3":
            content += "\n" + Path("LICENSE").read_text(encoding="utf-8").split("\n\n", 2)[2]
        sections.append(f"{name} {version}\nhttps://crates.io/crates/{name}/{version}\n\n{content}")
    return "\n\n".join(sections).encode()


def archive(files):
    for name, data in files.items():
        check(name, data)
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w") as output:
        for name, data in files.items():
            # Fixed metadata excludes workstation paths and local timestamps.
            output.writestr(zipfile.ZipInfo(name), data, zipfile.ZIP_DEFLATED)
    with zipfile.ZipFile(buffer) as result:
        if result.namelist() != list(files) or any(result.read(n) != files[n] for n in files):
            raise ValueError("Archive verification failed")
    return buffer.getvalue()


def main():
    subprocess.run(["cargo", "build", "--locked", "--release", "--target", TARGET], check=True)
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", TARGET,
    ]))
    version = next(p["version"] for p in metadata["packages"] if p["id"] == metadata["resolve"]["root"])
    target = Path(metadata["target_directory"])
    files = {
        "gt2midi.clap": (target / TARGET / "release/gt2midi.dll").read_bytes(),
        "README.md": Path("README.md").read_bytes(),
        "assets/editor.png": Path("assets/editor.png").read_bytes(),
        "LICENSE": Path("LICENSE").read_bytes(),
        "THIRD-PARTY-NOTICES.txt": notices(metadata),
    }
    data = archive(files)
    dest = target / "dist" / f"gt2midi-v{version}-windows-x64.zip"
    dest.parent.mkdir(exist_ok=True)
    temp = dest.with_suffix(".zip.tmp")
    temp.write_bytes(data)
    os.replace(temp, dest)
    digest = hashlib.sha256(data).hexdigest()
    dest.with_suffix(".zip.sha256").write_text(f"{digest}  {dest.name}\n", encoding="ascii")
    print(f"Verified {dest.name}  SHA-256 {digest}")


if __name__ == "__main__":
    main()
