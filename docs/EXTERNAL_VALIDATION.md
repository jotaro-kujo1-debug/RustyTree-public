# External Validation Procedure

A documented, READ-ONLY procedure the user runs later on a Windows
PC/installation they are authorized to inspect. It generates a
SANITIZED report (hashes, versions, PE metadata, status outputs
only) that the user can share back manually. This procedure is how
stage-D evidence (tested against a genuine Windows reference) is
obtained without the RustyTree authors ever touching the user's
Windows installation.

> **Status:** The referenced `tools/Collect-RustyTreeReference.ps1` is
> not present in this checkout. The script-based steps are therefore
> not currently runnable; the manual alternative below remains available.

## Prohibitions (explicit)

This procedure:

- makes NO remote connections and performs NO uploads;
- requires NO privileged installs and NO elevation (sections the
  script cannot read are recorded as "unavailable");
- makes NO host security changes and NO persistent settings changes
  (the process-scoped execution-policy flag affects only the one
  PowerShell process that runs the script);
- performs NO destructive disk operations and NO writes to Windows
  directories (the single write is the report file, in a location
  the user chooses);
- collects NO binaries, NO product keys, NO passwords, NO
  credentials, NO usernames, NO machine names, NO SIDs, and NO
  personal data of any kind.

If any step below asks for something outside this list, STOP and do
not run it.

## What the report contains (and nothing else)

- OS version values (allowlist only): ProductName, EditionID,
  CurrentBuild, CurrentBuildNumber, DisplayVersion,
  InstallationType. NEVER ProductId, DigitalProductId,
  InstallTime, or any key-adjacent value.
- SHA-256 hashes of core System32 files (ntdll.dll, kernel32.dll,
  kernelbase.dll, user32.dll, gdi32.dll, advapi32.dll,
  ntoskrnl.exe) and of the SOFTWARE/SYSTEM hives — hashes only;
  file contents are never copied.
- PE version metadata (FileVersionInfo) for the same core files.
- License STATUS (LicenseStatus number + product name only).
  License status is WEAK evidence only (see
  `docs/VERIFICATION.md` §C1) and is labeled as such in the report.
- The Windows directory path and architecture, for identification.

## Steps

1. On the Windows PC, copy `tools/Collect-RustyTreeReference.ps1`
   from the RustyTree project to a folder of your choice (e.g.
   your Desktop). Read it first: it is short, commented, and
   contains no network, write (other than the report file), or
   credential commands. Do not run any other script.
2. Open an ordinary PowerShell prompt (NOT "Run as administrator").
3. Change to the folder holding the script:
   `cd "$HOME\Desktop"` (or wherever you put it).
4. Run:
   ```powershell
   powershell -ExecutionPolicy Bypass -File .\Collect-RustyTreeReference.ps1
   ```
   The `-ExecutionPolicy Bypass` flag applies to this one process
   only and changes nothing persistently. If PowerShell warns
   about the script, stop and re-read it before continuing.
5. The script writes `RustyTreeReferenceReport.json` in the
   current directory (or the path given with `-OutputPath`).
   Sections it could not read say `"status": "unavailable"` with a
   reason — that is expected on restricted systems and is NOT a
   failure.
6. Open the JSON file and inspect it. It must contain only hashes,
   version strings, PE metadata, and status outputs. If it
   contains anything else — a key, a username, a machine name, a
   SID — DO NOT SHARE IT; report that to the RustyTree authors
   instead.
7. Share the report back manually (paste it into chat, or attach
   the file). Nothing in this procedure sends anything anywhere
   on its own.

## Manual alternative (no script)

The same data, by hand, in an ordinary PowerShell prompt:

```powershell
Get-ItemProperty "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion" |
  Select-Object ProductName, EditionID, CurrentBuild, CurrentBuildNumber, DisplayVersion
Get-FileHash "$env:SystemRoot\System32\ntdll.dll" -Algorithm SHA256
Get-FileHash "$env:SystemRoot\System32\kernel32.dll" -Algorithm SHA256
Get-FileHash "$env:SystemRoot\System32\user32.dll" -Algorithm SHA256
[System.Diagnostics.FileVersionInfo]::GetVersionInfo("$env:SystemRoot\System32\ntdll.dll")
```

Do NOT run `slmgr` output capture (it prints partial keys) and do
NOT export registry hives (they contain key-adjacent data).

## Status of this procedure

NOT EXECUTED: no Windows/PowerShell environment was available to
the RustyTree authors, so the script has been reviewed but never
run. The first run happens on the user's own machine, by the user,
following the steps above. The script uses only long-established,
read-only cmdlets (`Get-ItemProperty`, `Get-CimInstance`,
`Get-FileHash`, `FileVersionInfo`, `ConvertTo-Json`) so it can be
reviewed line by line before running.

## How the report is used

The returned JSON feeds stage-D evidence: the reference adapter
(`docs/REFERENCE_ADAPTER.md`) compares its hashes/versions against
RustyTree's expected behavior, and the evidence ladder
(`docs/EVIDENCE_LADDER.md`) records which D cells the report
supports. A hash mismatch is evidence of difference, not of
malware (versions, architectures, editions, and servicing updates
differ legitimately). License status in the report never upgrades
any licensing outcome past UNVERIFIED.
