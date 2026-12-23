// RT-Remote host .NET agent piece (membrane): Wine Mono P/Invoke into the
// host DLL stub, same pattern as mono-split. .NET remoting offloads data
// handling/marshaling; route table decides local vs guest per call.
using System;
using System.Runtime.InteropServices;
using System.Text;

class RtRemote
{
    [DllImport("rt_remote_host.dll", CallingConvention = CallingConvention.Cdecl)]
    static extern int RtRemoteVersion();
    [DllImport("rt_remote_host.dll", CallingConvention = CallingConvention.Cdecl)]
    static extern int RtRemoteRoute(int kind);
    [DllImport("rt_remote_host.dll", CallingConvention = CallingConvention.Cdecl)]
    static extern int RtRemoteFrameSize(int payloadLen);
    [DllImport("rt_remote_host.dll", CallingConvention = CallingConvention.Cdecl)]
    static extern uint RtRemoteCaps();
    [DllImport("rt_remote_host.dll", CallingConvention = CallingConvention.Cdecl)]
    static extern int RtRemoteDispositionRoute(int disposition);

    static int pass = 0, fail = 0;
    static void Check(string name, bool ok, string detail)
    {
        if (ok) { pass++; Console.WriteLine(name + " " + detail + " PASS"); }
        else { fail++; Console.WriteLine(name + " " + detail + " FAIL"); }
    }

    static int Main()
    {
        int ver = RtRemoteVersion();
        Check("pinvoke_version", ver == 1, "version=" + ver);
        int fileRoute = RtRemoteRoute(1);      // FileRead -> local
        int regRoute = RtRemoteRoute(5);       // Registry -> guest
        int unknownRoute = RtRemoteRoute(99);  // fail closed
        Check("pinvoke_route", fileRoute == 0 && regRoute == 1 && unknownRoute == -1,
            "file=" + fileRoute + " registry=" + regRoute + " unknown=" + unknownRoute);
        int frame = RtRemoteFrameSize(100);
        int oversize = RtRemoteFrameSize(64 * 1024 + 1);
        Check("pinvoke_frame_size", frame == 114 && oversize == -1,
            "frame100=" + frame + " oversize=" + oversize);
        uint caps = RtRemoteCaps();
        Check("pinvoke_caps", caps == 0x1fu, "caps=0x" + caps.ToString("x"));
        int iso = RtRemoteDispositionRoute(1);
        int integ = RtRemoteDispositionRoute(2);
        int inst = RtRemoteDispositionRoute(3);
        int bad = RtRemoteDispositionRoute(99);
        Check("pinvoke_disposition", iso == 1 && integ == 0 && inst == 2 && bad == -1,
            "isolated=" + iso + " integrated=" + integ + " install=" + inst + " unknown=" + bad);
        Console.WriteLine("PASS=" + pass + " FAIL=" + fail);
        return fail == 0 ? 0 : 1;
    }
}
