import hashlib
import json
import subprocess
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

target = "x86_64-pc-windows-msvc"
metadata = json.loads(subprocess.check_output([
    "cargo", "+stable", "metadata", "--locked", "--format-version", "1",
    "--filter-platform", target,
]))
# Metadata includes optional dependencies that were never compiled.
messages = subprocess.check_output([
    "cargo", "+stable", "build", "--release", "--locked", "--message-format=json",
])
built = {m["package_id"] for m in map(json.loads, messages.splitlines())
         if m["reason"] == "compiler-artifact"}
packages = [p for p in metadata["packages"] if p["id"] in built]
if built != {p["id"] for p in packages}:
    raise ValueError("Missing metadata for a compiled dependency")
root = next(p for p in packages if p["id"] == metadata["resolve"]["root"])
version = root["version"]
build = Path(metadata["target_directory"]) / "release"
exe = build / "naga-control.exe"
image = exe.read_bytes()
offset = int.from_bytes(image[60:64], "little")
if image[:2] != b"MZ" or image[offset:offset+6] != b"PE\0\0\x64\x86":
    raise ValueError("Expected Windows x64 executable")

for path in (Path.home(), Path.cwd()):
    for value in (str(path), path.as_posix()):
        for encoding in ("utf-8", "utf-16-le"):
            if value.encode(encoding).lower() in image.lower():
                raise ValueError("Executable contains a local path. Remap build paths before packaging.")

notices = []
for package in sorted(packages, key=lambda p: p["id"]):
    if package == root:
        continue
    name = package["name"]
    directory = Path(package["manifest_path"]).parent
    files = sorted(f for f in directory.iterdir() if f.is_file() and
                   f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE")))
    if not files:
        if package["license"] in ("Apache-2.0", "MIT OR Apache-2.0",
                                  "(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0"):
            source = "ab_glyph"
        elif package["license"] == "BSL-1.0":
            source = "error-code"
        else:
            raise ValueError(f"Missing license for {name}")
        files = [next(Path(p["manifest_path"]).parent for p in packages if p["name"] == source) / "LICENSE"]
    if name == "hidapi":
        files.append(directory / "etc/hidapi/LICENSE-bsd.txt")
    if name == "epaint_default_fonts":
        files.extend(sorted((directory / "fonts").glob("*.txt")))
    notices.append(f"{name} {package['version']} ({package['license']})")
    notices.extend(f.read_text(encoding="utf-8") for f in files)

output = build / "dist"
output.mkdir(exist_ok=True)
archive = output / f"naga-control-v{version}-windows-x64.zip"
with ZipFile(archive, "w", ZIP_DEFLATED) as bundle:
    bundle.write(exe, exe.name)
    for path in ["README.md", "LICENSE", "assets/Inter-OFL.txt", "assets/JetBrainsMono-OFL.txt"]:
        bundle.write(path)
    bundle.writestr("THIRD-PARTY-NOTICES.txt", "\n\n".join(notices))

with ZipFile(archive) as bundle:
    if bundle.testzip() or bundle.read(exe.name) != image:
        raise ValueError("Archive verification failed")
digest = hashlib.sha256(archive.read_bytes()).hexdigest()
archive.with_suffix(".zip.sha256").write_text(f"{digest}  {archive.name}\n", encoding="ascii")
print(f"{archive.name}  SHA-256: {digest}")
