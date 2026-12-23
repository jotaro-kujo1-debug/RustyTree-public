// mono-split: can Wine Mono cut out the kernel for managed apps?
// Mikal 2026-12-23: .NET already handles memory pointers and callbacks
// (P/Invoke marshaling + reverse-P/Invoke delegates). UE-V + Wine Mono
// are in the stack. This proves that boundary membrane: managed code
// gets pointer/callback/registry semantics from Mono's Win32 layer,
// no NT kernel in the loop. Native EXE/DLL/driver/win32k still need
// trap/winDroid/guest -- this program does not prove those.
using System;
using System.Runtime.InteropServices;
using System.Text;
using Microsoft.Win32;

public class MonoSplit
{
    [StructLayout(LayoutKind.Sequential)]
    public struct SplitPacket
    {
        public int A;
        public int B;
        public int Result;
    }

    // Native -> managed callback: pointer + length in, exact value out.
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    public delegate int SplitCallback(IntPtr data, int len);

    [DllImport("rt_mono_helper.dll", CallingConvention = CallingConvention.Cdecl)]
    static extern int rt_mutate(ref SplitPacket p, StringBuilder buf, int bufLen);

    [DllImport("rt_mono_helper.dll", CallingConvention = CallingConvention.Cdecl)]
    static extern int rt_call_back(SplitCallback cb);

    [DllImport("rt_mono_helper.dll", CallingConvention = CallingConvention.Cdecl,
               EntryPoint = "rt_no_such_entry")]
    static extern int rt_bad_entry();

    [DllImport("rt_missing_helper.dll", CallingConvention = CallingConvention.Cdecl)]
    static extern int rt_missing();

    static int pass = 0, fail = 0;
    static void Check(string name, bool ok, string detail)
    {
        Console.WriteLine(name + " " + detail + (ok ? " PASS" : " FAIL"));
        if (ok) pass++; else fail++;
    }

    static int OnCallback(IntPtr data, int len)
    {
        byte[] bytes = new byte[len];
        Marshal.Copy(data, bytes, 0, len);
        string s = Encoding.ASCII.GetString(bytes);
        int sum = 0;
        foreach (byte b in bytes) sum += b;
        Console.WriteLine("callback_seen text=" + s + " len=" + len + " sum=" + sum);
        return sum;
    }

    public static int Main()
    {
        // 1. Marshaled struct + string buffer pointer, native mutates both.
        SplitPacket p = new SplitPacket { A = 17, B = 25, Result = 0 };
        StringBuilder buf = new StringBuilder(64);
        int wrote = rt_mutate(ref p, buf, buf.Capacity);
        Check("pinvoke_mutate", p.Result == 17 * 25 + 42 && buf.ToString() == "native-wrote:42"
              && wrote == buf.Length,
              "result=" + p.Result + " buf=" + buf + " wrote=" + wrote);

        // 2. Reverse P/Invoke: native calls the C# delegate with ptr+len.
        SplitCallback cb = new SplitCallback(OnCallback);
        int cbRet = rt_call_back(cb);
        GC.KeepAlive(cb);
        // "callback-bytes" byte sum, computed independently here.
        int expect = 0;
        foreach (byte b in Encoding.ASCII.GetBytes("callback-bytes")) expect += b;
        Check("reverse_callback", cbRet == expect,
              "native_returned=" + cbRet + " expected=" + expect);

        // 3. UE-V-shaped registry work through Mono's Win32 layer.
        const string keyPath = @"Software\RustyTree\MonoSplit";
        using (RegistryKey k = Registry.CurrentUser.CreateSubKey(keyPath))
        {
            k.SetValue("SplitValue", "mono-split-exact");
        }
        string readback;
        using (RegistryKey k = Registry.CurrentUser.OpenSubKey(keyPath))
        {
            readback = k == null ? null : k.GetValue("SplitValue") as string;
        }
        Check("registry_set_query", readback == "mono-split-exact",
              "HKCU\\" + keyPath + "\\SplitValue=" + (readback ?? "<null>"));
        using (RegistryKey k = Registry.CurrentUser.OpenSubKey(keyPath, true))
        {
            k.DeleteValue("SplitValue");
        }
        object afterDelete;
        using (RegistryKey k = Registry.CurrentUser.OpenSubKey(keyPath))
        {
            afterDelete = k == null ? null : k.GetValue("SplitValue");
        }
        Check("registry_delete", afterDelete == null,
              "after_delete=" + (afterDelete == null ? "<null>" : afterDelete.ToString()));
        Registry.CurrentUser.DeleteSubKeyTree(@"Software\RustyTree", false);

        // 4. Fail closed: missing helper and bad entry point, exact types.
        try
        {
            rt_missing();
            Check("missing_helper", false, "no exception, fake success");
        }
        catch (DllNotFoundException e)
        {
            Check("missing_helper", true, "exception=" + e.GetType().Name);
        }
        try
        {
            rt_bad_entry();
            Check("bad_entry", false, "no exception, fake success");
        }
        catch (EntryPointNotFoundException e)
        {
            Check("bad_entry", true, "exception=" + e.GetType().Name);
        }

        Console.WriteLine("test_monosplit PASS=" + pass + " FAIL=" + fail);
        return fail == 0 ? 0 : 1;
    }
}
