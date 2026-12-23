// Genuine-.NET guest answerer. HOST asks on the ring, GUEST answers.
// Runs inside the Windows/LiberNT guest under real .NET Framework.
// Receives invoke frames (service 60-63, see ../src/lib.rs), reflection-
// dispatches to the real type, returns result or exception as status.
// Unknown type/method/object fails closed. Oversize rejected.
// NOT compile-checked in the container (no mono/dotnet/csc there) and
// never run in a Windows guest yet. Membrane until guest proof.
using System;
using System.Collections.Generic;
using System.IO;
using System.Reflection;

namespace RustyTree.DotNetRemoting
{
    public sealed class Answerer
    {
        public const uint SvcActivate = 60, SvcInvoke = 61,
                          SvcRelease = 62, SvcPing = 63;
        public const uint StOk = 0, StUnknownType = 1, StUnknownMethod = 2,
                          StUnknownObject = 3, StOversize = 4,
                          StException = 5, StNotImplemented = 6;
        public const int MaxName = 256, MaxArgs = 65536;

        private readonly Dictionary<ulong, object> _objects =
            new Dictionary<ulong, object>();
        private ulong _nextId = 1;

        // Frame in: service u32 LE + payload. Frame out: reply payload
        // (status u32, object_id u64, result bytes length-prefixed).
        // Transport (ring slot / ivshmem) is supplied by the caller;
        // this class is transport-free so it can sit on the ring driver.
        public byte[] Handle(uint service, byte[] payload)
        {
            try
            {
                using (var ms = new MemoryStream(payload))
                using (var r = new BinaryReader(ms))
                {
                    switch (service)
                    {
                        case SvcPing: return Reply(StOk, 0, Bytes("pong"));
                        case SvcActivate: return Activate(ReadString(r));
                        case SvcInvoke:
                        {
                            ulong id = r.ReadUInt64();
                            string method = ReadString(r);
                            byte[] args = ReadBytes(r);
                            return Invoke(id, method, args);
                        }
                        case SvcRelease:
                        {
                            ulong id = r.ReadUInt64();
                            return _objects.Remove(id)
                                ? Reply(StOk, id, new byte[0])
                                : Reply(StUnknownObject, 0, Bytes("unknown object"));
                        }
                        default:
                            return Reply(StNotImplemented, 0, Bytes("bad service"));
                    }
                }
            }
            catch (InvalidDataException ex)
            {
                return Reply(StOversize, 0, Bytes(ex.Message));
            }
        }

        private byte[] Activate(string typeName)
        {
            Type t = Type.GetType(typeName);
            if (t == null)
                return Reply(StUnknownType, 0, Bytes("unknown type " + typeName));
            object instance;
            try { instance = Activator.CreateInstance(t); }
            catch (Exception ex) { return ExceptionReply(ex); }
            ulong id = _nextId++;
            _objects[id] = instance;
            return Reply(StOk, id, new byte[0]);
        }

        private byte[] Invoke(ulong id, string methodName, byte[] args)
        {
            object target;
            if (!_objects.TryGetValue(id, out target))
                return Reply(StUnknownObject, 0, Bytes("unknown object"));
            MethodInfo m = target.GetType().GetMethod(methodName);
            if (m == null)
                return Reply(StUnknownMethod, 0, Bytes("unknown method " + methodName));
            // Args are opaque serialized bytes; the real serializer
            // (BinaryFormatter-compatible / WCF DataContract shape) plugs
            // in here. Prototype passes byte[] through for byte[] methods.
            try
            {
                object result = m.Invoke(target, new object[] { args });
                byte[] outBytes = result as byte[] ?? new byte[0];
                return Reply(StOk, id, outBytes);
            }
            catch (TargetInvocationException ex)
            {
                return ExceptionReply(ex.InnerException ?? ex);
            }
        }

        private static byte[] ExceptionReply(Exception ex)
        {
            return Reply(StException, 0,
                Bytes(ex.GetType().Name + ": " + ex.Message));
        }

        private static string ReadString(BinaryReader r)
        {
            uint n = r.ReadUInt32();
            if (n > MaxName) throw new InvalidDataException("oversize name");
            return System.Text.Encoding.UTF8.GetString(r.ReadBytes((int)n));
        }

        private static byte[] ReadBytes(BinaryReader r)
        {
            uint n = r.ReadUInt32();
            if (n > MaxArgs) throw new InvalidDataException("oversize args");
            return r.ReadBytes((int)n);
        }

        private static byte[] Bytes(string s)
        {
            return System.Text.Encoding.UTF8.GetBytes(s);
        }

        private static byte[] Reply(uint status, ulong id, byte[] result)
        {
            using (var ms = new MemoryStream())
            using (var w = new BinaryWriter(ms))
            {
                w.Write(status);
                w.Write(id);
                w.Write((uint)result.Length);
                w.Write(result);
                return ms.ToArray();
            }
        }
    }
}
