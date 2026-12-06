"""usage: python3 imports.py <file.wasm>   print the module's imports, one per line"""
import sys


def leb(buf, i):
    result = shift = 0
    while True:
        b = buf[i]
        i += 1
        result |= (b & 0x7F) << shift
        if not b & 0x80:
            return result, i
        shift += 7


def name(buf, i):
    n, i = leb(buf, i)
    return buf[i:i + n].decode("utf-8", "replace"), i + n


def limits(buf, i):
    flags, i = leb(buf, i)
    _, i = leb(buf, i)
    if flags & 1:
        _, i = leb(buf, i)
    return i


def main(path):
    buf = open(path, "rb").read()
    if buf[:4] != b"\0asm":
        sys.exit("not a wasm binary")
    if buf[4:8] != b"\x01\x00\x00\x00":
        sys.exit("not a core module (a component?): version bytes %r" % buf[4:8])
    i = 8
    while i < len(buf):
        sec = buf[i]
        size, i = leb(buf, i + 1)
        if sec != 2:
            i += size
            continue
        count, j = leb(buf, i)
        for _ in range(count):
            mod, j = name(buf, j)
            field, j = name(buf, j)
            kind = buf[j]
            j += 1
            if kind == 0:      # function: type index
                _, j = leb(buf, j)
            elif kind == 1:    # table: reftype, limits
                j = limits(buf, j + 1)
            elif kind == 2:    # memory: limits
                j = limits(buf, j)
            elif kind == 3:    # global: valtype, mutability
                j += 2
            else:
                sys.exit("unknown import kind %d" % kind)
            print("%s %s" % (mod, field))
        return
    print("(no import section)")


if __name__ == "__main__":
    main(sys.argv[1])
