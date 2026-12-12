import hashlib
import pathlib
import struct
import sys

path = pathlib.Path(sys.argv[1])
data = path.read_bytes()
pe = struct.unpack_from("<I", data, 0x3C)[0]
assert data[pe:pe + 4] == b"PE\0\0", "invalid PE signature"
assert struct.unpack_from("<H", data, pe + 4)[0] == 0x8664, "expected x64 executable"
num_sections = struct.unpack_from("<H", data, pe + 6)[0]
opt_size = struct.unpack_from("<H", data, pe + 20)[0]
opt = pe + 24
assert struct.unpack_from("<H", data, opt)[0] == 0x20B, "expected PE32+"
image_base = struct.unpack_from("<Q", data, opt + 24)[0]
sec_table = opt + opt_size

def rva_to_off(rva: int) -> int:
    for i in range(num_sections):
        s = sec_table + i * 40
        vsize, vaddr, rsize, roff = struct.unpack_from("<IIII", data, s + 8)
        if vaddr <= rva < vaddr + max(vsize, rsize):
            return rva - vaddr + roff
    raise RuntimeError(f"unmapped RVA 0x{rva:x}")

def read_cstr(off: int) -> str:
    end = data.index(0, off)
    return data[off:end].decode("ascii", errors="strict")

exp_rva, exp_size = struct.unpack_from("<II", data, opt + 112)
assert exp_rva != 0 and exp_size != 0, "missing export directory"
exp_off = rva_to_off(exp_rva)
num_names = struct.unpack_from("<I", data, exp_off + 24)[0]
funcs_off = rva_to_off(struct.unpack_from("<I", data, exp_off + 28)[0])
names_off = rva_to_off(struct.unpack_from("<I", data, exp_off + 32)[0])
ords_off = rva_to_off(struct.unpack_from("<I", data, exp_off + 36)[0])
exports = {}
for i in range(num_names):
    name = read_cstr(rva_to_off(struct.unpack_from("<I", data, names_off + 4 * i)[0]))
    ord_idx = struct.unpack_from("<H", data, ords_off + 2 * i)[0]
    exports[name] = struct.unpack_from("<I", data, funcs_off + 4 * ord_idx)[0]
for req in ("D3D12SDKVersion", "D3D12SDKPath"):
    assert req in exports, f"missing required export {req}: {sorted(exports)}"
sdk_ver = struct.unpack_from("<I", data, rva_to_off(exports["D3D12SDKVersion"]))[0]
path_va = struct.unpack_from("<Q", data, rva_to_off(exports["D3D12SDKPath"]))[0]
sdk_path = read_cstr(rva_to_off(path_va - image_base))
assert sdk_ver == 620, f"unexpected D3D12SDKVersion {sdk_ver}"
assert sdk_path == ".\\D3D12\\", f"unexpected D3D12SDKPath {sdk_path!r}"

imp_rva, imp_size = struct.unpack_from("<II", data, opt + 120)
assert imp_rva != 0 and imp_size != 0, "missing import directory"
imp_off = rva_to_off(imp_rva)
allowed = {
    "advapi32.dll", "bcrypt.dll", "bcryptprimitives.dll", "crypt32.dll",
    "d3d12.dll", "d3dcompiler_47.dll", "dbghelp.dll", "dwmapi.dll",
    "dxgi.dll", "gdi32.dll", "hid.dll", "imm32.dll", "kernel32.dll",
    "msvcrt.dll", "ntdll.dll", "ole32.dll", "oleaut32.dll", "psapi.dll",
    "rpcrt4.dll", "secur32.dll", "setupapi.dll", "shcore.dll",
    "shell32.dll", "shlwapi.dll", "synchronization.dll", "ucrtbase.dll",
    "user32.dll", "uxtheme.dll", "wintrust.dll",
    "ws2_32.dll", "xinput1_4.dll",
}
imports = []
cursor = imp_off
while True:
    orig_ft, _ts, _fwd, name_rva, ft = struct.unpack_from("<IIIII", data, cursor)
    if orig_ft == 0 and name_rva == 0 and ft == 0:
        break
    dll = read_cstr(rva_to_off(name_rva)).lower()
    imports.append(dll)
    assert dll != "winmm.dll", "WinMM must be delay-loaded so launch can resolve the System32 copy"
    # The C runtime is linked in (`.cargo/config.toml`): an import of the Visual C++
    # redistributable's DLLs would end the program at once (0xC0000135) where it is not installed.
    assert not dll.startswith(("vcruntime", "msvcp")), f"Visual C++ redistributable import (crt-static lost?): {dll}"
    ok = dll in allowed or dll.startswith("api-ms-win-")
    assert ok, f"unexpected non-system DLL import: {dll}"
    cursor += 20

digest = hashlib.sha256(data).hexdigest()
print(f"Verified RDNANative.exe ({len(data)} bytes) D3D12SDKVersion={sdk_ver} SHA-256: {digest}")
print(f"Exports: {sorted(exports)}")
print(f"Imports ({len(imports)}): {sorted(set(imports))}")
