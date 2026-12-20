# Journal replay failure after an interruption

If startup reports `journal replay failed; preserving journals and stopping
startup`, the node could not apply a complete set of transaction journals.
`incomplete transaction journals` means only part of the expected set could be
read. The node stops rather than discard those journals and continue with
potentially inconsistent databases. A connection error in the Interface alone
does not prove that either occurred.

Stop Core and make a private copy of its entire data directory, including all
database directories and `journal.dat` files, before another recovery attempt.
Do not delete journals or mix database files from different copies. Preserve
`nexus.conf` privately; it can contain credentials. Current signature-chain
accounts do not use `wallet.dat`: keep their username, password, PIN, and any
configured recovery phrase securely backed up separately.

Consult a maintainer with the node version and the first relevant, redacted
startup errors. Never share credentials, recovery phrases, or unredacted
configuration. Full resynchronization may be needed, but a replay failure
does not identify the safest recovery method by itself.

This safeguard handles errors returned while applying complete journals and
incomplete sets where a journal was opened for recovery. It does not make the
storage layer power-loss atomic, repair failed journals, or detect every
unreadable journal or disk-durability scenario.
