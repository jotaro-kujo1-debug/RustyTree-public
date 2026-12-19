# WinPodX file-share pattern — drive redirection, no daemon

Pattern only, graded 2026-12-14 from winpodx.org features/FAQ and the
kernalix7/winpodx repo README. No code copied. Mikal's standing rule
applies: WinPodX contributes its podman shape only — explicitly NOT its
guest HTTP agent / reverse-open listener daemon, and no background
pause dependency (pause/wake hangs his Ivy Bridge, apps stop
responding).

## What WinPodX actually does for files

- Home directory shared into the guest as `\\tsclient\home`, via RDP
  drive redirection: FreeRDP `+home-drive` for the whole home, or
  `/drive:home,<path>` for a scoped `pod.home_share`. USB/media the
  same way at `\\tsclient\media` (`/drive:media`), hot-plugged drives
  resolve as subfolders mid-session.
- File associations map a host path to its `\\tsclient` path and open
  in place. A second file for an already-running app is delivered
  into the live session instead of dropped.
- Reverse direction (guest `C:` on host) is SMB share + kio-fuse
  mount on KDE; edits save straight back.
- Reverse-open (Linux apps from inside Windows) is the part that
  needs their controlled listener — that is the daemon piece Mikal
  refused. It is not needed for file sharing itself.

## The pattern worth taking

File sharing rides the session channel that already exists. No extra
guest agent, no listener, no second authority over file state:

1. One scoped share root declared at session start (not whole-home by
   default), named once, path-mapped both ways:
   host path <-> guest path is a pure function of the share root.
2. Open-in-place: a launch arm carries the mapped path, never a copy.
   The file the Windows app edits is the host file.
3. Second-open delivery: if the app is already running, the mapped
   path is delivered to the live process; never silently dropped,
   never a second instance by accident.
4. Removable media as subfolders of one stable share name, so the
   guest-side shortcut resolves even when nothing is mounted.

## RustyTree translation

- Membrane side: the share root is a VFS path-translation rule in the
  membrane (Wine drive mapping is the existing mechanism), declared
  per launch binding (epoch/dep), not a daemon. Norns cache the
  mapping rule, never file contents or handles.
- NK side: same rule as a string/arm — NK is told the share root and
  the path-mapping function; file truth stays on the Linux nucleus.
  No guest HTTP agent, no reverse-open listener. If a Windows app
  asks to open a Linux app, that is an arm to the supervisor, which
  decides; silence is not consent.
- Guest `C:` reverse exposure (SMB+kio-fuse equivalent) is optional
  and later; if ever done it is a read-mostly view, never a second
  writable authority over the heart disk.
- Completion: opening a shared file is not finished when the path is
  delivered. Finished = app consumed it (window/title/pixels or exit
  status), per WINDOWS-EXECUTION-FINISHED-COMPLETION.md.

Grade: A- topology (session-channel drive redirection, open-in-place,
second-open delivery), F mechanism for RustyTree today (no live
share-root rule wired into strings yet; Wine drive mapping exists but
is not bound to launch epoch/dep). Not heart-backed evidence.
