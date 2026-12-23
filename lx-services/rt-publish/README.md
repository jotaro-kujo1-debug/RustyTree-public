# rt-publish — RAS-pattern publishing catalog (membrane)

Own code, pattern only. Parallels RAS publishes applications from a
catalog: executable path, arguments, working folder, icon, file-type
associations, with a guest agent launching on the session host and a
broker/gateway in front. On loopback for one end user the broker,
gateway, farm, and load balancer collapse; what survives is the
catalog, the host-side resolver, and the guest-agent validator. That
surviving piece is what this membrane builds. No donor code, no
Parallels product.

## Shape

Catalog entry: name, guest exe absolute path, exact args (`{file}`
substituted), working folder, icon reference, extensions + MIME,
placement (`local` / `guest` / `demand`, the Cloudpaging placement
decision per app), window mode (`rail` native guest window / `mono`
host-side rendering), priority, enabled flag.

Host side:

- Menu entries: enabled only, sorted by name (shell menu source).
- Name search: case-insensitive substring, enabled only.
- Double-click resolve: file extension to highest-priority enabled
  entry claiming it. Duplicate-extension conflicts resolve by
  priority, name breaks ties. Unknown extension refused; extension
  claimed only by a disabled entry refused as disabled.

Guest-agent side, validated before any launch plan is emitted:

- Exe must be absolute drive path under the guest root `C:\`.
- Relative paths, UNC paths, `..`/`.` traversal, empty segments,
  control characters, non-`.exe`, paths outside the root, and exes
  not on the enabled-catalog allowlist are all refused with exact
  reasons.

Launch plan: exact argv (`argv[0]` = exe), working folder, icon,
placement, window mode. Never a shell string, no eval, no PATH search.

## Run

`./build.sh` — artifacts under `~/workspace/.rt-publish`, never in repo.

## Limits, exact

Membrane catalog and records only. No real guest, no RAIL session, no
Mono window, no PC. Catalog is embedded text, not yet the shell menu
source or the seat guest agent. Not fully built, no driver ready.

Next: catalog as the shell menu/association source, same resolver over
seat TCP to the real guest agent (exact PC/VM yes first), placement
driven into rt-slice fragment policy.
