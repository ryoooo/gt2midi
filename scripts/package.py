"""Build and verify the Windows x64 release. Run from the repository root."""
import hashlib
import io
import json
import os
import re
import subprocess
import urllib.request
import zipfile
from pathlib import Path

TARGET = "x86_64-pc-windows-msvc"
ORT_URL = (
    "https://files.pythonhosted.org/packages/6f/ee/a776ccc71ba54de3739c20c7c815d9695c55db1d08e2b3c621452676c23f/"
    "onnxruntime-1.32.0-cp313-cp313-win_amd64.whl"
)
ORT_WHEEL_SHA256 = "c7f9aa98036ba2a47aa041a4a8c6d0a1f7bfe1bde44c131dcd15ce334f2f148d"
# These exact upstream files contain Microsoft build paths and public attributions.
# Never exempt a replacement file on the basis of the filename alone.
VENDOR_FILES = {
    "onnxruntime.dll": ("capi/onnxruntime.dll", "bf0927ca8efb68ad67f6cad3851641dc78e21a687a3fd959ae262d3252e9fa0a"),
    "licenses/onnxruntime-LICENSE.txt": ("LICENSE", "c250d6278f0b47a6439fb7592b08b58a55eb9f535aa49a1db63211c3f982b674"),
    "licenses/onnxruntime-ThirdPartyNotices.txt": ("ThirdPartyNotices.txt", "bf8073fd6a112ac2a656bb60799652127e881689e51d37ad20df446cd5188b2d"),
}


def runtime_files(target):
    wheel = target / "onnxruntime-1.32.0-win_amd64.whl"
    if not wheel.exists():
        with urllib.request.urlopen(ORT_URL, timeout=90) as response:
            data = response.read(32 * 1024 * 1024)
        if hashlib.sha256(data).hexdigest() != ORT_WHEEL_SHA256:
            raise ValueError("Unexpected ONNX Runtime download")
        wheel.write_bytes(data)
    data = wheel.read_bytes()
    if hashlib.sha256(data).hexdigest() != ORT_WHEEL_SHA256:
        raise ValueError("Unexpected ONNX Runtime wheel")
    with zipfile.ZipFile(io.BytesIO(data)) as z:
        return {name: z.read("onnxruntime/" + path) for name, (path, _) in VENDOR_FILES.items()}


PRIVATE_PATH = re.compile(
    r"[a-z]:/(?!/)(?=[ -~]{3}|[^/\x00-\x1f\ufffd]{1,100}/[\w.])|/(?:users|home|root|private/var|mnt/[a-z])/|//[^/\s]+/users/|"
    r"/(?:appdata|\.cargo/registry/src|\.rustup/toolchains)/",
    re.I,
)
EMAIL = re.compile(r"[\w.+-]+@[\w.-]+\.[a-z]{2,}", re.I)


def check(name, data):
    if name in VENDOR_FILES:
        if hashlib.sha256(data).hexdigest() != VENDOR_FILES[name][1]:
            raise ValueError(f"{name}: unexpected vendor file")
        return
    # The upstream MIT notice must retain its published attribution.
    if name == "THIRD-PARTY-NOTICES.txt":
        attribution = Path("scripts/licenses/egui.txt").read_bytes().splitlines()[0]
        data = data.replace(attribution, b"")
    # Embedded strings may start at either byte alignment in a PE file.
    texts = [data.decode("utf-8", errors="replace")]
    for encoding in ("utf-16le", "utf-16be"):
        texts.extend(data[i:].decode(encoding, errors="ignore") for i in (0, 1))
    for text in texts:
        if match := PRIVATE_PATH.search(text.replace("\\", "/")):
            raise ValueError(f"{name}: local path detected (prefix {match[0]!r}, offset {match.start()})")
        if EMAIL.search(text):
            raise ValueError(f"{name}: email address detected")


def notices(metadata, platform="Windows x64"):
    sections = [f"Third-party software notices for gt2midi ({platform})"]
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
        elif name.startswith("objc2") or name in ("objc-sys", "block2", "dispatch", "dispatch2"):
            # These crates omit the MIT text. dispatch shares Steven Sheldon's attribution.
            files = [Path("scripts/licenses/objc2.txt")]
        elif name == "dpi":
            files = [folder / "LICENSE", folder / "LICENSE-LIBM-MIT"]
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
        if name == "tracing-core":
            files.append(folder / "src/spin/LICENSE")
        if name in ("unicode-ident", "unicode-properties"):
            files.append(folder / "LICENSE-UNICODE")
        content = "\n".join(f.read_text(encoding="utf-8") for f in files)
        if name == "tracing-subscriber":
            source = (folder / "src/fmt/time/datetime.rs").read_text(encoding="utf-8")
            header = source.split("\n\n", 1)[0]
            if "musl" not in header or "Rich Felker" not in header or not all(
                line.startswith("//") for line in header.splitlines()
            ):
                raise ValueError("Review the embedded musl notice in tracing-subscriber")
            content += "\n\n" + "\n".join(line[2:].lstrip() for line in header.splitlines())
        if name == "anymap3":
            content += "\n" + Path("LICENSE").read_text(encoding="utf-8").split("\n\n", 2)[2]
        sections.append(f"{name} {version}\nhttps://crates.io/crates/{name}/{version}\n\n{content}")
    sections.append("gdi2m 0.1.0 (model supplied separately)\nhttps://github.com/maximmashkov1/gdi2m\n\n"
                    + Path("scripts/licenses/gdi2m.txt").read_text(encoding="utf-8"))
    return "\n\n".join(sections).encode()


def archive(files, *, executables=(), verified_files=None):
    for name, data in files.items():
        if verified_files and name in verified_files:
            if data != verified_files[name]:
                raise ValueError(f"{name}: unexpected vendor file")
        else:
            check(name, data)
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w") as output:
        for name, data in files.items():
            # Fixed metadata excludes workstation paths and local timestamps.
            info = zipfile.ZipInfo(name)
            if executables:
                info.create_system = 3
                info.external_attr = (0o100755 if name in executables else 0o100644) << 16
            output.writestr(info, data, zipfile.ZIP_DEFLATED)
    with zipfile.ZipFile(buffer) as result:
        if result.namelist() != list(files) or any(result.read(n) != files[n] for n in files):
            raise ValueError("Archive verification failed")
    return buffer.getvalue()


def build(triple):
    subprocess.run(["cargo", "build", "--locked", "--release", "--lib", "--features", "polyphonic", "--target", triple], check=True)
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", triple, "--features", "polyphonic",
    ]))
    if not {"ort", "ort-sys"}.issubset({p["name"] for p in metadata["packages"]}):
        raise ValueError("Missing polyphonic dependencies")
    version = next(p["version"] for p in metadata["packages"] if p["id"] == metadata["resolve"]["root"])
    return Path(metadata["target_directory"]), version, metadata


def main():
    target, version, metadata = build(TARGET)
    files = {
        "gt2midi.clap": (target / TARGET / "release/gt2midi.dll").read_bytes(),
        **runtime_files(target),
        "POLYPHONIC.md": Path("POLYPHONIC.md").read_bytes(),
        "README.md": Path("README.md").read_bytes(),
        "assets/editor.png": Path("assets/editor.png").read_bytes(),
        "LICENSE": Path("LICENSE").read_bytes(),
        "THIRD-PARTY-NOTICES.txt": notices(metadata),
    }
    data = archive(files)
    dest = target / "dist" / f"gt2midi-v{version}-windows-x64.zip"
    write_release(dest, data)


def write_release(dest, data):
    dest.parent.mkdir(exist_ok=True)
    temp = dest.with_suffix(".zip.tmp")
    temp.write_bytes(data)
    os.replace(temp, dest)
    digest = hashlib.sha256(data).hexdigest()
    dest.with_suffix(".zip.sha256").write_text(f"{digest}  {dest.name}\n", encoding="ascii")
    print(f"Verified {dest.name}  SHA-256 {digest}")


if __name__ == "__main__":
    main()
