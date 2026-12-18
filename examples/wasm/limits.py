# SPDX-License-Identifier: MIT
"""Check the core guest under an example memory and fuel budget (optional Wasmtime host)."""

import argparse
from pathlib import Path

import wasmtime

MEMORY = 32 * 1024 * 1024
FUEL = 1_000_000_000


def render(engine, module, name):
    with wasmtime.Store(engine) as store:
        store.set_limits(memory_size=MEMORY)
        store.set_fuel(FUEL)
        guest = wasmtime.Instance(store, module, []).exports(store)
        memory = guest["memory"]
        data = name.encode("utf-8")
        address = guest["reserve_name"](store, len(data))
        if not address:
            raise ValueError("Name length rejected")
        memory.write(store, data, address)
        length = guest["render_badge"](store)
        start = guest["result_ptr"](store)
        result = bytes(memory.read(store, start, start + abs(length)))
        if length <= 0:
            raise ValueError(result.decode("utf-8"))
        print(f"{name}: {memory.data_len(store)} bytes of linear memory, "
              f"{FUEL - store.get_fuel()} fuel, {length} PDF bytes")
        return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("wasm", type=Path)
    parser.add_argument("checks", type=Path, help="Native output directory from the verify example")
    args = parser.parse_args()
    config = wasmtime.Config()
    config.consume_fuel = True
    engine = wasmtime.Engine(config)
    module = wasmtime.Module.from_file(engine, str(args.wasm))
    if module.imports:
        raise RuntimeError("Unexpected host import")
    for filename, name in [("first.pdf", "Mira Chen"), ("second.pdf", "Zoë García")]:
        pdf = render(engine, module, name)
        if not pdf.startswith(b"%PDF-") or pdf != (args.checks / filename).read_bytes():
            raise RuntimeError(f"Native and guest PDFs differ for {filename}")


if __name__ == "__main__":
    main()
