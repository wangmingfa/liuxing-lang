#!/usr/bin/env python3
# Minimal in-memory SFTP v3 server used by remote_check (stdin/stdout binary packets).
import sys, struct

FILES = {
    "/remote": None,
    "/remote/hello.txt": b"remote hello\n",
    "/remote/sub": None,
    "/remote/sub/note.txt": b"note\n",
}
HANDLES = {}
NEXT_H = 1

def read_exact(n):
    buf = b""
    while len(buf) < n:
        part = sys.stdin.buffer.read(n - len(buf))
        if not part:
            return None
        buf += part
    return buf

def pack_u32(v): return struct.pack(">I", v & 0xFFFFFFFF)
def pack_u64(v): return struct.pack(">Q", v & 0xFFFFFFFFFFFFFFFF)
def pack_str(b):
    if isinstance(b, str): b = b.encode("utf-8")
    return pack_u32(len(b)) + b
def unpack_str(buf, off):
    n = struct.unpack(">I", buf[off:off+4])[0]
    return buf[off+4:off+4+n], off+4+n
def attrs(isdir, size):
    perms = 0o040755 if isdir else 0o100644
    return pack_u32(0xF) + pack_u64(size) + pack_u32(0) + pack_u32(0) + pack_u32(perms) + pack_u32(0) + pack_u32(0)

def send(obj):
    sys.stdout.buffer.write(pack_u32(len(obj)) + obj)
    sys.stdout.buffer.flush()

def status(rid, code):
    send(bytes([101]) + pack_u32(rid) + pack_u32(code))

def norm(path):
    if path == "": return "."
    while "//" in path: path = path.replace("//", "/")
    if len(path) > 1 and path.endswith("/"): path = path[:-1]
    return path

def handle_packet(pkt):
    global NEXT_H
    t = pkt[0]
    rid = struct.unpack(">I", pkt[1:5])[0]
    if t == 1:  # INIT
        send(bytes([2]) + pack_u32(3))
        return
    if t == 16:  # REALPATH
        p, _ = unpack_str(pkt, 5)
        path = norm(p.decode())
        if path not in FILES:
            status(rid, 2); return
        body = bytes([104]) + pack_u32(rid) + pack_u32(1)
        body += pack_str(path) + pack_str(path) + attrs(FILES[path] is None, 0)
        send(body); return
    if t == 17 or t == 7:  # STAT / LSTAT
        p, _ = unpack_str(pkt, 5)
        path = norm(p.decode())
        if path not in FILES:
            status(rid, 2); return
        val = FILES[path]
        send(bytes([105]) + pack_u32(rid) + attrs(val is None, 0 if val is None else len(val)))
        return
    if t == 11:  # OPENDIR
        p, _ = unpack_str(pkt, 5)
        path = norm(p.decode())
        if path not in FILES or FILES[path] is not None:
            status(rid, 2); return
        names = []
        prefix = path if path.endswith("/") else path + "/"
        for k in FILES:
            if k != path and k.startswith(prefix):
                rest = k[len(prefix):]
                if "/" not in rest:
                    names.append(rest)
        h = ("h%d" % NEXT_H).encode(); NEXT_H += 1
        HANDLES[h] = ["dir", prefix, names]
        send(bytes([102]) + pack_u32(rid) + pack_str(h)); return
    if t == 12:  # READDIR
        h, _ = unpack_str(pkt, 5)
        ent = HANDLES.get(h)
        if not ent or ent[0] != "dir":
            status(rid, 2); return
        names = ent[2]
        if not names:
            status(rid, 1); return
        prefix = ent[1]
        body = bytes([104]) + pack_u32(rid) + pack_u32(len(names))
        for name in names:
            full = norm(prefix + name)
            val = FILES.get(full, b"")
            isdir = val is None
            body += pack_str(name) + pack_str(("d " if isdir else "- ") + name)
            body += attrs(isdir, 0 if isdir else len(val))
        ent[2].clear()
        send(body); return
    if t == 3:  # OPEN
        p, off = unpack_str(pkt, 5)
        path = norm(p.decode())
        pflags = struct.unpack(">I", pkt[off:off+4])[0]
        if path not in FILES:
            if pflags & 8:
                FILES[path] = b""
            else:
                status(rid, 2); return
        if FILES[path] is None:
            status(rid, 4); return
        h = ("h%d" % NEXT_H).encode(); NEXT_H += 1
        HANDLES[h] = ["file", path]
        send(bytes([102]) + pack_u32(rid) + pack_str(h)); return
    if t == 5:  # READ
        h, off = unpack_str(pkt, 5)
        offset = struct.unpack(">Q", pkt[off:off+8])[0]
        want = struct.unpack(">I", pkt[off+8:off+12])[0]
        ent = HANDLES.get(h)
        if not ent or ent[0] != "file":
            status(rid, 2); return
        data = FILES.get(ent[1], b"")
        if offset >= len(data):
            status(rid, 1); return
        chunk = data[offset:offset+want]
        send(bytes([103]) + pack_u32(rid) + pack_str(chunk)); return
    if t == 6:  # WRITE
        h, off = unpack_str(pkt, 5)
        offset = struct.unpack(">Q", pkt[off:off+8])[0]
        data, _ = unpack_str(pkt, off+8)
        ent = HANDLES.get(h)
        if not ent or ent[0] != "file":
            status(rid, 2); return
        cur = bytearray(FILES.get(ent[1], b""))
        if len(cur) < offset: cur += b"\x00" * (offset - len(cur))
        cur[offset:offset+len(data)] = data
        FILES[ent[1]] = bytes(cur)
        status(rid, 0); return
    if t == 4:  # CLOSE
        h, _ = unpack_str(pkt, 5)
        HANDLES.pop(h, None)
        status(rid, 0); return
    if t == 14:  # MKDIR
        p, _ = unpack_str(pkt, 5)
        path = norm(p.decode())
        if path in FILES:
            status(rid, 4)
        else:
            FILES[path] = None
            status(rid, 0)
        return
    if t == 13:  # REMOVE
        p, _ = unpack_str(pkt, 5)
        path = norm(p.decode())
        if path in FILES and FILES[path] is not None:
            del FILES[path]; status(rid, 0)
        else:
            status(rid, 2)
        return
    if t == 18:  # RENAME
        old, off = unpack_str(pkt, 5)
        new, _ = unpack_str(pkt, off)
        op, np = norm(old.decode()), norm(new.decode())
        if op not in FILES or FILES[op] is None:
            status(rid, 2); return
        FILES[np] = FILES.pop(op)
        status(rid, 0); return
    status(rid, 8)

while True:
    head = read_exact(4)
    if head is None: break
    n = struct.unpack(">I", head)[0]
    pkt = read_exact(n)
    if pkt is None: break
    handle_packet(pkt)
