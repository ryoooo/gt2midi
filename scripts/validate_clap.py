"""Validate the packaged Windows plugin at 48 kHz without a user model."""
import hashlib
import io
import os
import subprocess
import tarfile
import tempfile
import tomllib
import urllib.request
import zipfile
from pathlib import Path

VERSION = "0.4.1"
URL = f"https://codeload.github.com/free-audio/clap-validator/tar.gz/refs/tags/{VERSION}"
SHA256 = "21edbabfd92707a730ae93b98d850dfd61aceb3aa80f5b39e7eb2e7e9e9d77c7"


def build_validator(cache):
    archive = cache / f"{VERSION}.tar.gz"
    if not archive.exists():
        with urllib.request.urlopen(URL, timeout=60) as response:
            data = response.read()
    else:
        data = archive.read_bytes()
    if hashlib.sha256(data).hexdigest() != SHA256:
        raise ValueError(f"Unexpected validator source checksum. Check {archive}")
    if not archive.exists():
        archive.write_bytes(data)

    with tempfile.TemporaryDirectory(dir=cache) as temp:
        with tarfile.open(fileobj=io.BytesIO(data)) as source:
            source.extractall(temp, filter="data")
        root = Path(temp) / f"clap-validator-{VERSION}"
        # Upstream validate has no CLI setting for its default host sample rate.
        process = root / "src/plugin/process.rs"
        code = process.read_text(encoding="utf-8")
        default = "Self::with_config(plugin, buffer, 44100.0, 1)"
        if code.count(default) != 1:
            raise ValueError("Unexpected clap-validator default sample rate")
        process.write_text(code.replace(default, default.replace("44100", "48000")), encoding="utf-8")
        subprocess.run([
            "cargo", "build", "--locked", "--manifest-path", root / "Cargo.toml",
            "--target-dir", cache / "target",
        ], check=True)
    return cache / "target/debug/clap-validator.exe"


def main():
    version = tomllib.loads(Path("Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    target = Path(os.environ.get("CARGO_TARGET_DIR", "target")).resolve()
    package = target / "dist" / f"gt2midi-v{version}-windows-x64.zip"
    cache = target / "clap-validator"
    cache.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=cache) as temp:
        with zipfile.ZipFile(package) as release:
            plugin = release.extract("gt2midi.clap", temp)
            release.extract("onnxruntime.dll", temp)
        validator = build_validator(cache)
        subprocess.run([
            validator, "validate", "--jobs", "1", "--exclude", "^process-varying-sample-rates$", plugin,
        ], check=True, cwd=temp, env=dict(os.environ, LOCALAPPDATA=temp, TEMP=temp, TMP=temp))


if __name__ == "__main__":
    main()
