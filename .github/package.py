"""Build the portable Windows archive from an already tested Blood build."""
import hashlib
import os
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

compiler = Path(os.environ["BLOOD_ROOT"])
hid = Path(os.environ["HIDAPI_ROOT"])
files = {
    "naga-control.exe": Path("naga-control.exe"),
    "hidapi.dll": hid / "x64/hidapi.dll",
    "notices/HIDAPI-BSD.txt": hid / "LICENSE-bsd.txt",
}
for name in ("LICENSE", "THIRD-PARTY-NOTICES.md", "UNICODE-LICENSE.txt"):
    files[f"notices/blood/{name}"] = compiler / name
for name in ("README.md", "LICENSE", "assets/Inter-OFL.txt", "assets/JetBrainsMono-OFL.txt",
             "assets/mouse-top.png", "assets/mouse-plates.png"):
    files[name] = Path(name)

for name in ("naga-control.exe", "hidapi.dll"):
    image = files[name].read_bytes()
    offset = int.from_bytes(image[60:64], "little")
    if image[:2] != b"MZ" or image[offset:offset+6] != b"PE\0\0\x64\x86":
        raise ValueError(f"Expected Windows x64: {name}")
    if name.endswith(".exe") and image[offset+92:offset+94] != b"\x02\x00":
        raise ValueError("Expected a Windows GUI executable")
    for path in (Path.home(), Path.cwd(), compiler, hid):
        for value in (str(path.resolve()), path.resolve().as_posix()):
            for encoding in ("utf-8", "utf-16-le"):
                if value.encode(encoding).lower() in image.lower():
                    raise ValueError(f"{name} contains a local path")

archive = Path("dist/naga-control-windows-x64.zip")
archive.parent.mkdir(exist_ok=True)
with ZipFile(archive, "w", ZIP_DEFLATED) as bundle:
    for name, path in files.items():
        bundle.write(path, name)
with ZipFile(archive) as bundle:
    if bundle.testzip() or set(bundle.namelist()) != files.keys():
        raise ValueError("Invalid archive")
    for name, path in files.items():
        if not path.stat().st_size or bundle.read(name) != path.read_bytes():
            raise ValueError(f"Archive verification failed: {name}")
digest = hashlib.sha256(archive.read_bytes()).hexdigest()
archive.with_suffix(".zip.sha256").write_text(f"{digest}  {archive.name}\n", encoding="ascii")
print(f"{archive.name}  SHA-256: {digest}")
