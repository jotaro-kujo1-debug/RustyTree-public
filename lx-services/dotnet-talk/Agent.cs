// .NET-to-.NET settings exchange proof (membrane).
// Host role: Mono agent sends a UE-V-style settings package (registry
// value set, deterministic bytes) over a seat-style TCP socket.
// Guest role: .NET agent (Wine Mono standing in for real .NET Framework
// in this container; on the PC this same exe runs on genuine .NET)
// applies the package to HKCU, captures it back, returns it.
// Host byte-compares the round trip. No NT semantics translated for
// the managed layer: both ends speak .NET + registry API directly.
using System;
using System.IO;
using System.Net;
using System.Net.Sockets;
using System.Text;
using Microsoft.Win32;

class Agent
{
    const string KeyPath = @"Software\RustyTree\UevTalkTest";

    // Deterministic UE-V-style package: sorted "name|type|value" lines.
    static byte[] BuildPackage()
    {
        string text =
            "pkgx-version|dword|1\n" +
            "app-name|sz|oldgame.exe\n" +
            "window-width|dword|1920\n" +
            "window-height|dword|1080\n" +
            "profile-path|sz|C:\\Users\\mikal\\AppData\\Roaming\\oldgame\n" +
            "blob|binary|deadbeef0102\n" +
            "unicode-note|sz|Señor profile ✓\n";
        return Encoding.UTF8.GetBytes(text);
    }

    static void SendPkg(NetworkStream s, byte[] pkg)
    {
        byte[] len = BitConverter.GetBytes(pkg.Length);
        s.Write(len, 0, 4); s.Write(pkg, 0, pkg.Length); s.Flush();
    }

    static byte[] RecvPkg(NetworkStream s)
    {
        byte[] len = new byte[4];
        ReadExact(s, len, 4);
        int n = BitConverter.ToInt32(len, 0);
        if (n <= 0 || n > 1048576) throw new Exception("bad pkg len " + n);
        byte[] pkg = new byte[n];
        ReadExact(s, pkg, n);
        return pkg;
    }

    static void ReadExact(NetworkStream s, byte[] buf, int n)
    {
        int off = 0;
        while (off < n)
        {
            int r = s.Read(buf, off, n - off);
            if (r == 0) throw new Exception("eof");
            off += r;
        }
    }

    static void Apply(byte[] pkg)
    {
        // Clean slate first, so capture proves apply actually happened.
        try { Registry.CurrentUser.DeleteSubKeyTree(KeyPath); } catch { }
        using (RegistryKey k = Registry.CurrentUser.CreateSubKey(KeyPath))
        {
            foreach (string line in Encoding.UTF8.GetString(pkg).Split('\n'))
            {
                if (line.Length == 0) continue;
                string[] p = line.Split(new char[] { '|' }, 3);
                if (p[1] == "dword") k.SetValue(p[0], int.Parse(p[2]), RegistryValueKind.DWord);
                else if (p[1] == "binary") k.SetValue(p[0], HexToBytes(p[2]), RegistryValueKind.Binary);
                else k.SetValue(p[0], p[2], RegistryValueKind.String);
            }
        }
    }

    static byte[] Capture(string[] namesInOrder)
    {
        StringBuilder sb = new StringBuilder();
        using (RegistryKey k = Registry.CurrentUser.OpenSubKey(KeyPath))
        {
            if (k == null) throw new Exception("key missing after apply");
            foreach (string name in namesInOrder)
            {
                object v = k.GetValue(name);
                if (v == null) throw new Exception("value missing: " + name);
                RegistryValueKind kind = k.GetValueKind(name);
                if (kind == RegistryValueKind.DWord)
                    sb.Append(name + "|dword|" + ((int)v) + "\n");
                else if (kind == RegistryValueKind.Binary)
                    sb.Append(name + "|binary|" + BytesToHex((byte[])v) + "\n");
                else
                    sb.Append(name + "|sz|" + ((string)v) + "\n");
            }
        }
        return Encoding.UTF8.GetBytes(sb.ToString());
    }

    static byte[] HexToBytes(string hex)
    {
        byte[] b = new byte[hex.Length / 2];
        for (int i = 0; i < b.Length; i++)
            b[i] = Convert.ToByte(hex.Substring(i * 2, 2), 16);
        return b;
    }

    static string BytesToHex(byte[] b)
    {
        StringBuilder sb = new StringBuilder();
        foreach (byte x in b) sb.Append(x.ToString("x2"));
        return sb.ToString();
    }

    static int Main(string[] args)
    {
        string role = args.Length > 0 ? args[0] : "";
        int port = args.Length > 1 ? int.Parse(args[1]) : 27399;
        Console.WriteLine(role + " agent: .NET " + Environment.Version +
                          " os=" + Environment.OSVersion);
        if (role == "guest")
        {
            TcpListener listener = new TcpListener(IPAddress.Loopback, port);
            listener.Start();
            Console.WriteLine("guest listening 127.0.0.1:" + port);
            using (TcpClient c = listener.AcceptTcpClient())
            using (NetworkStream s = c.GetStream())
            {
                byte[] pkg = RecvPkg(s);
                Console.WriteLine("guest received pkg bytes=" + pkg.Length);
                Apply(pkg);
                Console.WriteLine("guest applied to HKCU\\" + KeyPath);
                string[] names = new string[] {
                    "pkgx-version", "app-name", "window-width",
                    "window-height", "profile-path", "blob", "unicode-note" };
                byte[] back = Capture(names);
                Console.WriteLine("guest captured bytes=" + back.Length);
                SendPkg(s, back);
            }
            listener.Stop();
            return 0;
        }
        if (role == "host")
        {
            byte[] pkg = BuildPackage();
            using (TcpClient c = new TcpClient())
            {
                c.Connect(IPAddress.Loopback, port);
                using (NetworkStream s = c.GetStream())
                {
                    SendPkg(s, pkg);
                    Console.WriteLine("host sent pkg bytes=" + pkg.Length);
                    byte[] back = RecvPkg(s);
                    Console.WriteLine("host received capture bytes=" + back.Length);
                    bool same = pkg.Length == back.Length;
                    if (same)
                        for (int i = 0; i < pkg.Length; i++)
                            if (pkg[i] != back[i]) { same = false; break; }
                    Console.WriteLine(same
                        ? "PASS .NET-to-.NET round-trip byte-identical (" + pkg.Length + " bytes)"
                        : "FAIL round-trip differs");
                    if (!same)
                    {
                        Console.WriteLine("sent:\n" + Encoding.UTF8.GetString(pkg));
                        Console.WriteLine("back:\n" + Encoding.UTF8.GetString(back));
                    }
                    return same ? 0 : 1;
                }
            }
        }
        Console.WriteLine("usage: Agent.exe host|guest [port]");
        return 2;
    }
}
