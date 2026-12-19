# TCP listener used to prove the oracle protocol when VSock is not exposed.
# Replace the listener transport with AF_VSOCK when the guest exposes it.

param(
    [ValidateSet("tcp", "vsock")]
    [string]$Transport = "tcp",
    [int]$Port = 1024
)

function Receive-Bytes([System.IO.Stream]$Stream, [int]$Length) {
    $body = New-Object byte[] $Length
    $read = 0
    while ($read -lt $Length) {
        $count = $Stream.Read($body, $read, $Length - $read)
        if ($count -eq 0) { throw "oracle connection closed" }
        $read += $count
    }
    return $body
}

function Handle-Request([string]$Json) {
    $request = $Json | ConvertFrom-Json
    if ($request.op -ne "registry.query") {
        return @{ error = "unsupported operation" } | ConvertTo-Json -Compress
    }
    if (-not $request.path -or -not $request.value) {
        return @{ error = "invalid registry query" } | ConvertTo-Json -Compress
    }
    try {
        $item = Get-ItemProperty `
            -LiteralPath ("Registry::$($request.path)") `
            -Name $request.value -ErrorAction Stop
        $value = $item.PSObject.Properties[$request.value].Value
        return @{ ok = $true; value = "$value" } | ConvertTo-Json -Compress
    } catch {
        return @{ error = $_.Exception.Message } | ConvertTo-Json -Compress
    }
}

if ($Transport -eq "tcp") {
    $listener = [System.Net.Sockets.TcpListener]::new(
        [System.Net.IPAddress]::Loopback,
        $Port
    )
    $listener.Start()
    Write-Host "Oracle agent listening on 127.0.0.1:$Port"
    try {
        while ($true) {
            $client = $listener.AcceptTcpClient()
            try {
                $stream = $client.GetStream()
                $header = Receive-Bytes $stream 4
                $length = [BitConverter]::ToUInt32($header, 0)
                if ($length -gt 16777216) {
                    $reply = @{ error = "request too large" } | ConvertTo-Json -Compress
                } else {
                    $body = Receive-Bytes $stream ([int]$length)
                    $reply = Handle-Request ([Text.Encoding]::UTF8.GetString($body))
                }
                $replyBytes = [Text.Encoding]::UTF8.GetBytes($reply)
                $stream.Write([BitConverter]::GetBytes([uint32]$replyBytes.Length), 0, 4)
                $stream.Write($replyBytes, 0, $replyBytes.Length)
            } finally {
                $client.Dispose()
            }
        }
    } finally {
        $listener.Stop()
    }
    exit
}

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

public static class VsockWin
{
    public const int AF_VSOCK = 40;
    public const int SOCK_STREAM = 1;
    public const int IPPROTO_IP = 0;

    [StructLayout(LayoutKind.Sequential, Pack = 2)]
    public struct SockAddrVm {
        public ushort svm_family;
        public ushort svm_reserved1;
        public uint svm_port;
        public uint svm_cid;
    }

    [DllImport("ws2_32.dll", SetLastError = true)]
    public static extern IntPtr socket(int af, int type, int protocol);

    [DllImport("ws2_32.dll", SetLastError = true)]
    public static extern int bind(IntPtr socket, ref SockAddrVm address, int addressLength);

    [DllImport("ws2_32.dll", SetLastError = true)]
    public static extern int listen(IntPtr socket, int backlog);

    [DllImport("ws2_32.dll", SetLastError = true)]
    public static extern IntPtr accept(IntPtr socket, IntPtr address, IntPtr addressLength);

    [DllImport("ws2_32.dll", SetLastError = true)]
    public static extern int recv(IntPtr socket, byte[] buffer, int length, int flags);

    [DllImport("ws2_32.dll", SetLastError = true)]
    public static extern int send(IntPtr socket, byte[] buffer, int length, int flags);

    [DllImport("ws2_32.dll", SetLastError = true)]
    public static extern int closesocket(IntPtr socket);
}
'@

$server = [VsockWin]::socket([VsockWin]::AF_VSOCK, [VsockWin]::SOCK_STREAM, [VsockWin]::IPPROTO_IP)
if ($server -eq [IntPtr]::Zero) {
    throw "VSock is not supported by this Windows guest"
}
$address = New-Object VsockWin+SockAddrVm
$address.svm_family = [ushort][VsockWin]::AF_VSOCK
$address.svm_reserved1 = 0
$address.svm_port = [uint32]$Port
$address.svm_cid = [uint32]0xffffffff
if ([VsockWin]::bind($server, [ref]$address, [Runtime.InteropServices.Marshal]::SizeOf($address)) -ne 0) {
    throw "VSock bind failed; Winsock error $([Runtime.InteropServices.Marshal]::GetLastWin32Error())"
}
if ([VsockWin]::listen($server, 4) -ne 0) {
    throw "VSock listen failed"
}
Write-Host "Oracle agent listening on VSock port $Port"

try {
    while ($true) {
        $client = [VsockWin]::accept($server, [IntPtr]::Zero, [IntPtr]::Zero)
        if ($client -eq [IntPtr]::Zero) { continue }
        try {
            $header = New-Object byte[] 4
            $read = 0
            while ($read -lt 4) {
                $count = [VsockWin]::recv($client, $header, 4 - $read, 0)
                if ($count -le 0) { break }
                $read += $count
            }
            if ($read -ne 4) { continue }
            $length = [BitConverter]::ToUInt32($header, 0)
            if ($length -gt 16777216) {
                $reply = @{ error = "request too large" } | ConvertTo-Json -Compress
            } else {
                $body = New-Object byte[] ([int]$length)
                $received = 0
                while ($received -lt $length) {
                    $count = [VsockWin]::recv($client, $body, $length - $received, 0)
                    if ($count -le 0) { break }
                    $received += $count
                }
                if ($received -ne $length) { continue }
                $reply = Handle-Request ([Text.Encoding]::UTF8.GetString($body))
            }
            $replyBytes = [Text.Encoding]::UTF8.GetBytes($reply)
            $replyHeader = [BitConverter]::GetBytes([uint32]$replyBytes.Length)
            [VsockWin]::send($client, $replyHeader, 4, 0)
            [VsockWin]::send($client, $replyBytes, $replyBytes.Length, 0)
        } finally {
            [VsockWin]::closesocket($client)
        }
    }
} finally {
    [VsockWin]::closesocket($server)
}
