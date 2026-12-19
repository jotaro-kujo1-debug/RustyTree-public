# Wine

- URL: https://github.com/wine-mirror/wine
- License: LGPL-2.1-or-later
- Status: derivative_separate
- Mapping: membrane
- Blocker: fork stays LGPL and separate from private core
- Pieces: PE loader, Win32 API libraries, wineserver, prefix/registry shape
- Jobs: load genuine DLLs in main shell, answer Win32 doors membrane-side
