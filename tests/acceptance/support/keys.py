import ctypes, errno, mmap, os, platform, sys

# Made-up key of the test, in a keyring that only this process and its children have.
libc = ctypes.CDLL(None, use_errno=True)
X86 = platform.machine() == "x86_64"
NUMBERS = {"64": (248, 249, 250) if X86 else (217, 218, 219), "32": (286, 287, 288)}
low = mmap.mmap(-1, 8192, flags=mmap.MAP_PRIVATE | mmap.MAP_ANONYMOUS | (0x40 if X86 else 0), prot=7)
base = ctypes.addressof(ctypes.c_char.from_buffer(low))
code = bytes.fromhex("5389f889f387d14489c64489cfcd805bc3")
low[4096 : 4096 + len(code)] = code
old = ctypes.CFUNCTYPE(ctypes.c_int, *[ctypes.c_uint] * 6)(base + 4096)


def call(form, number, *args):
    args = [arg & 0xFFFFFFFF if form == "32" else ctypes.c_long(arg) for arg in args]
    args += [0] * (5 - len(args)) if form == "32" else []
    number = NUMBERS[form][number]
    if form == "64":
        result = libc.syscall(ctypes.c_long(number), *args)
        return -ctypes.get_errno() if result == -1 else result
    return old(number, *args)


def text(offset, value):
    low[offset : offset + len(value) + 1] = value + b"\0"
    return base + offset


def show(form):
    kind, name = text(0, b"user"), text(16, sys.argv[1].encode())
    more, out = text(256, b"more"), base + 512
    for what, answer in [
        ("read", lambda: call(form, 2, 11, int(sys.argv[2]), out, 64)),
        ("add", lambda: call(form, 0, kind, more, more, 4, -3)),
        ("search", lambda: call(form, 1, kind, name, 0, 0)),
    ]:
        result = answer()
        print(form, what, errno.errorcode[-result] if result < 0 else "works")


if len(sys.argv) == 2:
    if call("64", 2, 1, 0) < 0:
        sys.exit("no new keyring")
    kind, name = text(0, b"user"), text(16, sys.argv[1].encode())
    key = call("64", 0, kind, name, text(256, b"made-up"), 7, -3)
    if key < 0:
        sys.exit("no new key")
    sys.argv.append(str(key))
    for form in ("64", "32") if X86 else ("64",):
        show(form)
    sys.stdout.flush()
    os.execvp(os.environ["AB"], ["agents-bunker", "run", "--", "python3", "-c", os.environ["SCRIPT"], *sys.argv[1:]])
for form in ("64", "32") if X86 else ("64",):
    show(form)
print("end")
