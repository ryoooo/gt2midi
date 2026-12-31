"""Build an ad-hoc signed Apple Silicon CLAP bundle on macOS."""
import ctypes
import hashlib
import io
import plistlib
import shutil
import subprocess
import tarfile
import tempfile
import urllib.request
from pathlib import Path

from package import archive, build, notices, write_release

TARGET = "aarch64-apple-darwin"
BUNDLE = Path("gt2midi.clap")
BINARY = BUNDLE / "Contents/MacOS/gt2midi"
RUNTIME = BUNDLE / "Contents/Frameworks/libonnxruntime.dylib"
ORT_VERSION = "1.32.0"
ORT = f"onnxruntime-osx-arm64-{ORT_VERSION}"
ORT_SHA256 = "8ddca23f532b9d4fbb279ba9b08dab6c0ac94fdc9aec2eb44a1db7049216c043"


def runtime_files(target):
    path = target / f"{ORT}.tgz"
    if path.exists():
        data = path.read_bytes()
    else:
        url = f"https://github.com/microsoft/onnxruntime/releases/download/v{ORT_VERSION}/{ORT}.tgz"
        with urllib.request.urlopen(url, timeout=90) as response:
            data = response.read(128 * 1024 * 1024)
    if hashlib.sha256(data).hexdigest() != ORT_SHA256:
        raise ValueError("Unexpected ONNX Runtime archive")
    if not path.exists():
        path.write_bytes(data)
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as tar:
        return {
            RUNTIME.as_posix(): tar.extractfile(f"{ORT}/lib/libonnxruntime.{ORT_VERSION}.dylib").read(),
            "licenses/onnxruntime-LICENSE.txt": tar.extractfile(f"{ORT}/LICENSE").read(),
            "licenses/onnxruntime-ThirdPartyNotices.txt": tar.extractfile(f"{ORT}/ThirdPartyNotices.txt").read(),
        }


def run(*args):
    subprocess.run(args, check=True)


def main():
    target, version, metadata = build(TARGET)
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        binary = root / BINARY
        binary.parent.mkdir(parents=True)
        shutil.copyfile(target / TARGET / "release/libgt2midi.dylib", binary)
        binary.chmod(0o755)
        # Drop Mach-O object paths and give the dylib a build-independent install name.
        run("strip", "-x", binary)
        run("install_name_tool", "-id", "@rpath/gt2midi", binary)
        (root / BUNDLE / "Contents/Info.plist").write_bytes(plistlib.dumps({
            "CFBundleExecutable": "gt2midi",
            "CFBundleIdentifier": "local.gt2midi.fx",
            "CFBundleName": "gt2midi",
            "CFBundlePackageType": "BNDL",
            "CFBundleShortVersionString": version,
            "CFBundleVersion": version,
        }))
        vendor = runtime_files(target)
        runtime = root / RUNTIME
        runtime.parent.mkdir()
        runtime.write_bytes(vendor[RUNTIME.as_posix()])
        runtime.chmod(0o755)
        run("codesign", "--force", "--sign", "-", root / BUNDLE)
        files = {p.relative_to(root).as_posix(): p.read_bytes()
                 for p in sorted((root / BUNDLE).rglob("*")) if p.is_file()}
        files.update((name, data) for name, data in vendor.items() if name.startswith("licenses/"))
        files["POLYPHONIC.md"] = Path("POLYPHONIC.md").read_bytes()
        files["LICENSE"] = Path("LICENSE").read_bytes()
        files["README.md"] = Path("README.md").read_bytes()
        files["assets/editor.png"] = Path("assets/editor.png").read_bytes()
        files["THIRD-PARTY-NOTICES.txt"] = notices(metadata, "macOS Apple Silicon")
        data = archive(files, executables=(BINARY.as_posix(), RUNTIME.as_posix()), verified_files=vendor)
        path = root / "release.zip"
        path.write_bytes(data)
        extracted = root / "unpacked"
        run("ditto", "-x", "-k", path, extracted)
        run("lipo", extracted / BINARY, "-verify_arch", "arm64")
        run("lipo", extracted / RUNTIME, "-verify_arch", "arm64")
        run("codesign", "--verify", "--deep", "--strict", extracted / BUNDLE)
        ort = ctypes.CDLL(str(extracted / RUNTIME))
        ort.OrtGetApiBase.restype = ctypes.POINTER(ctypes.CFUNCTYPE(ctypes.c_void_p, ctypes.c_uint32))
        if not ort.OrtGetApiBase()[0](22):
            raise ValueError("Missing ONNX Runtime API 22")
        plugin = ctypes.CDLL(str(extracted / BINARY))
        ctypes.c_uint32.in_dll(plugin, "clap_entry")

    write_release(target / "dist" / f"gt2midi-v{version}-macos-arm64.zip", data)


if __name__ == "__main__":
    main()
