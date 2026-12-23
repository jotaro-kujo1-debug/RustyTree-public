# Error meanings and PC test order — plain words

## How to read a status code

Every answer from the seat (the Linux program holding the real
answers) carries a status code: a number saying how it went.
`0` means it worked. `258` means "not yet, ask again" and is a
normal answer, not an error. Codes starting `0xC000` are Windows'
own error numbering (NTSTATUS — the status numbers the Windows
kernel uses). We use Windows' real numbers so Windows programs
understand the refusal exactly.

The rule behind all of them: **fail closed.** Unknown or wrong
gets a plain "no." Nothing guesses, nothing fakes success.

## The codes you may actually see

| Code | Name | Plain meaning | What to do |
|---|---|---|---|
| 0 | STATUS_OK | It worked. | Nothing. |
| 258 | WAIT_TIMEOUT | The signal has not fired yet, or a watched registry key has not changed yet. Normal. | Wait and ask again. If it never fires, the thing you are waiting for never happened — that is information, not a crash. |
| 0xC0000002 | STATUS_NOT_IMPLEMENTED | That question number is not built or not wired yet. | Check [SERVICE-MAP.md](SERVICE-MAP.md): live versus prototype. A prototype number refusing is correct behavior today. |
| 0xC0000008 | STATUS_INVALID_HANDLE | The handle (name tag for a window or open file) is wrong, already closed, or never existed. | The program asked about something that is gone. Note which program, paste the line back. |
| 0xC000000D | STATUS_INVALID_PARAMETER | The question itself was malformed: too big, cut short, bad path shape, empty where empty makes no sense. Oversize is refused whole, never silently trimmed. | Paste the exact line. This usually means a bug on the asking side, not your setup. |
| 0xC0000017 | STATUS_NO_MEMORY | A cap was hit (too many windows, classes, or messages). Caps exist so one runaway program cannot eat everything. | Note what was running. Restarting the seat clears it; tell us it happened. |
| 0xC0000022 | STATUS_ACCESS_DENIED | Refused on purpose: program not on the allow list, path outside your profile, wrong session, file service not configured, anti-cheat driver blocked by design. | Read the audit log line — it says which rule refused. If the rule is wrong, that is a decision to change, not a bug to work around silently. |
| 0xC0000023 | STATUS_BUFFER_TOO_SMALL | The answer or chunk did not fit the 240-byte ring slot, or an input queue is full. | Retry is safe for queues. Repeated on the same question means chunking is missing there — paste it back. |
| 0xC0000033 | STATUS_OBJECT_NAME_INVALID | A name broke Windows naming rules (too long, illegal characters). | Shorten or rename; paste the name if it looks legal to you. |
| 0xC0000034 | STATUS_NOT_FOUND / OBJECT_NAME_NOT_FOUND | The thing asked for does not exist: registry key, file, program to launch. | Check spelling and place. For create-process, the program must exist inside the one root folder. |
| 0xC0000035 | STATUS_OBJECT_NAME_COLLISION | Creating something whose name is already taken. | Pick another name, or open the existing one. |
| 0xC000003A | STATUS_OBJECT_PATH_NOT_FOUND | A folder along the path does not exist. | Check each folder in the path. |
| 0xC0000043 | STATUS_SHARING_VIOLATION | The file is open somewhere that did not agree to share it for this use (delete and rename need everyone to agree). | Close the program holding it, then retry. |
| 0xC000007F | STATUS_DISK_FULL | The disk really is full, or a size cap was hit. | Check free space first. Do not delete the Windows disk to make room — ask. |
| 0xC00000BA | STATUS_FILE_IS_A_DIRECTORY | Tried to open a folder as if it were a file. | Open a file inside it instead. |
| 0xC0000101 | STATUS_DIRECTORY_NOT_EMPTY | Tried to delete a folder that still has things in it. | Empty it first, deliberately. Nothing here deletes recursively behind your back. |
| 0xC0000103 | STATUS_NOT_A_DIRECTORY | A path treated a file as if it were a folder. | Check the path. |
| 0xC0000121 | STATUS_CANNOT_DELETE | The registry refused a delete (key still has subkeys, or it is the root). | Delete the contents first, or leave it. |
| 0xC000017C | STATUS_KEY_DELETED | The registry key was deleted while someone held it. | Reopen by name if it still should exist. |
| 0x8000001A | STATUS_NO_MORE_ENTRIES | Listing reached the end. Normal end-of-list answer. | Nothing. |
| (plain text) | "no ring" / bar_mapped=0 | The guest driver loaded but found no ring device. Expected in WinBoat, which does not add one. The driver is honest instead of faking answers. | Full answers need our pod, which provides the ring. Load-only proof still counts. |
| (plain text) | seat restart refused | You tried to restart the seat while the pod runs. Refused because it would fault the ring device under Windows. | Stop the pod first, then restart the seat. |
| (plain text) | fresh install refused | The guard (disk safety check) stopped an install over an existing disk. | This is the guard working. Fresh install needs you to type FRESH, and a backup runs first. |

## PC test order — safest first

Do these in order. Each step is safe to stop after. Paste or
screenshot whatever each step says, success or failure — failure
output is useful, not a problem. Nothing here binds anything but
`127.0.0.1` (this computer only).

1. **Existing install first, if you are using it.** If WinBoat is
   your current Windows: plug the USB passthrough device back into
   the same port and start WinBoat. That unblocks the install you
   already have before testing anything new.
2. **Pull the latest code.**

   ```bash
   cd ~/RustyTree && git pull
   ```

3. **Graphics probe (read-only).** Reads your card's real identity,
   writes nothing, changes nothing.

   ```bash
   bash lx-services/gpu-probe/gpu-probe.sh
   ```

   Paste the output back. Exit code 3 with a dummy note means no
   card was found — also useful, paste it anyway.
4. **Host launch status, then start.** Status changes nothing.
   Start brings the seat up first, checks the ring, then opens the
   pod page.

   ```bash
   bash guest-package/host-launch/launch.sh status
   ```

   ```bash
   bash guest-package/host-launch/launch.sh
   ```

   Or open `http://127.0.0.1:18766/` and press the button.
5. **Pod page check before start.** Open
   `http://127.0.0.1:18765/`, press **Check**. Read the disk state
   line out loud to yourself: it must match what you expect
   (installed disk present, or no disk yet). Only press **Start**
   when Check looks right. **Fresh install** only when you mean
   it, typing FRESH yourself; a backup runs first.
6. **Windows screen.** `http://127.0.0.1:8007/` shows the pretend
   PC's monitor. Windows booting there is the proof. A black
   screen with no boot text after a fair wait is a failure — paste
   the pod Logs from the pod page.
7. **Guest driver, first load.** Snapshot or back up the VM disk
   first if you can — this driver has never loaded in a real guest
   yet, and this step is that first test. Copy
   `guest-package/RustyTree-Guest.zip` into Windows, extract it.
   In an administrator prompt inside Windows:

   ```bat
   bcdedit /set testsigning on
   ```

   Reboot Windows. A Test Mode watermark in the corner is expected
   (test-signing means Windows accepts our unsigned driver; Secure
   Boot, the firmware signature check, must be off in the pod for
   it to take effect). Then right-click `install.cmd`, Run as
   administrator. Success is `STATE : 4 RUNNING`. Check any time
   with:

   ```bat
   sc query RustyTreeLX
   ```

   If Windows blue-screens: Safe Mode, run `uninstall.cmd`, or
   delete `C:\Windows\System32\drivers\RustyTreeLX.sys`. In
   WinBoat there is no ring device, so success there proves
   load/unload only, and "no ring" is the honest expected report.
   Full answers need our pod from step 5.
8. **Junctions, only with the pod share up.** Inside Windows run
   `junctions.cmd` from the extracted package. It points
   Documents/Desktop/Pictures/Music/Videos/Downloads/Saved Games
   at the one real profile. Nothing is deleted; old folders are
   renamed `*.pre-junction-<date>`. `junctions-undo.cmd` puts them
   back. If the share is not reachable it refuses cleanly — that
   refusal is correct, paste it.
9. **App buttons last.** Once Windows answers on the pod page, the
   Windows app buttons launch single apps as their own windows.
   Notepad typing live in its own window is the proof that counts.

## What "proven" means here

- **Membrane** — proven in the test container. Real code, real
  tests, numbers recorded. Not yet your PC.
- **PC-proven** — seen working on your machine: real window, real
  typing, non-black frame. Exit code 0 alone never counts.
- Anything in between gets said plainly as in between.
