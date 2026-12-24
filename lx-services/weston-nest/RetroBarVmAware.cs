// RetroBar VM-awareness patch shape (membrane, established=false).
// Mikal correction 2026-12-23 ~20:04 PST: remotewin reads windows
// out to Linux, displayed window stays Windows side, does not solve
// focus/activation. The program to change is RetroBar itself so
// RetroBar becomes aware of a VM outside it. Patching a Windows
// program (ManagedShell TasksService collection + click routing),
// not changing Windows. Bar owns both calls, Start focus first.
// Not compiled here (no dotnet in container), labelled exact.
// ManagedShell/RetroBar Apache-2.0 pattern credit, no donor code.
using System;
using System.Collections.Generic;

namespace RustyTree.RetroBarVmAware
{
    // One merged taskbar entry: guest hwnd:* or Linux linux:*.
    public sealed class VmWindowEntry
    {
        public string Id;       // "hwnd:1001" or "linux:<kwin-id>"
        public string Group;    // process image / resourceClass
        public string Title;
        public bool Focused;
        public bool IsLinux => Id.StartsWith("linux:");
    }

    public static class VmAwareTasks
    {
        // Inject Linux entries into the same collection RetroBar's
        // TaskList binds to (ManagedShell TasksService
        // ApplicationWindow collection). RetroBar renders them as
        // ordinary buttons; it now knows windows outside the VM.
        public static void MergeLinuxWindows(
            IList<VmWindowEntry> taskList,
            IEnumerable<VmWindowEntry> linuxWindows)
        {
            var seen = new HashSet<string>();
            foreach (var e in taskList) seen.Add(e.Id);
            foreach (var w in linuxWindows)
                if (seen.Add(w.Id)) taskList.Add(w);
        }

        // Bar owns both calls: click routes by owning side.
        // linux:* -> seat -> KWin raise (host permission, no
        // urgency flash, no marker focus). hwnd:* -> svc86
        // click|id guest focus intent. Start -> host menu +
        // tray-click|tray:start guest intent when awake.
        public static string RouteClick(string id, bool guestAwake)
        {
            if (id == "tray:start")
                return guestAwake
                    ? "start route=host-menu+guest-intent tray-click|tray:start"
                    : "start route=host-menu guest-asleep power-on-available";
            if (id.StartsWith("linux:"))
                return "click " + id + " route=kwin-raise";
            if (id.StartsWith("hwnd:"))
                return "click " + id + " route=guest-focus";
            return "refused stale-window " + id;
        }
    }
}
