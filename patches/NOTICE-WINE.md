# Wine license notice

RustyTree distributes modifications to Wine as patch files in this
directory. Wine is free software licensed under the GNU Lesser General
Public License, version 2.1 or later (LGPL-2.1-or-later). The full
license text is in `../LICENSES/LGPL-2.1.txt`. Wine copyright is held
by the Wine authors; see the upstream source for per-file notices,
which these patches do not remove.

## Patches and corresponding source

- `wine-12.0-rc2-nkom.patch` — modifications to Wine 12.0-rc2
  (https://www.winehq.org / https://github.com/wine-mirror/wine),
  made 2026-12-18/19. Touched files: `dlls/combase/roapi.c`
  (minimal MRT `Windows.ApplicationModel.Resources.Core.ResourceManager`
  activation), `dlls/msi/custom.c`, `dlls/ntdll/Makefile.in`,
  `dlls/ntdll/unix/file.c`, `dlls/ntdll/unix/registry.c`,
  `dlls/ntdll/unix/security.c`, `dlls/ntdll/unix/sync.c`,
  `dlls/setupapi/queue.c`, `dlls/shell32/shell32_main.c`,
  `include/wine/server_protocol.h`, `programs/powershell/main.c`
  (real Win32_Process path check/kill semantics for electron-builder
  NSIS installer scripts; stub previously returned success
  unconditionally), `server/Makefile.in`, `server/protocol.def`,
  `server/request_handlers.h`, `server/request_trace.h`,
  `server/token.c`, `programs/explorer/{explorer.rc,resource.h,
  systray.c,resources/rustytree.ico}` (RustyTree logo on the shell
  Start button instead of the Wine/winlogo icon; branding only,
  Wine copyright/credit and per-file notices unchanged).
- `wine-10.16-arm.patch` — modifications to Wine 10.16, made
  2026-12-18. Historical; superseded by the 12.0-rc2 patch.

The corresponding source for any Wine binary built with these patches
is the unmodified upstream Wine release named above plus the patch
file in this directory. Both are available from this repository and
from WineHQ. No Wine binary is distributed from this repository.

## Licensing of the modifications

The modifications in these patches, including the combase MRT code,
are licensed under LGPL-2.1-or-later, the same terms as Wine itself.
When combined with the rest of RustyTree (GPL-3.0, see `../LICENSE`),
the combined work is distributed under GPL-3.0, which
LGPL-2.1-or-later permits.

## Linking

The 12.0-rc2 patch statically links `librustytree_nk_om.a` (built from
`../nk-om/`, source in this repository) into ntdll's unix side.
Recipients can rebuild and relink: build nk-om from source here,
apply the patch to upstream Wine 12.0-rc2, and build Wine. The patch
contains absolute paths from the original build machine
(`/home/hatch/workspace/rustytree-gh/...`); adjust them to your
checkout location before building.
