#!/usr/bin/env python3
"""Verify that startup does not repair or replay journals over damaged LLD state."""

import struct
import subprocess
import sys
import tempfile
from pathlib import Path


CONSENSUS = ("_CONTRACT", "_REGISTER", "_LEDGER", "_TRUST", "_LEGACY")
FIRST_SECTOR = Path("datachain/_block.00000")
KEY_INDEX = Path("keychain/_hashmap.index")


def set_first_bucket(index, count):
    with index.open("r+b") as output:
        output.write(count.to_bytes(2, sys.byteorder))


def startup(binary, data, expected, message, extra_args=()):
    child = subprocess.run(
        [binary, f"-datadir={data}", "-testnet=1", "-regtest=1", "-channelstats=1", *extra_args],
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=60,
    )
    if child.returncode != expected or message not in child.stdout:
        raise RuntimeError(f"Expected exit {expected} and {message!r}, got {child.returncode}:\n{child.stdout}")
    return child.stdout


def check(condition, message):
    if not condition:
        raise RuntimeError(message)


def check_journal_recovery(binary, client=False):
    with tempfile.TemporaryDirectory(prefix="nexus-journal-recovery-") as directory:
        data = Path(directory)
        args = ("-client=1",) if client else ()
        databases = ("_CONTRACT", "_REGISTER", "_CLIENT", "_API") if client else CONSENSUS
        startup(binary, data, 0, "loaded best block height=0", args)
        chain = data / "testnet" / "client" if client else data / "testnet"
        # A complete journal with no writes, encoded as a CompactSize string.
        journal = b"\x06commit"
        for name in databases:
            (chain / name / "journal.dat").write_bytes(journal)

        startup(binary, data, 0, "loaded best block height=0", args)
        for name in databases:
            check((chain / name / "journal.dat").read_bytes() == b"",
                  f"successful replay did not release the {name} journal")

        # A partial checkpoint set or a journal without a commit is ambiguous.
        for partial in (journal, b"\x05erase\x01x"):
            (chain / "_REGISTER" / "journal.dat").write_bytes(partial)
            startup(binary, data, 1, "incomplete transaction journals; preserving journals", args)
            for name in databases:
                expected = partial if name == "_REGISTER" else b""
                check((chain / name / "journal.dat").read_bytes() == expected,
                      f"incomplete replay changed the {name} journal")

        for name in databases:
            (chain / name / "journal.dat").write_bytes(journal)

        # Create, then erase a real key. Restoring the checkpoint files models
        # interruption after the erase reached disk but before journal release.
        (chain / "_REGISTER" / "journal.dat").write_bytes(b"\x03key\x01x\x06commit")
        startup(binary, data, 0, "loaded best block height=0", args)
        failed_journal = b"\x05erase\x01x\x06commit"
        (chain / "_REGISTER" / "journal.dat").write_bytes(failed_journal)
        for name in databases:
            if name != "_REGISTER":
                (chain / name / "journal.dat").write_bytes(journal)
        startup(binary, data, 0, "loaded best block height=0", args)
        for name in databases:
            expected = failed_journal if name == "_REGISTER" else journal
            (chain / name / "journal.dat").write_bytes(expected)

        # Replay must not discard any journals when the erase is repeated.
        for _ in range(2):
            startup(binary, data, 1, "Register journal replay failed; preserving journals", args)
            for name in databases:
                expected = failed_journal if name == "_REGISTER" else journal
                check((chain / name / "journal.dat").read_bytes() == expected,
                      f"failed replay changed the {name} journal")


def main(binary):
    check_journal_recovery(binary)
    check_journal_recovery(binary, client=True)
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
        index = chain / "_REGISTER" / KEY_INDEX
        saved_index = index.with_suffix(".backup")
        later = register_sector.with_name("_block.00001")
        register_sector.rename(later)
        for damage in ("datachain gap", "missing keychain index"):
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

        for damage in ("missing later keychain shard", "missing entire keychain", "empty keychain"):
            register_sector.write_bytes(genesis)
            set_first_bucket(index, {
                "missing later keychain shard": 2,
                "missing entire keychain": 1,
                "empty keychain": 0,
            }[damage])
            keychain = index.parent
            saved_keychain = keychain.with_name("keychain.backup")
            later_shard = keychain / "_hashmap.00001"
            if damage == "missing entire keychain":
                keychain.rename(saved_keychain)

            startup(binary, data, 1, "journals were not replayed")
            for name in CONSENSUS:
                check((chain / name / "journal.dat").read_bytes() == journal,
                      f"{damage}: startup changed the {name} journal")
            check(register_sector.read_bytes() == genesis, f"{damage}: startup changed surviving sector data")
            if damage == "missing entire keychain":
                check(not keychain.exists(), "Startup recreated the missing keychain")
                saved_keychain.rename(keychain)
            elif damage == "missing later keychain shard":
                check(not later_shard.exists(), "Startup recreated the missing keychain shard")

            set_first_bucket(index, 0)
            register_sector.write_bytes(b"")

        # A READY data key survived while the first register sector lost its bytes.
        # The keychain slot contains a 13-byte SectorKey header and 32 key bytes.
        shard = index.parent / "_hashmap.00000"
        slot = struct.pack("=BHHII", 1, 1, 0, len(genesis), 0) + b"x" + bytes(31)
        with shard.open("r+b") as output:
            output.write(slot)
        set_first_bucket(index, 1)
        log = startup(binary, data, 1, "journals were not replayed")
        check("references data outside sector 0" in log, "Startup did not report the broken sector reference")
        for name in CONSENSUS:
            check((chain / name / "journal.dat").read_bytes() == journal,
                  f"truncated register sector: startup changed the {name} journal")
        check(register_sector.stat().st_size == 0, "Startup changed the truncated register sector")
        with shard.open("r+b") as output:
            check(output.read(len(slot)) == slot, "Startup changed the surviving key")
            output.seek(0)
            output.write(bytes(len(slot)))
        set_first_bucket(index, 0)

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
            index = chain / name / KEY_INDEX
            check(sector.stat().st_size == 0, f"Unexpected data in clean {name} fixture")
            sector.write_bytes(genesis)
            set_first_bucket(index, 1)
            startup(binary, data, 1, "failed to read genesis from an existing chain database")
            check((ledger / FIRST_SECTOR).stat().st_size == 0,
                  f"Startup recreated genesis alongside surviving {name} data")
            sector.write_bytes(b"")
            set_first_bucket(index, 0)


if __name__ == "__main__":
    main(str(Path(sys.argv[1]).resolve()))
