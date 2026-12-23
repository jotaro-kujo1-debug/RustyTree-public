# .NET remoting over the LXCore ring

Plain words: the host asks, the guest answers.

Mono/.NET on the Linux side has holes — WPF, parts of WCF, shell objects,
COM interop. Genuine .NET inside the guest has the real classes. So the
Linux side holds a proxy that looks like the real object. Call a method
on the proxy, the call crosses the ring, genuine .NET inside executes it
for real, the result or the exception comes back. That is .NET Remoting /
WCF transparent-proxy shape, with our ring as the channel.

Direction is locked: HOST asks on the ring, GUEST inside answers. Linux
underneath is the real host — it draws windows and owns files. The guest
answers the managed questions only it can answer truthfully.

## Service numbers

Ring services 60-63, reverse event 103. Checked against the lx-direct
dispatch map: 1-5 existing, window 10-15, files 20-27, gpu 30-31,
stdio 40-43, registry-deep 50-58, reverse 101-102. 60-69 was free.

- 60 activate-object (type name -> object id)
- 61 invoke-method (object id, method name, serialized args bytes)
- 62 release-object
- 63 ping
- 103 reverse: guest event callback to host proxy

Bounds: names 256 bytes, args 65536 bytes. Oversize is rejected, never
truncated. Unknown type, method, or object fails closed with a status
code. Exceptions cross as status plus exception text, never fake success.

## Pieces

- `src/lib.rs` — protocol: frame shape, encode/decode, status codes.
- `src/host.rs` — host-side proxy. Bounded wait, fail closed on timeout
  or guest death. Unix socket stands in for the ring slot in container
  tests; frame bytes are identical.
- `src/fake_guest.rs` — container fake guest: type registry, object
  table, method dispatch, same statuses as the real answerer.
- `guest/DotNetAnswerer.cs` — genuine-.NET guest answerer source.
  Reflection dispatch to real types. Transport-free; sits on the ring
  driver in the guest.

## Proof level

Membrane. Container test proves host proxy to fake guest over a Unix
socket: invoke round trip byte-identical, unknown type/method/object
fail closed, oversize rejected, guest death fails closed bounded.

Not proven: the C# answerer has never run in a Windows guest, and was
not compile-checked in the container (no mono/dotnet/csc available
there). No ring-slot transport yet, no real serializer yet (args are
opaque bytes), no WPF/WCF class actually invoked. Guest proof is a PC
run with the driver loaded.
