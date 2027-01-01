// Castle/HomeGroup peer DLL under Mono — proof harness (membrane, established=false)
// Shape: Mono/.NET host -> P/Invoke surface matching Vanara.PInvoke.P2P /
// System.Net.PeerToPeer -> native "p2p" library.
// On Windows/LiberNT/XP seat: real p2p.dll (user-provided ISO, never committed).
// On Linux: libp2p.so shim (shim/p2p_shim.c) — logs every call, returns
// PEER_E_NOT_INITIALIZED-style errors until wire engine exists.
// No claim HomeGroup works until register/resolve between real seats proven.
using System;
using System.Runtime.InteropServices;

public static class P2P
{
    // HRESULTs (p2p.h)
    public const int S_OK = 0;
    public const int PEER_S_NO_EVENT = 0x00E31001;
    public const int PEER_E_NOT_INITIALIZED = unchecked((int)0x80632091);
    public const int PEER_E_NOT_LICENSED = unchecked((int)0x80632092);

    // First functions needed, in order (see README boundary table)
    [DllImport("p2p", CallingConvention = CallingConvention.StdCall)]
    public static extern int PeerPnrpStartup(ushort wVersionRequested);
    [DllImport("p2p", CallingConvention = CallingConvention.StdCall)]
    public static extern int PeerPnrpShutdown();
    [DllImport("p2p", CallingConvention = CallingConvention.StdCall)]
    public static extern int PeerPnrpRegister(IntPtr pEndpointInfo, out IntPtr phRegistration);
    [DllImport("p2p", CallingConvention = CallingConvention.StdCall)]
    public static extern int PeerPnrpResolve(IntPtr pwzPeerName, IntPtr pwzCloudName, ref uint pcEndpoints, out IntPtr ppEndpoints);
    [DllImport("p2p", CallingConvention = CallingConvention.StdCall)]
    public static extern int PeerGroupCreate(IntPtr pGroupProperties, out IntPtr phGroup);
    [DllImport("p2p", CallingConvention = CallingConvention.StdCall)]
    public static extern int PeerGroupConnect(IntPtr hGroup);
    [DllImport("p2p", CallingConvention = CallingConvention.StdCall)]
    public static extern int PeerGroupClose(IntPtr hGroup);
}

class PeerHost
{
    static int Main(string[] args)
    {
        Console.WriteLine("castle-mono-peer harness membrane established=false");
        Console.WriteLine("runtime=" + Environment.Version + " os=" + Environment.OSVersion);
        try
        {
            int hr = P2P.PeerPnrpStartup(0x0200); // PNRP v2
            Console.WriteLine("PeerPnrpStartup hr=0x{0:X8}", hr);
            IntPtr namePtr = Marshal.StringToHGlobalUni("0.CastleTest");
            IntPtr info = Marshal.AllocHGlobal(IntPtr.Size);
            Marshal.WriteIntPtr(info, namePtr);
            IntPtr reg;
            hr = P2P.PeerPnrpRegister(info, out reg);
            Console.WriteLine("PeerPnrpRegister hr=0x{0:X8} handle={1}", hr, reg);
            uint count = 0; IntPtr eps;
            hr = P2P.PeerPnrpResolve(namePtr, IntPtr.Zero, ref count, out eps);
            Console.WriteLine("PeerPnrpResolve hr=0x{0:X8} endpoints={1}", hr, count);
            IntPtr grp;
            hr = P2P.PeerGroupCreate(info, out grp);
            Console.WriteLine("PeerGroupCreate hr=0x{0:X8} handle={1}", hr, grp);
            hr = P2P.PeerGroupConnect(grp);
            Console.WriteLine("PeerGroupConnect hr=0x{0:X8}", hr);
            hr = P2P.PeerPnrpShutdown();
            Console.WriteLine("PeerPnrpShutdown hr=0x{0:X8}", hr);
            Console.WriteLine("RESULT load-ok calls-reached-native-boundary");
            return 0;
        }
        catch (DllNotFoundException e)
        {
            Console.WriteLine("RESULT dll-absent exact: " + e.Message);
            Console.WriteLine("boundary: native p2p library missing; shim or user ISO DLL required");
            return 2;
        }
        catch (EntryPointNotFoundException e)
        {
            Console.WriteLine("RESULT entrypoint-absent exact: " + e.Message);
            return 3;
        }
    }
}
