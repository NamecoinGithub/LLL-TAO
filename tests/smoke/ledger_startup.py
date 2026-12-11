#!/usr/bin/env python3
"""Verify that startup does not repair or replay journals over damaged LLD state."""

import subprocess
import sys
import tempfile
from pathlib import Path


CONSENSUS = ("_CONTRACT", "_REGISTER", "_LEDGER", "_TRUST", "_LEGACY")
FIRST_SECTOR = Path("datachain/_block.00000")
KEY_INDEX = Path("keychain/_hashmap.index")


def startup(binary, data, expected, message):
    child = subprocess.run(
        [binary, f"-datadir={data}", "-testnet=1", "-regtest=1", "-channelstats=1"],
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=60,
    )
    if child.returncode != expected or message not in child.stdout:
        raise RuntimeError(f"Expected exit {expected} and {message!r}, got {child.returncode}:\n{child.stdout}")


def check(condition, message):
    if not condition:
        raise RuntimeError(message)


def main(binary):
    with tempfile.TemporaryDirectory(prefix="nexus-ledger-startup-") as directory:
        data = Path(directory)
        startup(binary, data, 0, "loaded best block height=0")
        chain = data / "testnet"
        ledger = chain / "_LEDGER"
        genesis = (ledger / FIRST_SECTOR).read_bytes()
        check(genesis, "Fresh startup did not persist genesis")

        # A complete journal with no writes, encoded as a CompactSize string.
        journal = b"\x06commit"
        for name in CONSENSUS:
            (chain / name / "journal.dat").write_bytes(journal)

        register_sector = chain / "_REGISTER" / FIRST_SECTOR
        later = register_sector.with_name("_block.00001")
        register_sector.rename(later)
        for damage in ("datachain gap", "missing keychain index"):
            index = chain / "_REGISTER" / KEY_INDEX
            saved_index = index.with_suffix(".backup")
            if damage == "missing keychain index":
                later.rename(register_sector)
                index.rename(saved_index)

            startup(binary, data, 1, "journals were not replayed")
            for name in CONSENSUS:
                check((chain / name / "journal.dat").read_bytes() == journal,
                      f"{damage}: startup changed the {name} journal")
            if damage == "missing keychain index":
                check(not index.exists(), "Startup replaced the missing index")
                saved_index.rename(index)
            else:
                check(not register_sector.exists(), "Startup replaced the missing first sector")

        # A non-ledger open failure must still stop startup without journals.
        for name in CONSENSUS:
            (chain / name / "journal.dat").unlink()
        index.rename(saved_index)
        startup(binary, data, 1, "journals were not replayed")
        check(not index.exists(), "Startup replaced the missing index without journals")
        saved_index.rename(index)

        ledger.rename(chain / "_LEDGER.backup")
        for name in CONSENSUS:
            if name == "_LEDGER":
                continue
            sector = chain / name / FIRST_SECTOR
            check(sector.stat().st_size == 0, f"Unexpected data in clean {name} fixture")
            sector.write_bytes(genesis)
            startup(binary, data, 1, "failed to read genesis from an existing chain database")
            check((ledger / FIRST_SECTOR).stat().st_size == 0,
                  f"Startup recreated genesis alongside surviving {name} data")
            sector.write_bytes(b"")


if __name__ == "__main__":
    main(str(Path(sys.argv[1]).resolve()))
