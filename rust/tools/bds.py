"""Generate a vanilla world with the official BDS and export protocol 2259 chunks."""
import argparse
import json
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile
import zlib

from registries import Nbt, REVISION, signed


def block(fields):
    name = Nbt(fields[b"name"], True).text()
    states = tuple(sorted(Nbt(fields[b"states"], True).compound()))
    return name, states


def registry(data):
    binary = subprocess.check_output(["git", "-C", data, "show", REVISION + ":canonical_block_states.nbt"])
    r = Nbt(binary, True)
    ids = {}
    while r.tell() < len(binary):
        key = block(r.root())
        if key in ids:
            raise ValueError(f"duplicate canonical state {key}")
        ids[key] = len(ids)
    return ids


def palette(r, ids=None):
    header = r.take(1)[0]
    if header == 255 and ids is None:
        return b"\xff"
    bits = header >> 1
    if (ids is not None and header & 1) or bits not in (0, 1, 2, 3, 4, 5, 6, 8, 16):
        raise ValueError(f"invalid palette header {header}")
    result = bytearray([header | 1])
    count = 1
    if bits:
        per = 32 // bits
        result += r.take(4 * ((4096 + per - 1) // per))
        count = r.number()
        if not 0 < count <= min(4096, 1 << bits):
            raise ValueError(f"invalid palette size {count}")
        result += signed(count)
    for _ in range(count):
        value = r.number() if ids is None else ids[block(r.root())]
        result += signed(value)
    return result


def subchunk(raw, sy, ids):
    if raw is None:
        return b"\x08\x00"
    r = Nbt(raw)
    version, layers = r.take(2)
    if version not in (8, 9) or layers > 2 or (version == 9 and r.take(1)[0] != sy % 256):
        raise ValueError(f"unsupported subchunk at y={sy}")
    result = bytes([8, layers]) + b"".join(palette(r, ids) for _ in range(layers))
    if r.read():
        raise ValueError("trailing block data")
    return result


def convert(records, ids):
    result = bytearray()
    for sy in range(-4, 20):
        result += subchunk(records.get(bytes([47, sy % 256])), sy, ids)
    r = Nbt(records[b"+"])
    r.take(512)  # height map
    for _ in range(24):
        result += palette(r)
    if r.read():
        raise ValueError("trailing biomes")

    tiles = Nbt(records.get(b"1", b""))
    while tiles.tell() < len(tiles.getbuffer()):
        if tiles.take(3) != b"\x0a\0\0":
            raise ValueError("invalid block entity")
        tile = tiles.payload(10)
        fields = dict((key, value) for _, key, value in Nbt(tile, True).compound())
        xyz = [Nbt(fields[key], True).number() for key in (b"x", b"y", b"z")]
        result += struct.pack("<iiiI", *xyz, len(tile) + 2) + b"\x0a\0" + tile
    return result


def metadata(level):
    fields = Nbt((level / "level.dat").read_bytes()[8:]).root()
    def number(key):
        return Nbt(fields[key], True).number()
    if number(b"NetworkVersion") != 2259:
        raise ValueError("expected BDS protocol 2259")
    return number(b"RandomSeed"), [number(b"Spawn" + axis) for axis in (b"X", b"Y", b"Z")]


def chunks(level, exporter):
    with tempfile.TemporaryDirectory() as temp:
        shutil.copytree(level / "db", Path(temp) / "snapshot")
        with subprocess.Popen([exporter], cwd=temp, stdout=subprocess.PIPE) as process:
            last = None
            while size := process.stdout.read(1):
                key = process.stdout.read(size[0])
                coord = struct.unpack("<ii", key[:8])
                if coord != last:
                    if last is not None:
                        yield last, records
                    last, records = coord, {}
                length, = struct.unpack("<I", process.stdout.read(4))
                records[key[8:]] = process.stdout.read(length)
            if process.wait():
                raise RuntimeError("LevelDB export failed")
            if last is not None:
                yield last, records


def generate(bds, work, seed, radius, wait, center=None):
    # Never edit the operator's server.properties, allowlist, packs or worlds.
    import time
    import queue
    import threading
    for name in ("bedrock_server", "behavior_packs", "resource_packs", "definitions", "data"):
        (work / name).symlink_to((bds / name).resolve(strict=True))
    (work / "server.properties").write_text(
        f"level-name=source\nlevel-seed={seed}\nallow-cheats=true\n"
        "online-mode=false\nallow-list=false\nenable-lan-visibility=false\n"
        "server-ip=127.0.0.1\nserver-port=49279\nmax-players=1\n")
    for file in ("allowlist.json", "permissions.json"):
        (work / file).write_text("[]")
    source = work / "worlds/source"
    lines = queue.Queue()

    def drain():
        for line in proc.stdout:
            lines.put(line.rstrip())
        lines.put(None)

    def command(text):
        print(text, file=proc.stdin, flush=True)

    def expect(message, timeout=60):
        deadline = time.monotonic() + timeout
        while True:
            try:
                line = lines.get(timeout=max(0, deadline - time.monotonic()))
            except queue.Empty:
                raise RuntimeError(f"BDS timeout waiting for {message}") from None
            if line is None or " ERROR]" in line:
                raise RuntimeError(f"BDS failed waiting for {message}: {line}")
            if message in line:
                return line

    with subprocess.Popen(["./bedrock_server"], cwd=work, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True) as proc:
        threading.Thread(target=drain, daemon=True).start()
        try:
            if not expect("Version: ").endswith("Version: 1.26.70.3"):
                raise ValueError("expected BDS Linux 1.26.70.3")
            expect("Server started.")
            actual, spawn = metadata(source)
            if actual != seed:
                raise ValueError(f"BDS selected another seed: {actual}")
            x, _, z = spawn
            cx, cz = center or (x // 16, z // 16)
            for a in range(cx-radius, cx+radius+1, 10):
                for b in range(cz-radius, cz+radius+1, 10):
                    u, v = min(a+9, cx+radius), min(b+9, cz+radius)
                    print(f"BDS chunks ({a},{b}) to ({u},{v})", flush=True)
                    command(f"tickingarea add {a*16} 0 {b*16} {u*16+15} 0 {v*16+15} ax true")
                    expect("Added ticking area")
                    time.sleep(wait)
                    # BDS can discard pristine chunks. Touch only empty sky in
                    # this temporary world, then restore it before shutdown.
                    for i in range(a, u+1):
                        for j in range(b, v+1):
                            pos = f"{i*16} 319 {j*16}"
                            command(f"execute if block {pos} air run setblock {pos} barrier")
                            command(f"execute if block {pos} barrier run setblock {pos} air")
                            expect("Block placed", 15)
                            expect("Block placed", 15)
                    command("tickingarea remove ax")
                    expect("Removed ticking area")
            command("stop")
            expect("Quit correctly", 120)
            if proc.wait(timeout=20):
                raise RuntimeError("BDS exited unsuccessfully")
        finally:
            if proc.poll() is None:
                proc.kill()
    return source


def export(level, exporter, ids, radius, output, center=None):
    import hashlib
    seed, (x, _, z) = metadata(level)
    cx, cz = center or (x // 16, z // 16)
    coords = {(i, j) for i in range(cx-radius, cx+radius+1)
              for j in range(cz-radius, cz+radius+1)}
    files = {}
    for coord, records in chunks(level, exporter):
        if coord not in coords or records.get(b"6") != struct.pack("<I", 2):
            continue
        if b"+" not in records or b"/\xfc" not in records:
            continue
        raw = convert(records, ids)
        path = f"{coord[0]}.{coord[1]}.z"
        compressed = zlib.compress(raw)
        files[path] = hashlib.sha256(compressed).hexdigest()
        (output / path).write_bytes(compressed)
        coords.remove(coord)
    if coords:
        raise RuntimeError(f"{len(coords)} incomplete chunks. Try increasing --wait.")
    manifest = dict(format="bds-1.26.70.3-v1", seed=seed, spawn=[x, z], radius=radius, files=files)
    if center:
        manifest["center"] = center
    (output / "manifest.json").write_text(json.dumps(manifest, sort_keys=True))
    print(f"Exported {len(files)} Overworld chunks, seed {seed}, spawn X/Z {x}/{z}")


def watch(args, ids, exporter):
    """Process region requests in order. Publish only complete directories."""
    import re
    import time
    root = args.output
    manifest = json.loads((root / "manifest.json").read_text())
    if manifest["seed"] != args.seed or manifest["format"] != "bds-1.26.70.3-v1":
        raise ValueError("wrong BDS world")
    requests = root / "requests"
    regions = root / "regions"
    regions.mkdir(exist_ok=True)
    requests.mkdir(exist_ok=True)
    print("Waiting for Axolotl-Rs chunk requests", flush=True)
    while True:
        pending = [p for p in requests.iterdir() if re.fullmatch(r"-?[0-9]{1,7}\.-?[0-9]{1,7}", p.name)]
        if not pending:
            time.sleep(0.5)
            continue
        request = min(pending, key=lambda p: p.stat().st_mtime_ns)
        center = tuple(map(int, request.name.split(".")))
        destination = regions / request.name
        if not destination.exists():
            with tempfile.TemporaryDirectory(dir=root) as temp:
                work = Path(temp)
                source = generate(args.bds, work, args.seed, 4, args.wait, center)
                out = work / "export"
                out.mkdir()
                export(source, exporter, ids, 4, out, center)
                out.rename(destination)
        request.unlink()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bds", type=Path)
    parser.add_argument("bedrock_data", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--seed", required=True, type=int)
    parser.add_argument("--radius", default=4, type=int)
    parser.add_argument("--wait", default=12, type=int, help="load seconds per ticking area")
    parser.add_argument("--exporter", type=Path, default=Path("target/debug/examples/bds_export"))
    parser.add_argument("--watch", action="store_true", help="serve new regions for an existing output")
    args = parser.parse_args()
    if not __debug__:
        parser.error("NBT validation requires Python without -O")
    if args.wait < 1:
        parser.error("--wait must be positive")
    if not 2 <= args.radius <= 32 or (args.output.exists() and not args.watch) or not -(2**63) <= args.seed < 2**63:
        parser.error("use a new path, a signed 64-bit seed and radius 2..32")
    exporter = args.exporter.resolve(strict=True)
    ids = registry(args.bedrock_data)
    if args.watch:
        return watch(args, ids, exporter)
    with tempfile.TemporaryDirectory(dir=args.output.parent) as temp:
        work = Path(temp)
        source = generate(args.bds, work, args.seed, args.radius, args.wait)
        out = work / "export"
        out.mkdir()
        export(source, exporter, ids, args.radius, out)
        out.rename(args.output)


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        raise SystemExit(130)
