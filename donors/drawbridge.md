# Drawbridge

- URL: https://www.microsoft.com/en-us/research/project/drawbridge
- License: research papers; no public code license
- Status: docs_only
- Mapping: membrane isolation pattern; heart stays a real VM, not a library OS
- Blocker: concluded research prototype; nothing to take but the pattern
- Pieces: picoprocess isolation container, library OS (NTUM + Win32 as libraries), closed downcall ABI, threads/VM/IO streams
- Jobs: isolation boundary shape for membrane, narrow door ABI discipline
