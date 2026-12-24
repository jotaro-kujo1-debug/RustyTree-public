// .NET sandwich channel, host Mono side + labelled guest stub.
// Membrane only, established=false. Shape (Mikal): RAIL + guest-side
// .NET + host-side .NET. Host asks, guest answers, never flipped.
// Mono is the inner managed house on the Linux/WSL side; genuine .NET
// in guest Windows is authority for Mono holes (WPF/WCF/registry/
// profile). This file is the C# twin of
// lx-services/nested-wsl-bridge/dotnet_sandwich.py: same RTNW frame
// bytes as nested-wsl-bridge (magic, ver, kind, session u16, seq u64,
// payload_len u32, payload, FNV-1a checksum, 64KiB cap), same kinds
// 4-9, same field encoding. Golden frames below must match the
// Python test byte-exact. GuestAuthorityStub is a LABELLED STUB
// (in-memory dictionary): not genuine guest .NET, not Wine, not PC.
// No modern-only APIs: compiles with Wine Mono 4.5 csc (build.sh
// path) and genuine .NET Framework csc alike.
using System;
using System.Collections.Generic;
using System.Text;

public static class SandwichCodec
{
    public const int MaxPayload = 65536;
    public const int MaxField = 8192;
    public const byte KindRegAsk = 4, KindRegAnswer = 5;
    public const byte KindUevApply = 6, KindUevCapture = 7;
    public const byte KindCallback = 8, KindCallbackResult = 9;
    public const byte OpQuery = 1, OpSet = 2, OpDelete = 3;
    public const byte StOk = 0, StNotFound = 1, StRefused = 2;
    public const string UevKey = @"Software\RustyTree\UevTalkTest";

    public struct Frame
    {
        public byte Kind;
        public ushort Session;
        public ulong Seq;
        public byte[] Payload;
    }

    public static uint Fnv1a(byte[] data, int len)
    {
        uint h = 0x811c9dc5u;
        for (int i = 0; i < len; i++)
            h = (h ^ data[i]) * 0x01000193u;
        return h;
    }

    public static byte[] Encode(byte kind, ushort session, ulong seq,
                                byte[] payload)
    {
        if (kind < 1 || kind > 9) throw new ArgumentException("bad kind");
        if (payload.Length > MaxPayload)
            throw new ArgumentException("payload too large");
        byte[] body = new byte[20 + payload.Length];
        body[0] = (byte)'R'; body[1] = (byte)'T';
        body[2] = (byte)'N'; body[3] = (byte)'W';
        body[4] = 1; body[5] = kind;
        WriteU16(body, 6, session);
        WriteU64(body, 8, seq);
        WriteU32(body, 16, (uint)payload.Length);
        Array.Copy(payload, 0, body, 20, payload.Length);
        byte[] outBuf = new byte[body.Length + 4];
        Array.Copy(body, 0, outBuf, 0, body.Length);
        WriteU32(outBuf, body.Length, Fnv1a(body, body.Length));
        return outBuf;
    }

    public static Frame Decode(byte[] buf)
    {
        if (buf.Length < 24) throw new ArgumentException("torn: short");
        if (buf[0] != 'R' || buf[1] != 'T' || buf[2] != 'N' || buf[3] != 'W')
            throw new ArgumentException("bad magic");
        if (buf[4] != 1) throw new ArgumentException("bad version");
        uint plen = ReadU32(buf, 16);
        if (plen > MaxPayload) throw new ArgumentException("payload too large");
        if (buf.Length != 20 + (int)plen + 4)
            throw new ArgumentException("torn: length");
        if (ReadU32(buf, 20 + (int)plen) != Fnv1a(buf, 20 + (int)plen))
            throw new ArgumentException("checksum mismatch");
        Frame f;
        f.Kind = buf[5];
        f.Session = ReadU16(buf, 6);
        f.Seq = ReadU64(buf, 8);
        f.Payload = new byte[plen];
        Array.Copy(buf, 20, f.Payload, 0, (int)plen);
        return f;
    }

    public static byte[] PackFields(string[] fields)
    {
        List<byte> outList = new List<byte>();
        foreach (string s in fields)
        {
            byte[] b = Encoding.UTF8.GetBytes(s);
            if (b.Length > MaxField)
                throw new ArgumentException("field too large");
            outList.Add((byte)(b.Length & 0xFF));
            outList.Add((byte)((b.Length >> 8) & 0xFF));
            outList.AddRange(b);
        }
        return outList.ToArray();
    }

    public static string[] UnpackFields(byte[] buf, int offset)
    {
        List<string> fields = new List<string>();
        int pos = offset;
        while (pos < buf.Length)
        {
            if (pos + 2 > buf.Length)
                throw new ArgumentException("torn field header");
            int n = buf[pos] | (buf[pos + 1] << 8);
            pos += 2;
            if (n > MaxField || pos + n > buf.Length)
                throw new ArgumentException("torn field body");
            fields.Add(Encoding.UTF8.GetString(buf, pos, n));
            pos += n;
        }
        return fields.ToArray();
    }

    public static void CheckValue(string kind, string value)
    {
        if (kind != "sz" && kind != "dword" && kind != "binary")
            throw new ArgumentException("bad value kind");
        if (kind == "dword") int.Parse(value);
        if (kind == "binary")
        {
            if (value.Length % 2 != 0)
                throw new ArgumentException("odd binary hex");
            for (int i = 0; i < value.Length; i += 2)
                Convert.ToByte(value.Substring(i, 2), 16);
        }
    }

    public static byte[] RegistryAskPayload(byte op, string key,
        string name, string kind, string value)
    {
        if (op != OpQuery && op != OpSet && op != OpDelete)
            throw new ArgumentException("bad registry op");
        if (op == OpSet) CheckValue(kind, value);
        return Join(op, PackFields(new string[] { key, name, kind, value }));
    }

    public static byte[] RegistryAnswerPayload(byte status, string kind,
                                               string value)
    {
        return Join(status, PackFields(new string[] { kind, value }));
    }

    public static byte[] CallbackPayload(string id, string method,
                                         string arg)
    {
        return PackFields(new string[] { id, method, arg });
    }

    public static byte[] CallbackResultPayload(byte status, string result)
    {
        return Join(status, PackFields(new string[] { result }));
    }

    static byte[] Join(byte head, byte[] rest)
    {
        byte[] outBuf = new byte[1 + rest.Length];
        outBuf[0] = head;
        Array.Copy(rest, 0, outBuf, 1, rest.Length);
        return outBuf;
    }

    static void WriteU16(byte[] b, int o, ushort v)
    { b[o] = (byte)v; b[o + 1] = (byte)(v >> 8); }
    static void WriteU32(byte[] b, int o, uint v)
    { for (int i = 0; i < 4; i++) b[o + i] = (byte)(v >> (8 * i)); }
    static void WriteU64(byte[] b, int o, ulong v)
    { for (int i = 0; i < 8; i++) b[o + i] = (byte)(v >> (8 * i)); }
    static ushort ReadU16(byte[] b, int o)
    { return (ushort)(b[o] | (b[o + 1] << 8)); }
    static uint ReadU32(byte[] b, int o)
    {
        uint v = 0;
        for (int i = 3; i >= 0; i--) v = (v << 8) | b[o + i];
        return v;
    }
    static ulong ReadU64(byte[] b, int o)
    {
        ulong v = 0;
        for (int i = 7; i >= 0; i--) v = (v << 8) | b[o + i];
        return v;
    }
}

// LABELLED STUB for genuine guest .NET authority. In-memory only.
public class GuestAuthorityStub
{
    public bool Established { get { return false; } }
    public string Label { get { return "guest-authority-stub (not genuine .NET)"; } }
    readonly ushort session;
    ulong lastSeq;
    public int Refused;
    // "key\0name" -> "kind\0value"
    public readonly Dictionary<string, string> Registry =
        new Dictionary<string, string>();
    List<string[]> uevEntries = new List<string[]>();

    public GuestAuthorityStub(ushort session) { this.session = session; }

    public byte[] Handle(byte[] raw)
    {
        SandwichCodec.Frame f;
        try
        {
            f = SandwichCodec.Decode(raw);
            if (f.Session != session)
                throw new ArgumentException("session drift");
            if (f.Kind != SandwichCodec.KindRegAsk &&
                f.Kind != SandwichCodec.KindUevApply &&
                f.Kind != SandwichCodec.KindUevCapture)
                throw new ArgumentException("bad kind for endpoint");
            if (f.Seq <= lastSeq)
                throw new ArgumentException("seq replay/out-of-order");
        }
        catch (ArgumentException) { Refused++; throw; }
        try
        {
            if (f.Kind == SandwichCodec.KindRegAsk)
            {
                byte[] answer = RegistryOp(f.Payload);
                lastSeq = f.Seq;
                return SandwichCodec.Encode(SandwichCodec.KindRegAnswer,
                                            session, f.Seq, answer);
            }
            if (f.Kind == SandwichCodec.KindUevApply)
            {
                List<string[]> entries = ParseUevPackage(f.Payload);
                uevEntries = entries;
                foreach (string[] e in entries)
                    Registry[SandwichCodec.UevKey + "\0" + e[0]] =
                        e[1] + "\0" + e[2];
                lastSeq = f.Seq;
                return SandwichCodec.Encode(SandwichCodec.KindUevCapture,
                    session, f.Seq, BuildUevPackage(uevEntries));
            }
            if (f.Payload.Length != 0)
                throw new ArgumentException("capture ask must be empty");
            lastSeq = f.Seq;
            return SandwichCodec.Encode(SandwichCodec.KindUevCapture,
                session, f.Seq, BuildUevPackage(uevEntries));
        }
        catch (ArgumentException) { Refused++; throw; }
        catch (FormatException) { Refused++; throw; }
        catch (OverflowException) { Refused++; throw; }
    }

    byte[] RegistryOp(byte[] payload)
    {
        if (payload.Length == 0)
            throw new ArgumentException("torn registry ask");
        byte op = payload[0];
        string[] fields = SandwichCodec.UnpackFields(payload, 1);
        if (fields.Length != 4)
            throw new ArgumentException("registry ask field count");
        string key = fields[0], name = fields[1];
        string vkind = fields[2], value = fields[3];
        if (key.Length == 0 || name.Length == 0)
            throw new ArgumentException("empty key/name");
        string slot = key + "\0" + name;
        if (op == SandwichCodec.OpQuery)
        {
            string hit;
            if (!Registry.TryGetValue(slot, out hit))
                return SandwichCodec.RegistryAnswerPayload(
                    SandwichCodec.StNotFound, "", "");
            string[] kv = hit.Split('\0');
            return SandwichCodec.RegistryAnswerPayload(
                SandwichCodec.StOk, kv[0], kv[1]);
        }
        if (op == SandwichCodec.OpSet)
        {
            SandwichCodec.CheckValue(vkind, value);
            Registry[slot] = vkind + "\0" + value;
            return SandwichCodec.RegistryAnswerPayload(
                SandwichCodec.StOk, vkind, value);
        }
        if (op == SandwichCodec.OpDelete)
        {
            if (!Registry.Remove(slot))
                return SandwichCodec.RegistryAnswerPayload(
                    SandwichCodec.StNotFound, "", "");
            return SandwichCodec.RegistryAnswerPayload(
                SandwichCodec.StOk, "", "");
        }
        throw new ArgumentException("bad registry op");
    }

    public static List<string[]> ParseUevPackage(byte[] pkg)
    {
        if (pkg.Length > SandwichCodec.MaxPayload)
            throw new ArgumentException("package too large");
        List<string[]> entries = new List<string[]>();
        HashSet<string> seen = new HashSet<string>();
        foreach (string line in Encoding.UTF8.GetString(pkg).Split('\n'))
        {
            if (line.Length == 0) continue;
            string[] p = line.Split(new char[] { '|' }, 3);
            if (p.Length != 3 || p[0].Length == 0 || seen.Contains(p[0]))
                throw new ArgumentException("malformed uev line");
            SandwichCodec.CheckValue(p[1], p[2]);
            seen.Add(p[0]);
            entries.Add(p);
        }
        if (entries.Count == 0)
            throw new ArgumentException("empty uev package");
        return entries;
    }

    public static byte[] BuildUevPackage(List<string[]> entries)
    {
        StringBuilder sb = new StringBuilder();
        foreach (string[] e in entries)
            sb.Append(e[0]).Append('|').Append(e[1]).Append('|')
              .Append(e[2]).Append('\n');
        return Encoding.UTF8.GetBytes(sb.ToString());
    }
}

// Host Mono side: managed callback invocation -> delegate shape,
// standing in for the mono-split reverse-P/Invoke delegate.
public class HostCallbackStub
{
    public bool Established { get { return false; } }
    readonly ushort session;
    ulong lastSeq;
    public int Refused;
    public readonly Dictionary<string, Func<string, string>> Handlers =
        new Dictionary<string, Func<string, string>>();

    public HostCallbackStub(ushort session) { this.session = session; }

    public byte[] Handle(byte[] raw)
    {
        SandwichCodec.Frame f;
        try
        {
            f = SandwichCodec.Decode(raw);
            if (f.Session != session)
                throw new ArgumentException("session drift");
            if (f.Kind != SandwichCodec.KindCallback)
                throw new ArgumentException("bad kind for endpoint");
            if (f.Seq <= lastSeq)
                throw new ArgumentException("seq replay/out-of-order");
            string[] fields = SandwichCodec.UnpackFields(f.Payload, 0);
            if (fields.Length != 3)
                throw new ArgumentException("callback field count");
            Func<string, string> fn;
            lastSeq = f.Seq;
            if (!Handlers.TryGetValue(fields[1], out fn))
                return SandwichCodec.Encode(
                    SandwichCodec.KindCallbackResult, session, f.Seq,
                    SandwichCodec.CallbackResultPayload(
                        SandwichCodec.StRefused, "unknown callback"));
            return SandwichCodec.Encode(
                SandwichCodec.KindCallbackResult, session, f.Seq,
                SandwichCodec.CallbackResultPayload(
                    SandwichCodec.StOk, fn(fields[2])));
        }
        catch (ArgumentException) { Refused++; throw; }
    }
}

public class SandwichChannel
{
    static int pass = 0, fail = 0;
    static void Check(string name, bool ok)
    {
        Console.WriteLine(name + (ok ? " PASS" : " FAIL"));
        if (ok) pass++; else fail++;
    }

    static byte[] Hex(string hex)
    {
        byte[] b = new byte[hex.Length / 2];
        for (int i = 0; i < b.Length; i++)
            b[i] = Convert.ToByte(hex.Substring(i * 2, 2), 16);
        return b;
    }

    static bool Same(byte[] a, byte[] b)
    {
        if (a.Length != b.Length) return false;
        for (int i = 0; i < a.Length; i++) if (a[i] != b[i]) return false;
        return true;
    }

    public static int Main()
    {
        const string key = SandwichCodec.UevKey;
        byte[] pkg = Encoding.UTF8.GetBytes(
            "pkgx-version|dword|1\napp-name|sz|oldgame.exe\n" +
            "window-width|dword|1920\nblob|binary|deadbeef0102\n");

        // Golden frames: must match Python test_dotnet_sandwich.py.
        byte[] goldReg = Hex(
            "52544e570104070001000000000000003c000000021e00536f6674776172655c" +
            "5275737479547265655c55657654616c6b546573740c0077696e646f772d7769" +
            "647468050064776f726404003139323041fce83a");
        byte[] goldUev = Hex(
            "52544e570106070002000000000000005e000000706b67782d76657273696f6e" +
            "7c64776f72647c310a6170702d6e616d657c737a7c6f6c6467616d652e657865" +
            "0a77696e646f772d77696474687c64776f72647c313932300a626c6f627c6269" +
            "6e6172797c6465616462656566303130320a4f9dbe76");
        byte[] goldCb = Hex(
            "52544e5701080700030000000000000020000000040063622d310d004f6e5769" +
            "6e646f774d6f7665640900313932307831303830050b75b0");
        Check("golden_reg_ask", Same(SandwichCodec.Encode(
            SandwichCodec.KindRegAsk, 7, 1,
            SandwichCodec.RegistryAskPayload(SandwichCodec.OpSet, key,
                "window-width", "dword", "1920")), goldReg));
        Check("golden_uev_apply", Same(SandwichCodec.Encode(
            SandwichCodec.KindUevApply, 7, 2, pkg), goldUev));
        Check("golden_callback", Same(SandwichCodec.Encode(
            SandwichCodec.KindCallback, 7, 3,
            SandwichCodec.CallbackPayload("cb-1", "OnWindowMoved",
                "1920x1080")), goldCb));

        GuestAuthorityStub guest = new GuestAuthorityStub(7);
        SandwichCodec.Frame ans = SandwichCodec.Decode(guest.Handle(goldReg));
        Check("reg_set_answer", ans.Kind == SandwichCodec.KindRegAnswer &&
            ans.Payload[0] == SandwichCodec.StOk &&
            SandwichCodec.UnpackFields(ans.Payload, 1)[1] == "1920");
        ans = SandwichCodec.Decode(guest.Handle(SandwichCodec.Encode(
            SandwichCodec.KindRegAsk, 7, 2,
            SandwichCodec.RegistryAskPayload(SandwichCodec.OpQuery, key,
                "window-width", "", ""))));
        Check("reg_query_answer", ans.Payload[0] == SandwichCodec.StOk &&
            SandwichCodec.UnpackFields(ans.Payload, 1)[0] == "dword");

        GuestAuthorityStub guest2 = new GuestAuthorityStub(7);
        guest2.Handle(SandwichCodec.Encode(SandwichCodec.KindRegAsk, 7, 1,
            SandwichCodec.RegistryAskPayload(SandwichCodec.OpQuery, key,
                "x", "", "")));
        ans = SandwichCodec.Decode(guest2.Handle(goldUev));
        Check("uev_apply_capture_identical",
            ans.Kind == SandwichCodec.KindUevCapture &&
            Same(ans.Payload, pkg));

        HostCallbackStub host = new HostCallbackStub(7);
        host.Handlers["OnWindowMoved"] = delegate(string a)
            { return "moved:" + a; };
        ans = SandwichCodec.Decode(host.Handle(goldCb));
        Check("callback_result",
            ans.Kind == SandwichCodec.KindCallbackResult &&
            ans.Payload[0] == SandwichCodec.StOk &&
            SandwichCodec.UnpackFields(ans.Payload, 1)[0] ==
                "moved:1920x1080");

        GuestAuthorityStub guest3 = new GuestAuthorityStub(7);
        bool refused = false;
        try
        {
            guest3.Handle(SandwichCodec.Encode(SandwichCodec.KindRegAsk,
                999, 1, SandwichCodec.RegistryAskPayload(
                    SandwichCodec.OpSet, key, "a", "sz", "v")));
        }
        catch (ArgumentException) { refused = true; }
        Check("drift_refused_no_write", refused &&
            guest3.Registry.Count == 0 && guest3.Refused == 1);
        Check("established_false", !guest3.Established);

        Console.WriteLine("test_sandwich PASS=" + pass + " FAIL=" + fail +
            " established=false guest=stub");
        return fail == 0 ? 0 : 1;
    }
}
