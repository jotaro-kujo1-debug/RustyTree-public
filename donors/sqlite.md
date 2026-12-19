# SQLite

- URL: https://sqlite.org
- License: public domain (verified via search 2026-12-13)
- Status: pattern_only
- Mapping: already the chosen shape: SQLite WAL synchronous=FULL inbox/outbox, transition-before-side-effect; stdlib sqlite3, no donor code
- Blocker: single writer; WAL same-host only, not network FS
- Pieces: embedded single-file ACID DB, WAL mode readers-dont-block-writer, synchronous=FULL durability, checkpointing, busy_timeout single-writer
- Jobs: durable orchestration store
